use anyhow::{Context, Result};
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use caesium_bulk_engine::database::Database;
use caesium_bulk_engine::engine::run_job;
use caesium_bulk_engine::models::{
    DuplicatePolicy, EngineCommand, EngineEvent, JobSettings, JobStatus, JpegChromaSubsampling, OutputFormat,
    OutputMode, ReplaceStrategy, ResizeMode, ResizeSettings,
};
use caesium_bulk_engine::scanner::Scanner;

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|v| v.as_secs() as i64).unwrap_or(0)
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            value if value.is_control() => escaped.push_str(&format!("\\u{:04x}", value as u32)),
            value => escaped.push(value),
        }
    }
    escaped
}

fn emit_event(event: EngineEvent) {
    match event {
        EngineEvent::ImageStarted { image_id, file_name } => println!("{{\"event\":\"imageStarted\",\"imageId\":{image_id},\"fileName\":\"{}\"}}", json_escape(&file_name)),
        EngineEvent::ImageCompleted { image_id, file_name, original_size, compressed_size } => println!("{{\"event\":\"imageCompleted\",\"imageId\":{image_id},\"fileName\":\"{}\",\"originalSize\":{original_size},\"compressedSize\":{compressed_size}}}", json_escape(&file_name)),
        EngineEvent::ImageSkipped { image_id, file_name, reason } => println!("{{\"event\":\"imageSkipped\",\"imageId\":{image_id},\"fileName\":\"{}\",\"reason\":\"{}\"}}", json_escape(&file_name), json_escape(&reason)),
        EngineEvent::ImageFailed { image_id, file_name, reason } => println!("{{\"event\":\"imageFailed\",\"imageId\":{image_id},\"fileName\":\"{}\",\"reason\":\"{}\"}}", json_escape(&file_name), json_escape(&reason)),
        EngineEvent::StatsUpdated(stats) => println!("{{\"event\":\"stats\",\"total\":{},\"processed\":{},\"completed\":{},\"skipped\":{},\"failed\":{},\"remaining\":{}}}", stats.total, stats.processed, stats.completed, stats.skipped, stats.failed, stats.remaining),
        EngineEvent::Completed => println!("{{\"event\":\"completed\"}}"),
        EngineEvent::Paused => println!("{{\"event\":\"paused\"}}"),
        EngineEvent::Stopped => println!("{{\"event\":\"stopped\"}}"),
        _ => {}
    }
}

fn run_scan(database_path: &str, root_folder: &str) -> Result<()> {
    let root = Path::new(root_folder);
    if !root.is_dir() { anyhow::bail!("پوشه انتخاب‌شده وجود ندارد یا پوشه نیست."); }
    let database = Database::open(Path::new(database_path))?;
    let timestamp = now_unix();
    let job_id = database.create_job(&root.to_string_lossy(), "{}", timestamp)?;
    let result = Scanner::scan(&database, job_id, root, timestamp).context("اسکن پوشه تصاویر ناموفق بود")?;
    database.update_job_status(job_id, JobStatus::Ready, now_unix())?;
    println!("{{\"ok\":true,\"jobId\":{},\"total\":{},\"inaccessible\":{}}}", job_id, result.registered, result.inaccessible);
    Ok(())
}

fn parse_bool(value: &str, label: &str) -> Result<bool> {
    match value { "true" | "1" => Ok(true), "false" | "0" => Ok(false), _ => anyhow::bail!("مقدار {label} نامعتبر است.") }
}

fn parse_settings(args: &[String]) -> Result<(PathBuf, i64, JobSettings)> {
    if args.len() != 25 { anyhow::bail!("تعداد پارامترهای فرمان process نامعتبر است."); }
    let db_path = PathBuf::from(&args[2]);
    let job_id: i64 = args[3].parse().context("شناسه دسته نامعتبر است")?;
    let root_folder = PathBuf::from(&args[4]);
    let output_mode = match args[5].as_str() {
        "beside" => OutputMode::BesideOriginal,
        "separate" => OutputMode::SeparateFolder,
        "replace" => anyhow::bail!("جایگزینی فایل اصلی در این نسخه غیرفعال است تا از فایل‌های اصلی محافظت شود."),
        _ => anyhow::bail!("روش خروجی نامعتبر است."),
    };
    let output_folder = if args[6].is_empty() { None } else { Some(PathBuf::from(&args[6])) };
    let quality: u8 = args[8].parse().context("کیفیت نامعتبر است")?;
    let output_format = match args[9].as_str() {
        "original" => OutputFormat::Original, "jpeg" => OutputFormat::Jpeg,
        "png" => OutputFormat::Png, "webp" => OutputFormat::WebP,
        "tiff" => OutputFormat::Tiff, _ => anyhow::bail!("فرمت خروجی نامعتبر است."),
    };
    let keep_metadata = parse_bool(&args[10], "keepMetadata")?;
    let skip_if_larger = parse_bool(&args[11], "skipIfLarger")?;
    let prevent_enlargement = parse_bool(&args[15], "preventEnlargement")?;
    let keep_aspect = parse_bool(&args[16], "keepAspect")?;
    let resize_mode = match args[12].as_str() {
        "original" => ResizeMode::Original,
        "dimensions" => ResizeMode::Dimensions { width: args[13].parse()?, height: args[14].parse()?, keep_aspect_ratio: keep_aspect, prevent_enlargement },
        "percentage" => ResizeMode::Percentage { percentage: args[14].parse()?, prevent_enlargement },
        "short" => ResizeMode::ShortEdge { pixels: args[13].parse()?, prevent_enlargement },
        "long" => ResizeMode::LongEdge { pixels: args[13].parse()?, prevent_enlargement },
        "width" => ResizeMode::Width { pixels: args[13].parse()?, prevent_enlargement },
        "height" => ResizeMode::Height { pixels: args[14].parse()?, prevent_enlargement },
        _ => anyhow::bail!("حالت تغییر اندازه نامعتبر است."),
    };
    let duplicate_policy = match args[17].as_str() {
        "skip" => DuplicatePolicy::SkipDuplicate,
        "replace" => anyhow::bail!("جایگزینی فایل خروجی موجود هنوز غیرفعال است؛ گزینه رد کردن تکراری را انتخاب کنید."),
        _ => anyhow::bail!("سیاست فایل تکراری نامعتبر است."),
    };
    let concurrency: u8 = args[18].parse().context("تعداد پردازش هم‌زمان نامعتبر است")?;
    let jpeg_chroma_subsampling = match args[19].as_str() {
        "444" => JpegChromaSubsampling::Cs444,
        "422" => JpegChromaSubsampling::Cs422,
        "420" => JpegChromaSubsampling::Cs420,
        "411" => JpegChromaSubsampling::Cs411,
        "auto" => JpegChromaSubsampling::Auto,
        _ => anyhow::bail!("تنظیم Chroma Subsampling نامعتبر است."),
    };
    let jpeg_progressive = parse_bool(&args[20], "jpegProgressive")?;
    let jpeg_preserve_icc = parse_bool(&args[21], "jpegPreserveIcc")?;
    let png_quality: u8 = args[22].parse().context("کیفیت PNG نامعتبر است")?;
    let png_optimization_level: u8 = args[23].parse().context("سطح بهینه‌سازی PNG نامعتبر است")?;
    let webp_quality: u8 = args[24].parse().context("کیفیت WebP نامعتبر است")?;
    if png_quality > 100 || png_optimization_level > 6 || webp_quality > 100 {
        anyhow::bail!("تنظیمات PNG یا WebP خارج از محدوده مجاز است.");
    }
    if concurrency != 1 { anyhow::bail!("در نسخه فعلی فقط یک پردازشگر ترتیبی فعال است؛ تعداد هم‌زمان را روی ۱ قرار دهید."); }
    let settings = JobSettings {
        root_folder, output_folder, output_mode, replace_strategy: ReplaceStrategy::Immediate,
        duplicate_policy, suffix: args[7].clone(), quality, output_format, keep_metadata,
        jpeg_chroma_subsampling, jpeg_progressive, jpeg_preserve_icc, png_quality, png_optimization_level, webp_quality,
        skip_if_larger, concurrency, resize: ResizeSettings { mode: resize_mode },
    };
    settings.validate().map_err(anyhow::Error::msg)?;
    Ok((db_path, job_id, settings))
}

fn run_process(args: &[String]) -> Result<()> {
    let (database_path, job_id, mut settings) = parse_settings(args)?;
    settings.root_folder = std::fs::canonicalize(&settings.root_folder)
        .context("دسترسی به پوشه ورودی ممکن نیست")?;
    if let Some(output) = &settings.output_folder {
        std::fs::create_dir_all(output).context("ساخت پوشه خروجی ممکن نشد")?;
        let canonical_output = std::fs::canonicalize(output).context("خواندن مسیر پوشه خروجی ممکن نشد")?;
        if canonical_output.starts_with(&settings.root_folder) {
            anyhow::bail!("برای جلوگیری از اسکن مجدد خروجی‌ها، پوشه خروجی نباید داخل پوشه ورودی باشد.");
        }
        settings.output_folder = Some(canonical_output);
    }
    let database = Database::open(&database_path)?;
    let (command_tx, command_rx) = mpsc::channel::<EngineCommand>();
    let (event_tx, event_rx) = mpsc::channel::<EngineEvent>();
    // فرمان‌ها از stdin دریافت می‌شوند؛ Electron می‌تواند در حین اجرا pause/resume/stop بفرستد.
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break; };
            let command = match line.trim() {
                "pause" => Some(EngineCommand::Pause),
                "resume" => Some(EngineCommand::Resume),
                "stop" => Some(EngineCommand::Stop),
                _ => None,
            };
            if let Some(command) = command {
                if command_tx.send(command).is_err() { break; }
            }
        }
        // با بسته‌شدن stdin، worker در مرز بعدی امن متوقف می‌شود.
    });
    let worker = thread::spawn(move || run_job(&database, job_id, &settings, &command_rx, &event_tx));
    for event in event_rx { emit_event(event); }
    worker.join().map_err(|_| anyhow::anyhow!("پردازشگر به‌طور غیرمنتظره متوقف شد"))??;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("scan") if args.len() == 4 => run_scan(&args[2], &args[3]),
        Some("process") => run_process(&args),
        _ => Err(anyhow::anyhow!("فرمان نامعتبر است. استفاده: scan <database> <folder> یا process <settings>")),
    };
    if let Err(error) = result {
        println!("{{\"event\":\"error\",\"message\":\"{}\"}}", json_escape(&format!("{error:#}")));
        std::process::exit(1);
    }
}
