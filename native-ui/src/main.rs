use caesium_bulk_engine::database::Database;
use caesium_bulk_engine::models::JobStatus;
use caesium_bulk_engine::scanner::Scanner;
use slint::ComponentHandle;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

slint::include_modules!();

const SCALE_FACTORS: [f32; 9] = [0.75, 0.85, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00];

fn app_data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("CaesiumBulkManager")
}

fn settings_path() -> PathBuf {
    app_data_dir().join("settings.ini")
}

fn database_path() -> PathBuf {
    app_data_dir().join("history.sqlite3")
}

fn load_scale_index() -> usize {
    let Ok(contents) = fs::read_to_string(settings_path()) else { return 3; };
    let Some(value) = contents.lines().find_map(|line| line.strip_prefix("scale=")) else { return 3; };
    let Ok(scale) = value.parse::<f32>() else { return 3; };
    SCALE_FACTORS.iter().position(|candidate| (*candidate - scale).abs() < 0.001).unwrap_or(3)
}

fn save_scale_index(index: usize) -> Result<(), String> {
    let scale = SCALE_FACTORS.get(index).copied().ok_or("مقیاس انتخاب‌شده معتبر نیست.")?;
    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|error| format!("ساخت پوشه تنظیمات ناموفق بود: {error}"))?;
    fs::write(settings_path(), format!("scale={scale:.2}\n"))
        .map_err(|error| format!("ذخیره تنظیمات ناموفق بود: {error}"))
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|value| value.as_secs() as i64).unwrap_or(0)
}

fn scan_folder(root: &Path) -> Result<(u64, u64, i64), String> {
    let canonical_root = fs::canonicalize(root).map_err(|error| format!("خواندن مسیر پوشه ممکن نشد: {error}"))?;
    if !canonical_root.is_dir() {
        return Err("مسیر انتخاب‌شده پوشه معتبر نیست.".into());
    }
    let db_path = database_path();
    let parent = db_path.parent().ok_or("مسیر پایگاه داده معتبر نیست.")?;
    fs::create_dir_all(parent).map_err(|error| format!("ساخت پوشه داده برنامه ناموفق بود: {error}"))?;

    let database = Database::open(&db_path).map_err(|error| format!("باز کردن تاریخچه ناموفق بود: {error:#}"))?;
    let timestamp = now_unix();
    let job_id = database.create_job(&canonical_root.to_string_lossy(), "{}", timestamp)
        .map_err(|error| format!("ساخت کار جدید ناموفق بود: {error:#}"))?;
    match Scanner::scan(&database, job_id, &canonical_root, timestamp) {
        Ok(result) => {
            database.update_job_status(job_id, JobStatus::Ready, now_unix())
                .map_err(|error| format!("ثبت وضعیت اسکن ناموفق بود: {error:#}"))?;
            Ok((result.registered, result.inaccessible, job_id))
        }
        Err(error) => {
            let _ = database.update_job_status(job_id, JobStatus::Failed, now_unix());
            Err(format!("اسکن پوشه ناموفق بود: {error:#}"))
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    std::env::set_var("SLINT_STYLE", "fluent");
    let scale_index = load_scale_index();
    std::env::set_var("SLINT_SCALE_FACTOR", SCALE_FACTORS[scale_index].to_string());

    let ui = MainWindow::new()?;
    ui.set_scale_index(scale_index as i32);
    ui.set_scale_message(format!("مقیاس فعلی: {}٪", (SCALE_FACTORS[scale_index] * 100.0).round() as u32).into());

    let weak = ui.as_weak();
    ui.on_save_scale(move |index| {
        let Some(window) = weak.upgrade() else { return; };
        let index = index.clamp(0, (SCALE_FACTORS.len() - 1) as i32) as usize;
        match save_scale_index(index) {
            Ok(()) => {
                let percent = (SCALE_FACTORS[index] * 100.0).round() as u32;
                window.set_scale_message(format!("مقیاس {}٪ ذخیره شد؛ برای اعمال، راه‌اندازی مجدد را بزنید.", percent).into());
            }
            Err(error) => window.set_scale_message(error.into()),
        }
    });

    let weak = ui.as_weak();
    ui.on_select_folder(move || {
        let Some(window) = weak.upgrade() else { return; };
        window.set_scan_enabled(false);
        window.set_status_message("در انتظار انتخاب پوشه…".into());
        let weak = weak.clone();
        thread::spawn(move || {
            let selected = rfd::FileDialog::new().set_title("انتخاب پوشه تصاویر").pick_folder();
            let message = match selected {
                None => "انتخاب پوشه لغو شد.".to_string(),
                Some(folder) => {
                    let display_path = folder.display().to_string();
                    match scan_folder(&folder) {
                        Ok((count, inaccessible, job_id)) => {
                            let weak_for_update = weak.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(window) = weak_for_update.upgrade() {
                                    window.set_selected_folder(display_path.clone().into());
                                    window.set_scan_summary(format!("{count} تصویر به صف اضافه شد؛ {inaccessible} مسیر غیرقابل‌دسترسی؛ شناسه کار: {job_id}").into());
                                }
                            });
                            format!("اسکن کامل شد: {count} تصویر پیدا شد.")
                        }
                        Err(error) => format!("خطا: {error}"),
                    }
                }
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak.upgrade() {
                    window.set_status_message(message.into());
                    window.set_scan_enabled(true);
                }
            });
        });
    });

    ui.on_restart_app(|| {
        if let Ok(executable) = std::env::current_exe() {
            if Command::new(executable).spawn().is_ok() { process::exit(0); }
        }
    });

    ui.run()?;
    Ok(())
}
