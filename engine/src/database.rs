
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

use crate::models::{
    ImageRecord, ImageStatus, JobRecord, JobStatus, ProblemRecord,
};

#[derive(Debug, Clone)]
pub struct OperationRecord {
    pub image_id: i64,
    pub source_path: String,
    pub destination_path: String,
    pub temporary_path: String,
    pub backup_path: Option<String>,
    pub status: String,
}

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)
            .context("باز کردن پایگاه داده ناموفق بود")?;

        let database = Self { connection };
        database.initialize()?;
        Ok(database)
    }

    pub fn open_in_memory() -> Result<Self> {
        let connection = Connection::open_in_memory()?;
        let database = Self { connection };
        database.initialize()?;
        Ok(database)
    }

    fn initialize(&self) -> Result<()> {
        self.connection.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = FULL;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                root_folder TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'scanning',
                total_images INTEGER NOT NULL DEFAULT 0,
                processed_images INTEGER NOT NULL DEFAULT 0,
                completed_images INTEGER NOT NULL DEFAULT 0,
                skipped_images INTEGER NOT NULL DEFAULT 0,
                failed_images INTEGER NOT NULL DEFAULT 0,
                settings_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_jobs_root
            ON jobs(root_folder, id DESC);

            CREATE TABLE IF NOT EXISTS images (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                job_id INTEGER NOT NULL,
                relative_path TEXT NOT NULL,
                file_name TEXT NOT NULL,
                source_path TEXT NOT NULL,
                output_path TEXT,
                status TEXT NOT NULL DEFAULT 'pending',
                error_message TEXT,
                original_size INTEGER,
                compressed_size INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                FOREIGN KEY(job_id) REFERENCES jobs(id)
                    ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_images_queue
            ON images(job_id, status, id);

            CREATE INDEX IF NOT EXISTS idx_images_output
            ON images(output_path);

            CREATE TABLE IF NOT EXISTS problems (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                image_id INTEGER NOT NULL,
                job_id INTEGER NOT NULL,
                file_name TEXT NOT NULL,
                full_path TEXT NOT NULL,
                status TEXT NOT NULL,
                reason TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                FOREIGN KEY(image_id) REFERENCES images(id)
                    ON DELETE CASCADE,
                FOREIGN KEY(job_id) REFERENCES jobs(id)
                    ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_problems_job
            ON problems(job_id, timestamp DESC);

            CREATE TABLE IF NOT EXISTS operations (
                image_id INTEGER PRIMARY KEY,
                source_path TEXT NOT NULL,
                destination_path TEXT NOT NULL,
                temporary_path TEXT NOT NULL,
                backup_path TEXT,
                status TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                FOREIGN KEY(image_id) REFERENCES images(id)
                    ON DELETE CASCADE
            );
            "
        )?;

        Ok(())
    }

    pub fn create_job(
        &self,
        root_folder: &str,
        settings_json: &str,
        timestamp: i64,
    ) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO jobs
             (root_folder, status, settings_json, created_at, updated_at)
             VALUES (?1, 'scanning', ?2, ?3, ?3)",
            params![root_folder, settings_json, timestamp],
        )?;

        Ok(self.connection.last_insert_rowid())
    }

    pub fn find_latest_job(
        &self,
        root_folder: &str,
    ) -> Result<Option<JobRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT id, root_folder, status, total_images,
                    processed_images, completed_images, skipped_images,
                    failed_images, created_at, updated_at
             FROM jobs
             WHERE root_folder = ?1
             ORDER BY id DESC
             LIMIT 1"
        )?;

        let result = statement
            .query_row(params![root_folder], |row| {
                Ok(JobRecord {
                    id: row.get(0)?,
                    root_folder: PathBuf::from(row.get::<_, String>(1)?),
                    status: parse_job_status(&row.get::<_, String>(2)?),
                    total_images: row.get(3)?,
                    processed_images: row.get(4)?,
                    completed_images: row.get(5)?,
                    skipped_images: row.get(6)?,
                    failed_images: row.get(7)?,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                })
            })
            .optional()?;

        Ok(result)
    }

    pub fn get_recent_jobs(&self, limit: u32) -> Result<Vec<JobRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT id, root_folder, status, total_images, processed_images,
                    completed_images, skipped_images, failed_images, created_at, updated_at
             FROM jobs ORDER BY id DESC LIMIT ?1"
        )?;
        let rows = statement.query_map(params![limit], |row| {
            Ok(JobRecord {
                id: row.get(0)?,
                root_folder: PathBuf::from(row.get::<_, String>(1)?),
                status: parse_job_status(&row.get::<_, String>(2)?),
                total_images: row.get(3)?,
                processed_images: row.get(4)?,
                completed_images: row.get(5)?,
                skipped_images: row.get(6)?,
                failed_images: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
            })
        })?;
        let mut jobs = Vec::new();
        for row in rows { jobs.push(row?); }
        Ok(jobs)
    }

    /// Aggregate completed-image byte counts across all recorded jobs.
    pub fn get_storage_savings(&self) -> Result<(u64, u64, u64)> {
        self.connection.query_row(
            "SELECT
                COALESCE(SUM(original_size), 0),
                COALESCE(SUM(compressed_size), 0),
                COUNT(*)
             FROM images
             WHERE status = 'completed'
               AND original_size IS NOT NULL
               AND compressed_size IS NOT NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).map_err(Into::into)
    }

    pub fn add_image(
        &self,
        job_id: i64,
        relative_path: &str,
        file_name: &str,
        source_path: &str,
        timestamp: i64,
    ) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO images
             (job_id, relative_path, file_name, source_path,
              status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?5)",
            params![
                job_id,
                relative_path,
                file_name,
                source_path,
                timestamp
            ],
        )?;

        Ok(self.connection.last_insert_rowid())
    }

    pub fn next_pending_image(
        &self,
        job_id: i64,
    ) -> Result<Option<ImageRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT id, job_id, relative_path, file_name,
                    source_path, output_path, status, error_message,
                    original_size, compressed_size, created_at, updated_at
             FROM images
             WHERE job_id = ?1 AND status = 'pending'
             ORDER BY id
             LIMIT 1"
        )?;

        Ok(statement
            .query_row(params![job_id], map_image)
            .optional()?)
    }

    pub fn update_image_status(
        &self,
        image_id: i64,
        status: ImageStatus,
        error_message: Option<&str>,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE images
             SET status = ?1, error_message = ?2, updated_at = ?3
             WHERE id = ?4",
            params![
                image_status_text(status),
                error_message,
                timestamp,
                image_id
            ],
        )?;

        Ok(())
    }

    pub fn complete_image(
        &self,
        image_id: i64,
        output_path: &str,
        original_size: u64,
        compressed_size: u64,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE images
             SET status = 'completed',
                 output_path = ?1,
                 original_size = ?2,
                 compressed_size = ?3,
                 error_message = NULL,
                 updated_at = ?4
             WHERE id = ?5",
            params![
                output_path,
                original_size,
                compressed_size,
                timestamp,
                image_id
            ],
        )?;

        Ok(())
    }

    pub fn update_job_status(
        &self,
        job_id: i64,
        status: JobStatus,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE jobs
             SET status = ?1, updated_at = ?2
             WHERE id = ?3",
            params![job_status_text(status), timestamp, job_id],
        )?;

        Ok(())
    }

    pub fn update_job_counts(
        &self,
        job_id: i64,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE jobs SET
                total_images = (
                    SELECT COUNT(*) FROM images WHERE job_id = ?1
                ),
                processed_images = (
                    SELECT COUNT(*) FROM images
                    WHERE job_id = ?1
                    AND status IN ('completed', 'skipped', 'failed')
                ),
                completed_images = (
                    SELECT COUNT(*) FROM images
                    WHERE job_id = ?1 AND status = 'completed'
                ),
                skipped_images = (
                    SELECT COUNT(*) FROM images
                    WHERE job_id = ?1 AND status = 'skipped'
                ),
                failed_images = (
                    SELECT COUNT(*) FROM images
                    WHERE job_id = ?1 AND status = 'failed'
                ),
                updated_at = ?2
             WHERE id = ?1",
            params![job_id, timestamp],
        )?;

        Ok(())
    }

    pub fn add_problem(
        &self,
        problem: &ProblemRecord,
        job_id: i64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO problems
             (image_id, job_id, file_name, full_path,
              status, reason, timestamp)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                problem.image_id,
                job_id,
                problem.file_name,
                problem.full_path.to_string_lossy().to_string(),
                image_status_text(problem.status),
                problem.reason,
                problem.timestamp
            ],
        )?;

        Ok(())
    }

    pub fn get_processing_stats(
        &self,
        job_id: i64,
    ) -> Result<crate::models::ProcessingStats> {
        let mut stats = self.connection.query_row(
            "SELECT
                COUNT(*),
                SUM(CASE WHEN status IN ('completed', 'skipped', 'failed') THEN 1 ELSE 0 END),
                SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END),
                SUM(CASE WHEN status = 'skipped' THEN 1 ELSE 0 END),
                SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END)
             FROM images WHERE job_id = ?1",
            params![job_id],
            |row| {
                Ok(crate::models::ProcessingStats {
                    total: row.get::<_, Option<u64>>(0)?.unwrap_or(0),
                    processed: row.get::<_, Option<u64>>(1)?.unwrap_or(0),
                    completed: row.get::<_, Option<u64>>(2)?.unwrap_or(0),
                    skipped: row.get::<_, Option<u64>>(3)?.unwrap_or(0),
                    failed: row.get::<_, Option<u64>>(4)?.unwrap_or(0),
                    remaining: 0,
                })
            },
        )?;
        stats.update_remaining();
        Ok(stats)
    }

    pub fn cancel_uninstalled_operation(&self, image_id: i64, timestamp: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE operations SET status = 'cancelled', updated_at = ?1
             WHERE image_id = ?2 AND status IN ('planned', 'compressing', 'skipped_larger')",
            params![timestamp, image_id],
        )?;
        Ok(())
    }

    pub fn problem_count(&self, job_id: i64) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM problems WHERE job_id = ?1",
            params![job_id],
            |row| row.get(0),
        )?)
    }

    pub fn get_problems(
        &self,
        job_id: i64,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ProblemRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT image_id, file_name, full_path,
                    status, reason, timestamp
             FROM problems
             WHERE job_id = ?1
             ORDER BY timestamp DESC, id DESC
             LIMIT ?2 OFFSET ?3"
        )?;

        let rows = statement.query_map(
            params![job_id, limit, offset],
            |row| {
                Ok(ProblemRecord {
                    image_id: row.get(0)?,
                    file_name: row.get(1)?,
                    full_path: PathBuf::from(row.get::<_, String>(2)?),
                    status: parse_image_status(&row.get::<_, String>(3)?),
                    reason: row.get(4)?,
                    timestamp: row.get(5)?,
                })
            },
        )?;

        let mut problems = Vec::new();

        for row in rows {
            problems.push(row?);
        }

        Ok(problems)
    }

    /// Return the newest problem records across all processing batches.
    pub fn get_recent_problems(&self, limit: u32, offset: u32) -> Result<Vec<ProblemRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT image_id, file_name, full_path, status, reason, timestamp
             FROM problems
             ORDER BY timestamp DESC, id DESC
             LIMIT ?1 OFFSET ?2"
        )?;
        let rows = statement.query_map(params![limit, offset], |row| {
            Ok(ProblemRecord {
                image_id: row.get(0)?,
                file_name: row.get(1)?,
                full_path: PathBuf::from(row.get::<_, String>(2)?),
                status: parse_image_status(&row.get::<_, String>(3)?),
                reason: row.get(4)?,
                timestamp: row.get(5)?,
            })
        })?;
        let mut problems = Vec::new();
        for row in rows { problems.push(row?); }
        Ok(problems)
    }

    // ثبت عملیات قبل از ایجاد یا نصب خروجی
    pub fn begin_operation(
        &self,
        image_id: i64,
        source_path: &str,
        destination_path: &str,
        temporary_path: &str,
        timestamp: i64,
    ) -> Result<()> {
        let existing_status: Option<String> = self.connection
            .query_row(
                "SELECT status FROM operations WHERE image_id = ?1",
                params![image_id],
                |row| row.get(0),
            )
            .optional()?;

        if let Some(status) = existing_status {
            if status != "completed" && status != "cancelled" {
                anyhow::bail!(
                    "برای تصویر {image_id} عملیات نیمه‌تمام وجود دارد؛ ابتدا باید بازیابی شود."
                );
            }
        }

        self.connection.execute(
            "INSERT INTO operations
             (image_id, source_path, destination_path,
              temporary_path, backup_path, status, updated_at)
             VALUES (?1, ?2, ?3, ?4, NULL, 'planned', ?5)
             ON CONFLICT(image_id) DO UPDATE SET
                source_path = excluded.source_path,
                destination_path = excluded.destination_path,
                temporary_path = excluded.temporary_path,
                backup_path = NULL,
                status = 'planned',
                updated_at = excluded.updated_at",
            params![
                image_id,
                source_path,
                destination_path,
                temporary_path,
                timestamp
            ],
        )?;

        Ok(())
    }

    // ثبت مرحله عملیات و مسیر پشتیبان در صورت وجود
    pub fn update_operation(
        &self,
        image_id: i64,
        status: &str,
        backup_path: Option<&str>,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE operations
             SET status = ?1,
                 backup_path = COALESCE(?2, backup_path),
                 updated_at = ?3
             WHERE image_id = ?4",
            params![status, backup_path, timestamp, image_id],
        )?;

        Ok(())
    }

    pub fn get_operation(
        &self,
        image_id: i64,
    ) -> Result<Option<OperationRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT image_id, source_path, destination_path,
                    temporary_path, backup_path, status
             FROM operations
             WHERE image_id = ?1"
        )?;

        Ok(statement
            .query_row(params![image_id], |row| {
                Ok(OperationRecord {
                    image_id: row.get(0)?,
                    source_path: row.get(1)?,
                    destination_path: row.get(2)?,
                    temporary_path: row.get(3)?,
                    backup_path: row.get(4)?,
                    status: row.get(5)?,
                })
            })
            .optional()?)
    }

    pub fn pending_recovery_operations(
        &self,
    ) -> Result<Vec<OperationRecord>> {
        let mut statement = self.connection.prepare(
            "SELECT image_id, source_path, destination_path,
                    temporary_path, backup_path, status
             FROM operations
             WHERE status NOT IN ('completed', 'cancelled')
             ORDER BY updated_at"
        )?;

        let rows = statement.query_map([], |row| {
            Ok(OperationRecord {
                image_id: row.get(0)?,
                source_path: row.get(1)?,
                destination_path: row.get(2)?,
                temporary_path: row.get(3)?,
                backup_path: row.get(4)?,
                status: row.get(5)?,
            })
        })?;

        let mut operations = Vec::new();

        for row in rows {
            operations.push(row?);
        }

        Ok(operations)
    }

    pub fn finish_operation(
        &self,
        image_id: i64,
        timestamp: i64,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE operations
             SET status = 'completed', updated_at = ?1
             WHERE image_id = ?2",
            params![timestamp, image_id],
        )?;

        Ok(())
    }

    // پس از خاموشی ناگهانی، تصاویر در حال پردازش دوباره pending می‌شوند.
    // عملیات جایگزینی جداگانه در جدول operations برای بازیابی باقی می‌ماند.
    pub fn recover_interrupted_images(
        &self,
        timestamp: i64,
    ) -> Result<u64> {
        let changed = self.connection.execute(
            "UPDATE images
             SET status = 'pending',
                 error_message = 'پردازش به دلیل توقف غیرمنتظره متوقف شد؛ آماده ادامه است.',
                 updated_at = ?1
             WHERE status = 'processing'
             AND id NOT IN (
                 SELECT image_id FROM operations
                 WHERE status NOT IN ('completed', 'cancelled')
             )",
            params![timestamp],
        )?;

        Ok(changed as u64)
    }

    // این عملیات فقط رکوردهای SQLite را پاک می‌کند.
    // هیچ فایل تصویری، خروجی یا نسخه پشتیبانی حذف نمی‌شود.
    pub fn reset_database(&mut self) -> Result<()> {
        let active_jobs: u64 = self.connection.query_row(
            "SELECT COUNT(*) FROM jobs WHERE status IN ('scanning', 'running', 'pausing', 'paused', 'stopping')",
            [],
            |row| row.get(0),
        )?;
        let unfinished_operations: u64 = self.connection.query_row(
            "SELECT COUNT(*) FROM operations WHERE status NOT IN ('completed', 'cancelled')",
            [],
            |row| row.get(0),
        )?;
        if active_jobs > 0 || unfinished_operations > 0 {
            anyhow::bail!("بازنشانی پایگاه داده تا زمان توقف کامل کار و تعیین تکلیف عملیات نیمه‌تمام مجاز نیست.");
        }

        let transaction = self.connection.transaction()?;

        transaction.execute("DELETE FROM problems", [])?;
        transaction.execute("DELETE FROM operations", [])?;
        transaction.execute("DELETE FROM images", [])?;
        transaction.execute("DELETE FROM jobs", [])?;

        transaction.commit()?;
        Ok(())
    }
}

fn map_image(row: &rusqlite::Row<'_>) -> rusqlite::Result<ImageRecord> {
    Ok(ImageRecord {
        id: row.get(0)?,
        job_id: row.get(1)?,
        relative_path: row.get(2)?,
        file_name: row.get(3)?,
        source_path: PathBuf::from(row.get::<_, String>(4)?),
        output_path: row
            .get::<_, Option<String>>(5)?
            .map(PathBuf::from),
        status: parse_image_status(&row.get::<_, String>(6)?),
        error_message: row.get(7)?,
        original_size: row.get(8)?,
        compressed_size: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn image_status_text(status: ImageStatus) -> &'static str {
    match status {
        ImageStatus::Pending => "pending",
        ImageStatus::Processing => "processing",
        ImageStatus::Completed => "completed",
        ImageStatus::Skipped => "skipped",
        ImageStatus::Failed => "failed",
    }
}

fn parse_image_status(value: &str) -> ImageStatus {
    match value {
        "processing" => ImageStatus::Processing,
        "completed" => ImageStatus::Completed,
        "skipped" => ImageStatus::Skipped,
        "failed" => ImageStatus::Failed,
        _ => ImageStatus::Pending,
    }
}

fn job_status_text(status: JobStatus) -> &'static str {
    match status {
        JobStatus::Scanning => "scanning",
        JobStatus::Ready => "ready",
        JobStatus::Running => "running",
        JobStatus::Pausing => "pausing",
        JobStatus::Paused => "paused",
        JobStatus::Stopping => "stopping",
        JobStatus::Stopped => "stopped",
        JobStatus::Completed => "completed",
        JobStatus::Failed => "failed",
    }
}

fn parse_job_status(value: &str) -> JobStatus {
    match value {
        "ready" => JobStatus::Ready,
        "running" => JobStatus::Running,
        "pausing" => JobStatus::Pausing,
        "paused" => JobStatus::Paused,
        "stopping" => JobStatus::Stopping,
        "stopped" => JobStatus::Stopped,
        "completed" => JobStatus::Completed,
        "failed" => JobStatus::Failed,
        _ => JobStatus::Scanning,
    }
}
