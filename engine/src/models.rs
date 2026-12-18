
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpegChromaSubsampling {
    Cs444,
    Cs422,
    Cs420,
    Cs411,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    BesideOriginal,
    SeparateFolder,
    ReplaceOriginal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceStrategy {
    Immediate,
    PreviewAndConfirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    ReplaceExisting,
    SkipDuplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingJobChoice {
    StartFromBeginning,
    ContinuePrevious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageStatus {
    Pending,
    Processing,
    Completed,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Scanning,
    Ready,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Original,
    Jpeg,
    Png,
    WebP,
    Tiff,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResizeMode {
    Original,

    Dimensions {
        width: u32,
        height: u32,
        keep_aspect_ratio: bool,
        prevent_enlargement: bool,
    },

    Percentage {
        percentage: f32,
        prevent_enlargement: bool,
    },

    ShortEdge {
        pixels: u32,
        prevent_enlargement: bool,
    },

    LongEdge {
        pixels: u32,
        prevent_enlargement: bool,
    },

    Width {
        pixels: u32,
        prevent_enlargement: bool,
    },

    Height {
        pixels: u32,
        prevent_enlargement: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResizeSettings {
    pub mode: ResizeMode,
}

impl Default for ResizeSettings {
    fn default() -> Self {
        Self {
            mode: ResizeMode::Original,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobSettings {
    pub root_folder: PathBuf,
    pub output_folder: Option<PathBuf>,
    pub output_mode: OutputMode,
    pub replace_strategy: ReplaceStrategy,
    pub duplicate_policy: DuplicatePolicy,
    pub suffix: String,
    pub quality: u8,
    pub output_format: OutputFormat,
    pub keep_metadata: bool,
    pub jpeg_chroma_subsampling: JpegChromaSubsampling,
    pub jpeg_progressive: bool,
    pub jpeg_preserve_icc: bool,
    pub png_quality: u8,
    pub png_optimization_level: u8,
    pub webp_quality: u8,
    pub skip_if_larger: bool,
    pub concurrency: u8,
    pub resize: ResizeSettings,
}

impl Default for JobSettings {
    fn default() -> Self {
        Self {
            root_folder: PathBuf::new(),
            output_folder: None,
            output_mode: OutputMode::BesideOriginal,
            replace_strategy: ReplaceStrategy::Immediate,
            duplicate_policy: DuplicatePolicy::SkipDuplicate,
            suffix: "_compressed".to_string(),
            quality: 80,
            output_format: OutputFormat::Original,
            keep_metadata: false,
            jpeg_chroma_subsampling: JpegChromaSubsampling::Auto,
            jpeg_progressive: true,
            jpeg_preserve_icc: false,
            png_quality: 30,
            png_optimization_level: 6,
            webp_quality: 60,
            skip_if_larger: true,
            concurrency: 1,
            resize: ResizeSettings::default(),
        }
    }
}

impl JobSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.quality > 100 {
            return Err("کیفیت باید بین ۰ تا ۱۰۰ باشد.".to_string());
        }

        if self.concurrency == 0 {
            return Err("تعداد پردازش هم‌زمان باید حداقل ۱ باشد.".to_string());
        }

        if self.suffix.trim().is_empty()
            && self.output_mode == OutputMode::BesideOriginal
        {
            return Err("پسوند نام فایل خروجی نمی‌تواند خالی باشد.".to_string());
        }

        if self.output_mode == OutputMode::SeparateFolder
            && self.output_folder.is_none()
        {
            return Err("پوشه مقصد خروجی انتخاب نشده است.".to_string());
        }

        if self.output_mode == OutputMode::ReplaceOriginal
            && self.replace_strategy == ReplaceStrategy::PreviewAndConfirm
            && self.concurrency != 1
        {
            return Err(
                "برای جایگزینی پس از تأیید نهایی، فعلاً پردازش هم‌زمان باید ۱ باشد."
                    .to_string(),
            );
        }

        if let ResizeMode::Percentage { percentage, .. } = &self.resize.mode {
            if !percentage.is_finite() || *percentage <= 0.0 {
                return Err("درصد تغییر اندازه باید عددی بزرگ‌تر از صفر باشد.".to_string());
            }
        }

        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ImageRecord {
    pub id: i64,
    pub job_id: i64,
    pub relative_path: String,
    pub file_name: String,
    pub source_path: PathBuf,
    pub output_path: Option<PathBuf>,
    pub status: ImageStatus,
    pub error_message: Option<String>,
    pub original_size: Option<u64>,
    pub compressed_size: Option<u64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct JobRecord {
    pub id: i64,
    pub root_folder: PathBuf,
    pub status: JobStatus,
    pub total_images: u64,
    pub processed_images: u64,
    pub completed_images: u64,
    pub skipped_images: u64,
    pub failed_images: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessingStats {
    pub total: u64,
    pub processed: u64,
    pub completed: u64,
    pub skipped: u64,
    pub failed: u64,
    pub remaining: u64,
}

impl ProcessingStats {
    pub fn update_remaining(&mut self) {
        self.remaining = self.total.saturating_sub(self.processed);
    }
}

#[derive(Debug, Clone)]
pub struct ProblemRecord {
    pub image_id: i64,
    pub file_name: String,
    pub full_path: PathBuf,
    pub status: ImageStatus,
    pub reason: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone)]
pub enum EngineCommand {
    Pause,
    Resume,
    Stop,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    ScanStarted,

    ScanProgress {
        discovered: u64,
    },

    ScanCompleted {
        total: u64,
    },

    ImageStarted {
        image_id: i64,
        file_name: String,
    },

    ImageCompleted {
        image_id: i64,
        file_name: String,
        original_size: u64,
        compressed_size: u64,
    },

    ImageSkipped {
        image_id: i64,
        file_name: String,
        reason: String,
    },

    ImageFailed {
        image_id: i64,
        file_name: String,
        reason: String,
    },

    StatsUpdated(ProcessingStats),

    Paused,
    Stopped,
    Completed,
}
