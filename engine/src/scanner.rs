
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::{DirEntry, WalkDir};

use crate::database::Database;

const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg",
    "jpeg",
    "png",
    "webp",
    "tif",
    "tiff",
    "gif",
];

pub struct ScanResult {
    pub discovered: u64,
    pub registered: u64,
    pub inaccessible: u64,
}

pub struct Scanner;

impl Scanner {
    pub fn scan(
        database: &Database,
        job_id: i64,
        root_folder: &Path,
        timestamp: i64,
    ) -> Result<ScanResult> {
        let root = fs::canonicalize(root_folder).with_context(|| {
            format!(
                "دسترسی به پوشه اصلی ممکن نیست: {}",
                root_folder.display()
            )
        })?;

        if !root.is_dir() {
            anyhow::bail!("مسیر انتخاب‌شده یک پوشه معتبر نیست.");
        }

        let mut result = ScanResult {
            discovered: 0,
            registered: 0,
            inaccessible: 0,
        };

        let walker = WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(Self::should_visit);

        for entry_result in walker {
            let entry = match entry_result {
                Ok(entry) => entry,
                Err(_) => {
                    result.inaccessible += 1;
                    continue;
                }
            };

            if !entry.file_type().is_file() {
                continue;
            }

            if !Self::is_supported_image(&entry) {
                continue;
            }

            result.discovered += 1;

            let source_path = entry.path();

            let relative_path = match source_path.strip_prefix(&root) {
                Ok(path) => path,
                Err(_) => {
                    result.inaccessible += 1;
                    continue;
                }
            };

            let file_name = match source_path.file_name() {
                Some(name) => name.to_string_lossy().to_string(),
                None => {
                    result.inaccessible += 1;
                    continue;
                }
            };

            // بررسی دسترسی به فایل پیش از ثبت آن در صف.
            // این بررسی فایل را تغییر نمی‌دهد.
            if fs::metadata(source_path).is_err() {
                result.inaccessible += 1;
                continue;
            }

            let relative_path_string =
                Self::path_to_database_string(relative_path);

            let source_path_string =
                Self::path_to_database_string(source_path);

            database
                .add_image(
                    job_id,
                    &relative_path_string,
                    &file_name,
                    &source_path_string,
                    timestamp,
                )
                .with_context(|| {
                    format!(
                        "ثبت تصویر در صف ناموفق بود: {}",
                        source_path.display()
                    )
                })?;

            result.registered += 1;
        }

        database.update_job_counts(job_id, timestamp)?;

        Ok(result)
    }

    fn should_visit(entry: &DirEntry) -> bool {
        if !entry.file_type().is_dir() {
            return true;
        }

        let name = entry.file_name().to_string_lossy();

        !Self::is_internal_temporary_directory(&name)
    }

    fn is_internal_temporary_directory(name: &str) -> bool {
        name == ".caesium-preview"
            || name.starts_with(".caesium-preview-")
            || name == ".caesium-staging"
            || name.starts_with(".caesium-staging-")
    }

    fn is_supported_image(entry: &DirEntry) -> bool {
        let extension = match entry.path().extension() {
            Some(extension) => extension.to_string_lossy().to_lowercase(),
            None => return false,
        };

        IMAGE_EXTENSIONS.contains(&extension.as_str())
    }

    fn path_to_database_string(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    pub fn build_output_path(
        source_path: &Path,
        root_folder: &Path,
        output_folder: Option<&PathBuf>,
        suffix: &str,
    ) -> Result<PathBuf> {
        let relative = source_path
            .strip_prefix(root_folder)
            .context("مسیر تصویر خارج از پوشه اصلی است")?;

        let parent = relative.parent().unwrap_or(Path::new(""));

        let file_stem = relative
            .file_stem()
            .context("نام فایل معتبر نیست")?
            .to_string_lossy();

        let extension = relative
            .extension()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_default();

        let output_name = if extension.is_empty() {
            format!("{file_stem}{suffix}")
        } else {
            format!("{file_stem}{suffix}.{extension}")
        };

        let base = match output_folder {
            Some(folder) => folder,
            None => root_folder,
        };

        Ok(base.join(parent).join(output_name))
    }
}
