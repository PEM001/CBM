use slint::ComponentHandle;
use std::fs;
use std::path::PathBuf;
use std::process::{self, Command};

slint::include_modules!();

const SCALE_FACTORS: [f32; 9] = [0.75, 0.85, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00];

fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("CaesiumBulkManager").join("settings.ini")
}

fn load_scale_index() -> usize {
    let Ok(contents) = fs::read_to_string(settings_path()) else {
        return 3;
    };
    let Some(value) = contents.lines().find_map(|line| line.strip_prefix("scale=")) else {
        return 3;
    };
    let Ok(scale) = value.parse::<f32>() else {
        return 3;
    };
    SCALE_FACTORS
        .iter()
        .position(|candidate| (*candidate - scale).abs() < 0.001)
        .unwrap_or(3)
}

fn save_scale_index(index: usize) -> Result<(), String> {
    let scale = SCALE_FACTORS.get(index).copied().ok_or("مقیاس انتخاب‌شده معتبر نیست.")?;
    let path = settings_path();
    let parent = path.parent().ok_or("مسیر تنظیمات معتبر نیست.")?;
    fs::create_dir_all(parent).map_err(|error| format!("ساخت پوشه تنظیمات ناموفق بود: {error}"))?;
    fs::write(path, format!("scale={scale:.2}\n"))
        .map_err(|error| format!("ذخیره تنظیمات ناموفق بود: {error}"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scale_index = load_scale_index();
    let scale = SCALE_FACTORS[scale_index];
    // Slint reads this before creating its window/event loop. It scales the complete UI.
    std::env::set_var("SLINT_SCALE_FACTOR", scale.to_string());
    std::env::set_var("SLINT_STYLE", "fluent");

    let ui = MainWindow::new()?;
    ui.set_scale_index(scale_index as i32);
    ui.set_scale_message(format!("مقیاس فعلی: {}٪", (scale * 100.0).round() as u32).into());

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

    ui.on_restart_app(|| {
        if let Ok(executable) = std::env::current_exe() {
            if Command::new(executable).spawn().is_ok() {
                process::exit(0);
            }
        }
    });

    ui.run()?;
    Ok(())
}
