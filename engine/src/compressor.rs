use anyhow::{bail, Context, Result};
use caesium::parameters::{ChromaSubsampling, CSParameters};
use caesium::{compress, convert, SupportedFileTypes};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::database::Database;
use crate::models::{
    DuplicatePolicy, ImageRecord, ImageStatus, JobSettings, OutputFormat,
    JpegChromaSubsampling, OutputMode, ProblemRecord, ReplaceStrategy, ResizeMode,
};

#[derive(Debug, Clone)]
pub struct CompressionResult {
    pub output_path: PathBuf,
    pub original_size: u64,
    pub compressed_size: u64,
    pub skipped: bool,
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| v.as_secs() as i64)
        .unwrap_or(0)
}

struct TempArtifact {
    directory: PathBuf,
    path: PathBuf,
}

impl TempArtifact {
    fn create(parent: &Path, extension: &str) -> Result<Self> {
        for attempt in 0..10_000_u32 {
            let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
            let directory = parent.join(format!(".caesium-staging-{}-{nonce}-{attempt}", std::process::id()));
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory.join(format!("output.{extension}")),
                        directory,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).with_context(|| format!("ساخت پوشه موقت امن ممکن نشد: {}", directory.display())),
            }
        }
        bail!("امکان ساخت مسیر موقت یکتا وجود ندارد.")
    }
}

impl Drop for TempArtifact {
    fn drop(&mut self) {
        // فقط فایل و پوشه موقتی را پاک می‌کند که همین عملیات ساخته است.
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.directory);
    }
}

fn output_extension(format: OutputFormat, source: &Path) -> Result<String> {
    Ok(match format {
        OutputFormat::Original => source
            .extension()
            .and_then(|v| v.to_str())
            .map(|s| s.to_ascii_lowercase())
            .context("فایل پسوند معتبر ندارد.")?,
        OutputFormat::Jpeg => "jpg".to_string(),
        OutputFormat::Png => "png".to_string(),
        OutputFormat::WebP => "webp".to_string(),
        OutputFormat::Tiff => "tiff".to_string(),
    })
}

fn output_format_type(format: OutputFormat) -> Option<SupportedFileTypes> {
    match format {
        OutputFormat::Original => None,
        OutputFormat::Jpeg => Some(SupportedFileTypes::Jpeg),
        OutputFormat::Png => Some(SupportedFileTypes::Png),
        OutputFormat::WebP => Some(SupportedFileTypes::WebP),
        OutputFormat::Tiff => Some(SupportedFileTypes::Tiff),
    }
}

fn target_dimensions(path: &Path, mode: &ResizeMode) -> Result<(u32, u32)> {
    let (width, height) = image::image_dimensions(path)
        .with_context(|| format!("خواندن ابعاد تصویر ممکن نیست: {}", path.display()))?;
    if width == 0 || height == 0 {
        bail!("ابعاد تصویر نامعتبر است.");
    }
    let scale_to_fit = |target_w: f64, target_h: f64| -> (u32, u32) {
        let scale = (target_w / width as f64).min(target_h / height as f64);
        let scale = scale.max(0.000_001);
        (
            ((width as f64 * scale).round() as u32).max(1),
            ((height as f64 * scale).round() as u32).max(1),
        )
    };
    let dims = match mode {
        ResizeMode::Original => (0, 0),
        ResizeMode::Dimensions { width: w, height: h, keep_aspect_ratio, prevent_enlargement } => {
            if *w == 0 || *h == 0 { bail!("عرض و ارتفاع باید بزرگ‌تر از صفر باشند."); }
            if *keep_aspect_ratio {
                let scale = (*w as f64 / width as f64).min(*h as f64 / height as f64);
                if *prevent_enlargement && scale > 1.0 { (width, height) }
                else { scale_to_fit(*w as f64, *h as f64) }
            } else if *prevent_enlargement && (*w > width || *h > height) {
                (width, height)
            } else { (*w, *h) }
        }
        ResizeMode::Percentage { percentage, prevent_enlargement } => {
            let scale = (*percentage as f64 / 100.0).max(0.000_001);
            if *prevent_enlargement && scale > 1.0 { (width, height) }
            else { (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1)) }
        }
        ResizeMode::ShortEdge { pixels, prevent_enlargement } => {
            if *pixels == 0 { bail!("اندازه ضلع کوتاه باید بزرگ‌تر از صفر باشد."); }
            let scale = *pixels as f64 / width.min(height) as f64;
            if *prevent_enlargement && scale > 1.0 { (width, height) }
            else { (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1)) }
        }
        ResizeMode::LongEdge { pixels, prevent_enlargement } => {
            if *pixels == 0 { bail!("اندازه ضلع بلند باید بزرگ‌تر از صفر باشد."); }
            let scale = *pixels as f64 / width.max(height) as f64;
            if *prevent_enlargement && scale > 1.0 { (width, height) }
            else { (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1)) }
        }
        ResizeMode::Width { pixels, prevent_enlargement } => {
            if *pixels == 0 { bail!("عرض باید بزرگ‌تر از صفر باشد."); }
            let scale = *pixels as f64 / width as f64;
            if *prevent_enlargement && scale > 1.0 { (width, height) }
            else { (*pixels, ((height as f64 * scale).round() as u32).max(1)) }
        }
        ResizeMode::Height { pixels, prevent_enlargement } => {
            if *pixels == 0 { bail!("ارتفاع باید بزرگ‌تر از صفر باشد."); }
            let scale = *pixels as f64 / height as f64;
            if *prevent_enlargement && scale > 1.0 { (width, height) }
            else { (((width as f64 * scale).round() as u32).max(1), *pixels) }
        }
    };
    Ok(dims)
}

fn build_destination(image: &ImageRecord, settings: &JobSettings) -> Result<PathBuf> {
    let root = &settings.root_folder;
    let extension = output_extension(settings.output_format, &image.source_path)?;
    match settings.output_mode {
        OutputMode::BesideOriginal => {
            let stem = image.source_path.file_stem().context("نام فایل معتبر نیست")?.to_string_lossy();
            let parent = image.source_path.parent().context("پوشه والد فایل مشخص نیست")?;
            Ok(parent.join(format!("{}{}.{}", stem, settings.suffix, extension)))
        }
        OutputMode::SeparateFolder => {
            let output_root = settings.output_folder.as_ref().context("پوشه خروجی انتخاب نشده است")?;
            let relative = image.source_path.strip_prefix(root).context("فایل خارج از پوشه اصلی است")?;
            let stem = relative.file_stem().context("نام فایل معتبر نیست")?.to_string_lossy();
            let parent = relative.parent().unwrap_or(Path::new(""));
            Ok(output_root.join(parent).join(format!("{stem}.{extension}")))
        }
        OutputMode::ReplaceOriginal => {
            if settings.replace_strategy == ReplaceStrategy::Immediate {
                bail!("جایگزینی فوری تا زمان تکمیل و آزمون مسیر بازیابی غیرفعال است؛ فایل اصلی دست‌نخورده می‌ماند.");
            }
            let staging_root = settings.output_folder.as_ref().context("برای پیش‌نمایش، پوشه موقت/خروجی جداگانه انتخاب کنید")?;
            let relative = image.source_path.strip_prefix(root).context("فایل خارج از پوشه اصلی است")?;
            let parent = relative.parent().unwrap_or(Path::new(""));
            let stem = relative.file_stem().context("نام فایل معتبر نیست")?.to_string_lossy();
            Ok(staging_root.join(".caesium-preview").join(parent).join(format!("{stem}.{extension}")))
        }
    }
}

fn install_without_overwrite(temp: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        bail!("فایل مقصد از قبل وجود دارد؛ از بازنویسی خودکار جلوگیری شد: {}", destination.display());
    }
    fs::hard_link(temp, destination).with_context(|| {
        format!("نصب خروجی بدون بازنویسی فایل موجود ممکن نشد: {}", destination.display())
    })?;
    Ok(())
}

pub fn compress_one(
    db: &Database,
    image_record: &ImageRecord,
    settings: &JobSettings,
) -> Result<CompressionResult> {
    settings.validate().map_err(anyhow::Error::msg)?;
    if !image_record.source_path.is_file() {
        bail!("فایل ورودی وجود ندارد: {}", image_record.source_path.display());
    }

    if settings.output_mode == OutputMode::ReplaceOriginal {
        bail!("جایگزینی فایل اصلی هنوز فعال نیست؛ فایل اصلی برای ایمنی دست‌نخورده می‌ماند.");
    }
    if settings.duplicate_policy == DuplicatePolicy::ReplaceExisting {
        bail!("جایگزینی خروجی موجود هنوز فعال نیست؛ برای این نسخه گزینه «رد کردن فایل تکراری» را انتخاب کنید.");
    }

    let destination = build_destination(image_record, settings)?;
    let parent = destination.parent().context("پوشه مقصد نامعتبر است")?;
    fs::create_dir_all(parent)?;

    if destination.exists() {
        if settings.duplicate_policy == DuplicatePolicy::SkipDuplicate {
            let reason = "فایل خروجی از قبل وجود دارد؛ طبق تنظیمات از آن عبور شد.";
            db.update_image_status(image_record.id, ImageStatus::Skipped, Some(reason), now_unix())?;
            db.add_problem(&ProblemRecord {
                image_id: image_record.id,
                file_name: image_record.file_name.clone(),
                full_path: image_record.source_path.clone(),
                status: ImageStatus::Skipped,
                reason: reason.to_string(),
                timestamp: now_unix(),
            }, image_record.job_id)?;
            return Ok(CompressionResult {
                output_path: destination,
                original_size: fs::metadata(&image_record.source_path)?.len(),
                compressed_size: 0,
                skipped: true,
            });
        }
        bail!("سیاست جایگزینی فایل خروجی موجود هنوز به نصب پشتیبانِ آزموده‌شده نیاز دارد؛ هیچ فایلی بازنویسی نشد.");
    }

    let original_size = fs::metadata(&image_record.source_path)?.len();
    let extension = output_extension(settings.output_format, &destination)?;
    let temp_artifact = TempArtifact::create(parent, &extension)?;
    let temp = &temp_artifact.path;
    db.begin_operation(
        image_record.id,
        &image_record.source_path.to_string_lossy(),
        &destination.to_string_lossy(),
        &temp.to_string_lossy(),
        now_unix(),
    )?;
    db.update_operation(image_record.id, "compressing", None, now_unix())?;

    let mut parameters = CSParameters::new();
    parameters.keep_metadata = settings.keep_metadata;
    parameters.keep_rotation = settings.keep_metadata;
    parameters.jpeg.quality = settings.quality as u32;
    parameters.jpeg.chroma_subsampling = match settings.jpeg_chroma_subsampling {
        JpegChromaSubsampling::Cs444 => ChromaSubsampling::CS444,
        JpegChromaSubsampling::Cs422 => ChromaSubsampling::CS422,
        JpegChromaSubsampling::Cs420 => ChromaSubsampling::CS420,
        JpegChromaSubsampling::Cs411 => ChromaSubsampling::CS411,
        JpegChromaSubsampling::Auto => ChromaSubsampling::Auto,
    };
    parameters.jpeg.progressive = settings.jpeg_progressive;
    parameters.jpeg.preserve_icc = settings.jpeg_preserve_icc;
    parameters.png.quality = settings.png_quality as u32;
    parameters.png.optimization_level = settings.png_optimization_level;
    parameters.webp.quality = settings.webp_quality as u32;
    parameters.gif.quality = (settings.quality as u32).max(1);
    let (width, height) = target_dimensions(&image_record.source_path, &settings.resize.mode)?;
    parameters.width = width;
    parameters.height = height;

    let source_string = image_record.source_path.to_string_lossy().to_string();
    let temp_string = temp.to_string_lossy().to_string();
    let source_extension = image_record.source_path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let target_extension = output_extension(settings.output_format, &image_record.source_path)?;
    let normalized_source = match source_extension.as_str() {
        "jpg" | "jpeg" => "jpeg",
        "tif" | "tiff" => "tiff",
        other => other,
    };
    let normalized_target = match target_extension.as_str() {
        "jpg" | "jpeg" => "jpeg",
        "tif" | "tiff" => "tiff",
        other => other,
    };
    if let Some(format) = output_format_type(settings.output_format)
        .filter(|_| normalized_source != normalized_target)
    {
        convert(source_string, temp_string, &parameters, format)
            .map_err(|e| anyhow::anyhow!("تبدیل تصویر با Caesium ناموفق بود: {e}"))?;
    } else {
        compress(source_string, temp_string, &parameters)
            .map_err(|e| anyhow::anyhow!("فشرده‌سازی تصویر با Caesium ناموفق بود: {e}"))?;
    }

    if !temp.is_file() {
        bail!("Caesium فایل خروجی موقت را ایجاد نکرد: {}", temp.display());
    }
    let compressed_size = fs::metadata(&temp)?.len();

    if settings.skip_if_larger && compressed_size > original_size {
        db.update_operation(image_record.id, "skipped_larger", None, now_unix())?;
        db.finish_operation(image_record.id, now_unix())?;
        let reason = "حجم خروجی از فایل اصلی بیشتر شد؛ خروجی موقت کنار گذاشته شد و فایل اصلی بدون تغییر ماند.";
        db.update_image_status(image_record.id, ImageStatus::Skipped, Some(reason), now_unix())?;
        db.add_problem(&ProblemRecord {
            image_id: image_record.id,
            file_name: image_record.file_name.clone(),
            full_path: image_record.source_path.clone(),
            status: ImageStatus::Skipped,
            reason: reason.to_string(),
            timestamp: now_unix(),
        }, image_record.job_id)?;
        return Ok(CompressionResult { output_path: destination, original_size, compressed_size, skipped: true });
    }

    install_without_overwrite(temp, &destination)?;
    db.update_operation(image_record.id, "installed", None, now_unix())?;
    db.complete_image(
        image_record.id,
        &destination.to_string_lossy(),
        original_size,
        compressed_size,
        now_unix(),
    )?;
    db.finish_operation(image_record.id, now_unix())?;

    Ok(CompressionResult { output_path: destination, original_size, compressed_size, skipped: false })
}
