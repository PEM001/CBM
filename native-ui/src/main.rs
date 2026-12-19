use caesium_bulk_engine::database::Database;
use caesium_bulk_engine::engine::run_job;
use caesium_bulk_engine::models::{DuplicatePolicy, EngineCommand, EngineEvent, JobSettings, JobStatus, OutputFormat, OutputMode, ResizeMode, ResizeSettings, JpegChromaSubsampling};
use caesium_bulk_engine::scanner::Scanner;
use slint::ComponentHandle;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

slint::include_modules!();

const EN_LOCALE: &str = include_str!("../locales/en.json");
const FA_LOCALE: &str = include_str!("../locales/fa.json");

const SCALE_FACTORS: [f32; 9] = [0.75, 0.85, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00];
const QUALITY_LEVELS: [u8; 9] = [50, 60, 70, 75, 80, 85, 90, 95, 100];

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


fn read_setting(key: &str) -> Option<String> {
    fs::read_to_string(settings_path()).ok()?.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")).map(str::to_string))
}

fn write_setting(key: &str, value: &str) -> Result<(), String> {
    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|error| format!("Could not create settings folder: {error}"))?;
    let path = settings_path();
    let mut lines = fs::read_to_string(&path).unwrap_or_default().lines()
        .filter(|line| !line.starts_with(&format!("{key}=")))
        .map(str::to_string).collect::<Vec<_>>();
    lines.push(format!("{key}={value}"));
    fs::write(path, lines.join("\n") + "\n")
        .map_err(|error| format!("Could not save settings: {error}"))
}

fn resolve_language() -> String {
    let preference = read_setting("language").unwrap_or_else(|| "auto".into());
    if preference != "auto" { return preference; }
    let system_locale = sys_locale::get_locale().unwrap_or_else(|| "en".into());
    system_locale.split(|character| character == '-' || character == '_')
        .next().unwrap_or("en").to_ascii_lowercase()
}

fn load_translations() -> (String, Value) {
    let language = resolve_language();
    let custom_path = app_data_dir().join("locales").join(format!("{language}.json"));
    let contents = fs::read_to_string(custom_path).ok().or_else(|| match language.as_str() {
        "fa" => Some(FA_LOCALE.to_string()),
        "en" => Some(EN_LOCALE.to_string()),
        _ => None,
    }).unwrap_or_else(|| EN_LOCALE.to_string());

    let mut merged = serde_json::from_str::<Value>(EN_LOCALE)
        .expect("embedded English locale must be valid");
    if let (Some(target), Ok(source)) = (
        merged.as_object_mut(),
        serde_json::from_str::<Value>(&contents),
    ) {
        if let Some(source) = source.as_object() {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    (language, merged)
}

fn tr(strings: &Value, key: &str) -> String {
    strings.get(key).and_then(Value::as_str).unwrap_or(key).to_string()
}

fn load_scale_index() -> usize {
    let Some(value) = read_setting("scale") else { return 3; };
    let Ok(scale) = value.parse::<f32>() else { return 3; };
    SCALE_FACTORS.iter().position(|candidate| (*candidate - scale).abs() < 0.001).unwrap_or(3)
}

fn save_scale_index(index: usize) -> Result<(), String> {
    let scale = SCALE_FACTORS.get(index).copied().ok_or("مقیاس انتخاب‌شده معتبر نیست.")?;
    write_setting("scale", &format!("{scale:.2}"))
}

fn load_quality_index() -> usize {
    let Some(value) = read_setting("quality") else { return 4; };
    let Ok(quality) = value.parse::<u8>() else { return 4; };
    QUALITY_LEVELS.iter().position(|candidate| *candidate == quality).unwrap_or(4)
}

fn save_quality_index(index: usize) -> Result<(), String> {
    let quality = QUALITY_LEVELS.get(index).copied().ok_or("کیفیت انتخاب‌شده معتبر نیست.")?;
    write_setting("quality", &quality.to_string())
}

fn load_index(key: &str, default: usize, max: usize) -> usize {
    read_setting(key).and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value <= max).unwrap_or(default)
}

fn load_bool(key: &str, default: bool) -> bool {
    read_setting(key).map(|value| value == "true").unwrap_or(default)
}

fn load_u32(key: &str, default: u32) -> u32 {
    read_setting(key).and_then(|value| value.parse::<u32>().ok())
        .filter(|value| *value > 0).unwrap_or(default)
}

fn save_engine_setting(key: &str, value: &str) -> Result<(), String> {
    write_setting(key, value)
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|value| value.as_secs() as i64).unwrap_or(0)
}

fn history_summary(filter: &str) -> String {
    let Ok(database) = Database::open(&database_path()) else { return "No history available yet.".into(); };
    let Ok(jobs) = database.get_recent_jobs(100) else { return "Could not read processing history.".into(); };
    let needle = filter.trim().to_lowercase();
    let filtered = jobs.iter().filter(|job| {
        needle.is_empty()
            || job.id.to_string().contains(&needle)
            || format!("{:?}", job.status).to_lowercase().contains(&needle)
            || job.root_folder.to_string_lossy().to_lowercase().contains(&needle)
    }).collect::<Vec<_>>();
    if jobs.is_empty() { return "No processing batches have been recorded yet.".into(); }
    let savings_summary = match database.get_storage_savings() {
        Ok((original, compressed, completed)) => {
            let saved = original.saturating_sub(compressed);
            let percent = if original == 0 { 0.0 } else { saved as f64 * 100.0 / original as f64 };
            format!(
                "All-time storage summary: {completed} completed images · {} original · {} output · {} saved ({percent:.1}%)",
                format_bytes(original), format_bytes(compressed), format_bytes(saved),
            )
        }
        Err(_) => "Storage summary is currently unavailable.".into(),
    };
    if filtered.is_empty() {
        return format!("{savings_summary}\\n\\nNo matching processing batches were found.");
    }
    let heading = if needle.is_empty() {
        format!("Showing {} recent batches", filtered.len())
    } else {
        format!("{} matching batches ({} recent)", filtered.len(), jobs.len())
    };
    format!("{}\\n{}\\n\\n{}", savings_summary, heading, filtered.iter().map(|job| format!(
        "#{}  ·  {:?}  ·  {} images ({} completed, {} skipped, {} failed)\\n{}",
        job.id, job.status, job.total_images, job.completed_images,
        job.skipped_images, job.failed_images, job.root_folder.display()
    )).collect::<Vec<_>>().join("\\n\\n"))
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn storage_summary(language: &str) -> String {
    let Ok(database) = Database::open(&database_path()) else {
        return if language == "fa" { "آمار فضای ذخیره‌سازی در دسترس نیست.".into() } else { "Storage savings are unavailable.".into() };
    };
    let Ok((original, compressed, completed)) = database.get_storage_savings() else {
        return if language == "fa" { "خواندن آمار فضای ذخیره‌سازی ممکن نیست.".into() } else { "Could not read storage savings.".into() };
    };
    let saved = original.saturating_sub(compressed);
    let percent = if original == 0 { 0.0 } else { saved as f64 * 100.0 / original as f64 };
    if language == "fa" {
        format!("{} تصویر تکمیل‌شده · حجم اولیه {} · حجم خروجی {} · صرفه‌جویی {} ({percent:.1}٪)", completed, format_bytes(original), format_bytes(compressed), format_bytes(saved))
    } else {
        format!("{completed} completed images · Original {} · Output {} · Saved {} ({percent:.1}%)", format_bytes(original), format_bytes(compressed), format_bytes(saved))
    }
}

fn queue_summary(language: &str) -> String {
    let Ok(database) = Database::open(&database_path()) else {
        return if language == "fa" { "خواندن صف پردازش ممکن نیست.".into() } else { "Could not read the processing queue.".into() };
    };
    let Ok(jobs) = database.get_recent_jobs(1) else {
        return if language == "fa" { "خواندن صف پردازش ممکن نیست.".into() } else { "Could not read the processing queue.".into() };
    };
    let Some(job) = jobs.first() else {
        return if language == "fa" { "هنوز کاری در صف ثبت نشده است.".into() } else { "No processing jobs have been queued yet.".into() };
    };
    let Ok(stats) = database.get_processing_stats(job.id) else {
        return if language == "fa" { "جزئیات صف در دسترس نیست.".into() } else { "Queue details are unavailable.".into() };
    };
    if language == "fa" {
        format!(
            "آخرین صف · کار شماره {} · وضعیت {:?}\n{} تصویر در صف · {} تکمیل‌شده · {} باقی‌مانده · {} ردشده · {} ناموفق",
            job.id, job.status, stats.total, stats.completed, stats.remaining, stats.skipped, stats.failed
        )
    } else {
        format!(
            "Latest queue · Job #{} · {:?}\n{} images queued · {} completed · {} remaining · {} skipped · {} failed",
            job.id, job.status, stats.total, stats.completed, stats.remaining, stats.skipped, stats.failed
        )
    }
}

fn problems_summary(filter: &str, language: &str) -> String {
    let Ok(database) = Database::open(&database_path()) else {
        return if language == "fa" { "گزارش مشکلات در دسترس نیست.".into() } else { "No problem report available.".into() };
    };
    let Ok(problems) = database.get_recent_problems(500, 0) else {
        return if language == "fa" { "خواندن گزارش مشکلات ممکن نیست.".into() } else { "Could not read problem records.".into() };
    };
    let needle = filter.trim().to_lowercase();
    let filtered = problems.iter().filter(|problem| {
        needle.is_empty()
            || problem.file_name.to_lowercase().contains(&needle)
            || problem.reason.to_lowercase().contains(&needle)
            || problem.full_path.to_string_lossy().to_lowercase().contains(&needle)
    }).collect::<Vec<_>>();
    if filtered.is_empty() {
        return if language == "fa" {
            if needle.is_empty() { "هیچ تصویر مشکل‌داری ثبت نشده است.".into() } else { "موردی با این عبارت پیدا نشد.".into() }
        } else if needle.is_empty() {
            "No problem records have been reported.".into()
        } else {
            "No matching problem records were found.".into()
        };
    }
    let heading = if language == "fa" {
        format!("{} مورد از {} مورد اخیر", filtered.len(), problems.len())
    } else {
        format!("{} matching records ({} recent)", filtered.len(), problems.len())
    };
    format!("{}\n\n{}", heading, filtered.iter().map(|problem| format!(
        "{}  ·  {:?}\n{}\n{}",
        problem.file_name, problem.status, problem.reason, problem.full_path.display()
    )).collect::<Vec<_>>().join("\n\n"))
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
    let preference = read_setting("language").unwrap_or_else(|| "auto".into());
    let (language, strings) = load_translations();
    std::env::set_var("SLINT_SCALE_FACTOR", SCALE_FACTORS[scale_index].to_string());

    let ui = MainWindow::new()?;
    ui.set_scale_index(scale_index as i32);
    let mut language_choices = vec!["auto".to_string(), "en".to_string(), "fa".to_string()];
    let mut language_labels = vec![
        tr(&strings, "language_auto"),
        tr(&strings, "language_en"),
        tr(&strings, "language_fa"),
    ];
    if let Ok(entries) = fs::read_dir(app_data_dir().join("locales")) {
        let mut custom_languages = entries.filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("json") { return None; }
                path.file_stem().and_then(|value| value.to_str()).map(str::to_ascii_lowercase)
            }).collect::<Vec<_>>();
        custom_languages.sort();
        custom_languages.dedup();
        for code in custom_languages {
            if !language_choices.contains(&code) {
                language_choices.push(code.clone());
                language_labels.push(code);
            }
        }
    }
    let language_model = language_labels.into_iter()
        .map(slint::SharedString::from).collect::<Vec<_>>();
    ui.set_language_options(slint::ModelRc::new(slint::VecModel::from(language_model)));
    ui.set_language_index(language_choices.iter().position(|choice| choice == &preference).unwrap_or(0) as i32);
    ui.set_is_rtl(language == "fa");
    ui.set_tr_app_description(tr(&strings, "app_description").into());
    ui.set_tr_native_version(tr(&strings, "native_version").into());
    ui.set_tr_workspace(tr(&strings, "workspace").into());
    ui.set_tr_dashboard(tr(&strings, "dashboard").into());
    ui.set_tr_settings(tr(&strings, "settings").into());
    ui.set_tr_history(tr(&strings, "history").into());
    ui.set_tr_problems(tr(&strings, "problems").into());
    ui.set_tr_refresh(tr(&strings, "refresh").into());
    ui.set_history_text(history_summary("").into());
    ui.set_queue_summary(queue_summary(&language).into());
    ui.set_storage_summary(storage_summary(&language).into());
    ui.set_problems_text(problems_summary("", &language).into());
    ui.set_tr_safe_processing(tr(&strings, "safe_processing").into());
    ui.set_tr_safe_message(tr(&strings, "safe_message").into());
    ui.set_tr_dashboard_title(tr(&strings, "dashboard_title").into());
    ui.set_tr_folder_title(tr(&strings, "folder_title").into());
    ui.set_tr_folder_desc(tr(&strings, "folder_desc").into());
    ui.set_tr_select_scan(tr(&strings, "select_scan").into());
    ui.set_tr_folder_empty(tr(&strings, "folder_empty").into());
    ui.set_tr_queue_empty(tr(&strings, "queue_empty").into());
    ui.set_tr_processing_status(tr(&strings, "processing_status").into());
    ui.set_tr_image_count(tr(&strings, "image_count").replace("{processed}", "0").replace("{total}", "0").into());
    ui.set_tr_migration_title(tr(&strings, "migration_title").into());
    ui.set_tr_migration_desc(tr(&strings, "migration_desc").into());
    ui.set_tr_app_settings(tr(&strings, "app_settings").into());
    ui.set_tr_scale_title(tr(&strings, "scale_title").into());
    ui.set_tr_quality_title(tr(&strings, "quality_title").into());
    ui.set_tr_quality_desc(tr(&strings, "quality_desc").into());
    ui.set_tr_engine_settings(tr(&strings, "engine_settings").into());
    ui.set_tr_output_settings(tr(&strings, "output_settings").into());
    ui.set_tr_format(tr(&strings, "format").into());
    ui.set_tr_resize(tr(&strings, "resize").into());
    ui.set_tr_jpeg(tr(&strings, "jpeg").into());
    ui.set_tr_png(tr(&strings, "png").into());
    ui.set_tr_webp(tr(&strings, "webp").into());
    ui.set_tr_metadata(tr(&strings, "metadata").into());
    ui.set_tr_progressive(tr(&strings, "progressive").into());
    ui.set_tr_icc(tr(&strings, "icc").into());
    ui.set_tr_skip_larger(tr(&strings, "skip_larger").into());
    ui.set_tr_prevent_enlargement(tr(&strings, "prevent_enlargement").into());
    ui.set_tr_keep_aspect(tr(&strings, "keep_aspect").into());
    ui.set_tr_output_mode(tr(&strings, "output_mode").into());
    ui.set_tr_output_folder(tr(&strings, "output_folder").into());
    ui.set_tr_save_settings(tr(&strings, "save_settings").into());

    ui.set_tr_scale_desc(tr(&strings, "scale_desc").into());
    ui.set_tr_save_scale(tr(&strings, "save_scale").into());
    ui.set_tr_restart(tr(&strings, "restart").into());
    ui.set_tr_restart_hint(tr(&strings, "restart_hint").into());
    ui.set_tr_appearance_title(tr(&strings, "appearance_title").into());
    ui.set_tr_appearance_desc(tr(&strings, "appearance_desc").into());
    ui.set_tr_language_title(tr(&strings, "language_title").into());
    ui.set_tr_language_desc(tr(&strings, "language_desc").into());
    ui.set_tr_language_auto(tr(&strings, "language_auto").into());
    ui.set_tr_language_en(tr(&strings, "language_en").into());
    ui.set_tr_language_fa(tr(&strings, "language_fa").into());
    ui.set_tr_start_processing(tr(&strings, "start_processing").into());
    ui.set_tr_pause_processing(tr(&strings, "pause_processing").into());
    ui.set_tr_resume_processing(tr(&strings, "resume_processing").into());
    ui.set_tr_stop_processing(tr(&strings, "stop_processing").into());
    ui.set_scale_message(tr(&strings, "scale_current").replace("{percent}", &((SCALE_FACTORS[scale_index] * 100.0).round() as u32).to_string()).into());
    let quality_index = load_quality_index();
    ui.set_quality_index(quality_index as i32);
    ui.set_quality_message(tr(&strings, "quality_current").replace("{quality}", &QUALITY_LEVELS[quality_index].to_string()).into());
    ui.set_status_message(tr(&strings, "status_ready").into());
    ui.set_format_index(load_index("format", 0, 4) as i32);
    ui.set_resize_index(load_index("resize", 0, 6) as i32);
    ui.set_subsampling_index(load_index("subsampling", 0, 4) as i32);
    ui.set_png_quality_index(load_index("png_quality", 3, 10) as i32);
    ui.set_png_optimization_index(load_index("png_optimization", 6, 6) as i32);
    ui.set_webp_quality_index(load_index("webp_quality", 6, 10) as i32);
    ui.set_output_mode_index(load_index("output_mode", 0, 1) as i32);
    ui.set_keep_metadata(load_bool("keep_metadata", false));
    ui.set_jpeg_progressive(load_bool("jpeg_progressive", true));
    ui.set_jpeg_preserve_icc(load_bool("jpeg_preserve_icc", false));
    ui.set_skip_if_larger(load_bool("skip_if_larger", true));
    ui.set_prevent_enlargement(load_bool("prevent_enlargement", true));
    ui.set_keep_aspect(load_bool("keep_aspect", false));
    ui.set_output_folder(read_setting("output_folder").unwrap_or_default().into());
    ui.set_suffix(read_setting("suffix").unwrap_or_else(|| "_compressed".into()).into());
    ui.set_resize_width(load_u32("resize_width", 1920).to_string().into());
    ui.set_resize_height(load_u32("resize_height", 1080).to_string().into());
    ui.set_resize_percentage(read_setting("resize_percentage").unwrap_or_else(|| "100".into()).into());
    ui.set_resize_edge(load_u32("resize_edge", 1920).to_string().into());


    let quality_saved_template = tr(&strings, "quality_saved");
    let quality_error_message = tr(&strings, "quality_error");
    let weak = ui.as_weak();
    ui.on_save_quality(move |index| {
        let Some(window) = weak.upgrade() else { return; };
        let index = index.clamp(0, (QUALITY_LEVELS.len() - 1) as i32) as usize;
        match save_quality_index(index) {
            Ok(()) => window.set_quality_message(quality_saved_template.replace("{quality}", &QUALITY_LEVELS[index].to_string()).into()),
            Err(_error) => window.set_quality_message(quality_error_message.clone().into()),
        }
    });

    let scale_saved_template = tr(&strings, "scale_saved");
    let scale_error_message = tr(&strings, "scale_error");
    let weak = ui.as_weak();
    ui.on_save_scale(move |index| {
        let Some(window) = weak.upgrade() else { return; };
        let index = index.clamp(0, (SCALE_FACTORS.len() - 1) as i32) as usize;
        match save_scale_index(index) {
            Ok(()) => {
                let percent = (SCALE_FACTORS[index] * 100.0).round() as u32;
                window.set_scale_message(scale_saved_template.replace("{percent}", &percent.to_string()).into());
            }
            Err(_error) => window.set_scale_message(scale_error_message.clone().into()),
        }
    });


    let language_saved_message = tr(&strings, "language_saved");
    let weak = ui.as_weak();
    let language_choices_for_save = language_choices.clone();
    ui.on_save_language(move |index| {
        let choice = language_choices_for_save.get(index as usize).map(String::as_str).unwrap_or("auto");
        if let Some(window) = weak.upgrade() {
            match write_setting("language", choice) {
                Ok(()) => window.set_language_message(language_saved_message.clone().into()),
                Err(error) => window.set_language_message(error.into()),
            }
        }
    });

    let settings_weak = ui.as_weak();
    let settings_messages = strings.clone();
    ui.on_save_engine_settings(move |format, resize, subsampling, png_quality, png_optimization, webp_quality, output_mode, metadata, progressive, icc, skip_larger, prevent_enlargement, keep_aspect, suffix, width, height, percentage, edge| {
        let values = [
            ("format", format.to_string()), ("resize", resize.to_string()),
            ("subsampling", subsampling.to_string()), ("png_quality", (png_quality * 10).to_string()),
            ("png_optimization", png_optimization.to_string()), ("webp_quality", (webp_quality * 10).to_string()),
            ("output_mode", output_mode.to_string()), ("keep_metadata", metadata.to_string()),
            ("jpeg_progressive", progressive.to_string()), ("jpeg_preserve_icc", icc.to_string()),
            ("skip_if_larger", skip_larger.to_string()), ("prevent_enlargement", prevent_enlargement.to_string()),
            ("keep_aspect", keep_aspect.to_string()),
            ("suffix", suffix.to_string()),
            ("resize_width", width.to_string()),
            ("resize_height", height.to_string()),
            ("resize_percentage", percentage.to_string()),
            ("resize_edge", edge.to_string()),
        ];
        let result = values.iter().try_for_each(|(key, value)| save_engine_setting(key, value));
        if let Some(window) = settings_weak.upgrade() {
            window.set_settings_message(match result {
                Ok(()) => tr(&settings_messages, "settings_saved").into(),
                Err(error) => error.into(),
            });
        }
    });

    let output_weak = ui.as_weak();
    let output_messages = strings.clone();
    ui.on_select_output_folder(move || {
        let weak = output_weak.clone();
        let title = tr(&output_messages, "output_folder");
        thread::spawn(move || {
            if let Some(folder) = rfd::FileDialog::new().set_title(&title).pick_folder() {
                let display = folder.display().to_string();
                let _ = write_setting("output_folder", &display);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = weak.upgrade() { window.set_output_folder(display.into()); }
                });
            }
        });
    });

    let refresh_weak = ui.as_weak();
    ui.on_refresh_data(move || {
        if let Some(window) = refresh_weak.upgrade() {
            window.set_history_text(history_summary("").into());
            window.set_queue_summary(queue_summary(&resolve_language()).into());
            window.set_storage_summary(storage_summary(&resolve_language()).into());
            window.set_problems_text(problems_summary("", &resolve_language()).into());
        }
    });

    let filter_weak = ui.as_weak();
    ui.on_filter_problems(move |filter| {
        if let Some(window) = filter_weak.upgrade() {
            let language = resolve_language();
            window.set_problems_text(problems_summary(&filter, &language).into());
        }
    });

    let history_filter_weak = ui.as_weak();
    ui.on_filter_history(move |filter| {
        if let Some(window) = history_filter_weak.upgrade() {
            window.set_history_text(history_summary(&filter).into());
        }
    });

    let current_job: Arc<Mutex<Option<(PathBuf, i64)>>> = Arc::new(Mutex::new(None));
    let command_sender: Arc<Mutex<Option<mpsc::Sender<EngineCommand>>>> = Arc::new(Mutex::new(None));
    let messages_for_scan = strings.clone();
    let job_for_scan = current_job.clone();
    let weak = ui.as_weak();
    ui.on_select_folder(move || {
        let Some(window) = weak.upgrade() else { return; };
        window.set_scan_enabled(false);
        window.set_job_ready(false);
        window.set_status_message(tr(&messages_for_scan, "status_selecting").into());
        let weak = weak.clone();
        let messages = messages_for_scan.clone();
        let job_for_scan = job_for_scan.clone();
        thread::spawn(move || {
            let folder_title = tr(&messages, "folder_title");
            let selected = rfd::FileDialog::new().set_title(&folder_title).pick_folder();
            let message = match selected {
                None => tr(&messages, "status_cancelled"),
                Some(folder) => {
                    let display_path = folder.display().to_string();
                    match scan_folder(&folder) {
                        Ok((count, inaccessible, job_id)) => {
                            if let Ok(mut active) = job_for_scan.lock() { *active = Some((folder.clone(), job_id)); }
                            let weak_for_update = weak.clone();
                            let count_label = tr(&messages, "image_count")
                                .replace("{processed}", "0")
                                .replace("{total}", &count.to_string());
                            let summary = tr(&messages, "summary_scan_done")
                                .replace("{count}", &count.to_string())
                                .replace("{inaccessible}", &inaccessible.to_string())
                                .replace("{job_id}", &job_id.to_string());
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(window) = weak_for_update.upgrade() {
                                    window.set_selected_folder(display_path.clone().into());
                                    window.set_scan_summary(summary.into());
                                    window.set_job_ready(true);
                                    window.set_processing_running(false);
                                    window.set_processing_paused(false);
                                    window.set_progress_fraction(0.0);
                                    window.set_tr_image_count(count_label.into());
                                }
                            });
                            tr(&messages, "status_scan_done").replace("{count}", &count.to_string())
                        }
                        Err(error) => tr(&messages, "status_scan_error").replace("{error}", &error),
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


    let start_messages = strings.clone();
    let start_job_state = current_job.clone();
    let start_sender_state = command_sender.clone();
    let start_weak = ui.as_weak();
    ui.on_start_processing(move || {
        let active = start_job_state.lock().ok().and_then(|value| value.clone());
        let Some((root_folder, job_id)) = active else {
            if let Some(window) = start_weak.upgrade() {
                window.set_status_message(tr(&start_messages, "processing_not_ready").into());
            }
            return;
        };
        let (command_tx, command_rx) = mpsc::channel::<EngineCommand>();
        let (event_tx, event_rx) = mpsc::channel::<EngineEvent>();
        if let Ok(mut sender) = start_sender_state.lock() { *sender = Some(command_tx); }
        if let Some(window) = start_weak.upgrade() {
            window.set_processing_running(true);
            window.set_processing_paused(false);
            window.set_job_ready(false);
            window.set_scan_enabled(false);
            window.set_status_message(tr(&start_messages, "processing_started").into());
        }

        let event_weak = start_weak.clone();
        let event_messages = start_messages.clone();
        thread::spawn(move || {
            while let Ok(event) = event_rx.recv() {
                let weak = event_weak.clone();
                let messages = event_messages.clone();
                match event {
                    EngineEvent::StatsUpdated(stats) => {
                        let status = tr(&messages, "processing_stats")
                            .replace("{processed}", &stats.processed.to_string())
                            .replace("{total}", &stats.total.to_string())
                            .replace("{completed}", &stats.completed.to_string())
                            .replace("{skipped}", &stats.skipped.to_string())
                            .replace("{failed}", &stats.failed.to_string());
                        let language = resolve_language();
                        let queue = queue_summary(&language);
                        let storage = storage_summary(&language);
                        let history = history_summary("");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(window) = weak.upgrade() {
                                let fraction = if stats.total == 0 { 0.0 } else { stats.processed as f32 / stats.total as f32 };
                                window.set_progress_fraction(fraction.clamp(0.0, 1.0));
                                window.set_tr_image_count(tr(&messages, "image_count")
                                    .replace("{processed}", &stats.processed.to_string())
                                    .replace("{total}", &stats.total.to_string()).into());
                                window.set_status_message(status.into());
                                window.set_queue_summary(queue.into());
                                window.set_storage_summary(storage.into());
                                window.set_history_text(history.into());
                            }
                        });
                    }
                    EngineEvent::ImageStarted { file_name, .. } => {
                        let status = tr(&messages, "image_started").replace("{name}", &file_name);
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(window) = weak.upgrade() { window.set_status_message(status.into()); }
                        });
                    }
                    EngineEvent::Paused => {
                        let status = tr(&messages, "processing_paused");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(window) = weak.upgrade() {
                                window.set_processing_running(false);
                                window.set_processing_paused(true);
                                window.set_status_message(status.into());
                            }
                        });
                    }
                    EngineEvent::Stopped => {
                        let status = tr(&messages, "processing_stopped");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(window) = weak.upgrade() {
                                window.set_processing_running(false);
                                window.set_processing_paused(false);
                                window.set_job_ready(true);
                                window.set_scan_enabled(true);
                                window.set_status_message(status.into());
                            }
                        });
                    }
                    EngineEvent::Completed => {
                        let status = tr(&messages, "processing_completed");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(window) = weak.upgrade() {
                                window.set_processing_running(false);
                                window.set_processing_paused(false);
                                window.set_job_ready(false);
                                window.set_scan_enabled(true);
                                window.set_status_message(status.into());
                            }
                        });
                    }
                    _ => {}
                }
            }
        });

        let db_path = database_path();
        let worker_weak = start_weak.clone();
        let worker_messages = start_messages.clone();
        thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let database = Database::open(&db_path).map_err(|error| format!("{error:#}"))?;
                                let format_index = load_index("format", 0, 4);
                let output_mode_index = load_index("output_mode", 0, 1);
                let subsampling = match load_index("subsampling", 0, 4) {
                    1 => JpegChromaSubsampling::Cs444, 2 => JpegChromaSubsampling::Cs422,
                    3 => JpegChromaSubsampling::Cs420, 4 => JpegChromaSubsampling::Cs411,
                    _ => JpegChromaSubsampling::Auto,
                };
                let output_format = match format_index {
                    1 => OutputFormat::Jpeg, 2 => OutputFormat::Png,
                    3 => OutputFormat::WebP, 4 => OutputFormat::Tiff,
                    _ => OutputFormat::Original,
                };
                let output_folder = read_setting("output_folder").map(PathBuf::from);
                let output_mode = if output_mode_index == 1 { OutputMode::SeparateFolder } else { OutputMode::BesideOriginal };
                let prevent_enlargement = load_bool("prevent_enlargement", true);
                let keep_aspect = load_bool("keep_aspect", false);
                let resize_mode = match load_index("resize", 0, 6) {
                    1 => ResizeMode::Dimensions { width: load_u32("resize_width", 1920), height: load_u32("resize_height", 1080), keep_aspect_ratio: keep_aspect, prevent_enlargement },
                    2 => ResizeMode::Percentage { percentage: read_setting("resize_percentage").and_then(|value| value.parse::<f32>().ok()).filter(|value| value.is_finite() && *value > 0.0).unwrap_or(100.0), prevent_enlargement },
                    3 => ResizeMode::ShortEdge { pixels: load_u32("resize_edge", 1920), prevent_enlargement },
                    4 => ResizeMode::LongEdge { pixels: load_u32("resize_edge", 1920), prevent_enlargement },
                    5 => ResizeMode::Width { pixels: load_u32("resize_edge", 1920), prevent_enlargement },
                    6 => ResizeMode::Height { pixels: load_u32("resize_edge", 1920), prevent_enlargement },
                    _ => ResizeMode::Original,
                };
                let settings = JobSettings {
                    root_folder: root_folder.clone(),
                    output_folder,
                    output_mode,
                    suffix: read_setting("suffix").unwrap_or_else(|| "_compressed".into()),
                    output_format,
                    quality: QUALITY_LEVELS[load_quality_index()],
                    jpeg_chroma_subsampling: subsampling,
                    png_quality: load_index("png_quality", 3, 10) as u8 * 10,
                    png_optimization_level: load_index("png_optimization", 6, 6) as u8,
                    webp_quality: load_index("webp_quality", 6, 10) as u8 * 10,
                    keep_metadata: load_bool("keep_metadata", false),
                    jpeg_progressive: load_bool("jpeg_progressive", true),
                    jpeg_preserve_icc: load_bool("jpeg_preserve_icc", false),
                    skip_if_larger: load_bool("skip_if_larger", true),
                    resize: ResizeSettings { mode: resize_mode },
                    duplicate_policy: DuplicatePolicy::SkipDuplicate,
                    ..JobSettings::default()
                };
                run_job(&database, job_id, &settings, &command_rx, &event_tx)
                    .map_err(|error| format!("{error:#}"))
            })();
            if let Err(error) = result {
                let status = tr(&worker_messages, "processing_error").replace("{error}", &error);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = worker_weak.upgrade() {
                        window.set_processing_running(false);
                        window.set_processing_paused(false);
                        window.set_job_ready(true);
                        window.set_scan_enabled(true);
                        window.set_status_message(status.into());
                    }
                });
            }
        });
    });

    let pause_sender = command_sender.clone();
    ui.on_pause_processing(move || {
        if let Ok(sender) = pause_sender.lock() {
            if let Some(sender) = sender.as_ref() { let _ = sender.send(EngineCommand::Pause); }
        }
    });

    let resume_sender = command_sender.clone();
    let resume_weak = ui.as_weak();
    ui.on_resume_processing(move || {
        if let Ok(sender) = resume_sender.lock() {
            if let Some(sender) = sender.as_ref() { let _ = sender.send(EngineCommand::Resume); }
        }
        if let Some(window) = resume_weak.upgrade() {
            window.set_processing_running(true);
            window.set_processing_paused(false);
        }
    });

    let stop_sender = command_sender.clone();
    ui.on_stop_processing(move || {
        if let Ok(sender) = stop_sender.lock() {
            if let Some(sender) = sender.as_ref() { let _ = sender.send(EngineCommand::Stop); }
        }
    });

    ui.on_restart_app(|| {
        if let Ok(executable) = std::env::current_exe() {
            if Command::new(executable).spawn().is_ok() { process::exit(0); }
        }
    });

    ui.run()?;
    Ok(())
}


#[cfg(test)]
mod localization_tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn embedded_locale_files_are_valid_and_have_matching_keys() {
        let english: Value = serde_json::from_str(EN_LOCALE).expect("English locale JSON must parse");
        let persian: Value = serde_json::from_str(FA_LOCALE).expect("Persian locale JSON must parse");
        let english_keys = english.as_object().expect("English locale must be an object")
            .keys().collect::<BTreeSet<_>>();
        let persian_keys = persian.as_object().expect("Persian locale must be an object")
            .keys().collect::<BTreeSet<_>>();
        assert_eq!(english_keys, persian_keys, "locale files must expose identical keys");
    }


    #[test]
    fn native_default_compression_settings_never_replace_originals() {
        let settings = JobSettings::default();
        assert_eq!(settings.output_mode, caesium_bulk_engine::models::OutputMode::BesideOriginal);
        assert_eq!(settings.duplicate_policy, caesium_bulk_engine::models::DuplicatePolicy::SkipDuplicate);
        assert_eq!(settings.suffix, "_compressed");
        assert_eq!(settings.concurrency, 1);
        assert!(settings.skip_if_larger);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn every_embedded_translation_value_is_a_non_empty_string() {
        for locale in [EN_LOCALE, FA_LOCALE] {
            let value: Value = serde_json::from_str(locale).expect("locale JSON must parse");
            let entries = value.as_object().expect("locale must be a JSON object");
            assert!(entries.values().all(|entry| entry.as_str().is_some_and(|text| !text.trim().is_empty())));
        }
    }
}
