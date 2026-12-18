use anyhow::{Context, Result};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::compressor::compress_one;
use crate::database::Database;
use crate::models::{
    EngineCommand, EngineEvent, ImageStatus, JobSettings, JobStatus, ProblemRecord,
};
use crate::scanner::Scanner;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

fn send_event(sender: &Sender<EngineEvent>, event: EngineEvent) {
    let _ = sender.send(event);
}

fn handle_boundary_command(
    command: EngineCommand,
    receiver: &Receiver<EngineCommand>,
    database: &Database,
    job_id: i64,
    events: &Sender<EngineEvent>,
) -> Result<bool> {
    match command {
        EngineCommand::Stop => {
            database.update_job_status(job_id, JobStatus::Stopped, now_unix())?;
            send_event(events, EngineEvent::Stopped);
            Ok(false)
        }
        EngineCommand::Pause => {
            database.update_job_status(job_id, JobStatus::Paused, now_unix())?;
            send_event(events, EngineEvent::Paused);
            loop {
                match receiver.recv() {
                    Ok(EngineCommand::Resume) => {
                        database.update_job_status(job_id, JobStatus::Running, now_unix())?;
                        break;
                    }
                    Ok(EngineCommand::Stop) | Err(_) => {
                        database.update_job_status(job_id, JobStatus::Stopped, now_unix())?;
                        send_event(events, EngineEvent::Stopped);
                        return Ok(false);
                    }
                    Ok(EngineCommand::Pause) => {}
                }
            }
            Ok(true)
        }
        EngineCommand::Resume => Ok(true),
    }
}

/// Scans the selected folder and persists every discovered image before processing starts.
/// The scan is streaming: paths are inserted into SQLite one at a time.
pub fn scan_job(
    database: &Database,
    job_id: i64,
    settings: &JobSettings,
    events: &Sender<EngineEvent>,
) -> Result<u64> {
    settings.validate().map_err(anyhow::Error::msg)?;
    database.update_job_status(job_id, JobStatus::Scanning, now_unix())?;
    send_event(events, EngineEvent::ScanStarted);

    let scan = Scanner::scan(database, job_id, &settings.root_folder, now_unix())
        .context("اسکن پوشه تصاویر ناموفق بود")?;

    database.update_job_status(job_id, JobStatus::Ready, now_unix())?;
    send_event(events, EngineEvent::ScanCompleted {
        total: scan.registered,
    });
    Ok(scan.registered)
}

/// Runs one sequential worker. Pause and Stop are observed between files, so the
/// currently running compression is always allowed to finish before either action.
/// No source image is deleted or replaced by this worker.
pub fn run_job(
    database: &Database,
    job_id: i64,
    settings: &JobSettings,
    commands: &Receiver<EngineCommand>,
    events: &Sender<EngineEvent>,
) -> Result<()> {
    settings.validate().map_err(anyhow::Error::msg)?;
    database.recover_interrupted_images(now_unix())?;
    database.update_job_status(job_id, JobStatus::Running, now_unix())?;

    loop {
        match commands.try_recv() {
            Ok(command) => {
                if !handle_boundary_command(command, commands, database, job_id, events)? {
                    return Ok(());
                }
            }
            Err(TryRecvError::Disconnected) => {
                // Losing the controller must never make the worker run unattended.
                database.update_job_status(job_id, JobStatus::Stopped, now_unix())?;
                send_event(events, EngineEvent::Stopped);
                return Ok(());
            }
            Err(TryRecvError::Empty) => {}
        }

        let Some(image) = database.next_pending_image(job_id)? else {
            database.update_job_counts(job_id, now_unix())?;
            database.update_job_status(job_id, JobStatus::Completed, now_unix())?;
            if let Ok(stats) = database.get_processing_stats(job_id) {
                send_event(events, EngineEvent::StatsUpdated(stats));
            }
            send_event(events, EngineEvent::Completed);
            return Ok(());
        };

        database.update_image_status(image.id, ImageStatus::Processing, None, now_unix())?;
        send_event(events, EngineEvent::ImageStarted {
            image_id: image.id,
            file_name: image.file_name.clone(),
        });

        // Validate image headers before invoking Caesium. Files with unreadable or
        // corrupt headers are recorded as skipped so one bad file does not count
        // as a processing failure or interrupt the remaining queue.
        let source_readable = image::image_dimensions(&image.source_path);
        if let Err(error) = source_readable {
            let reason = format!("فایل تصویر قابل خواندن نیست یا سربرگ آن خراب است: {error}");
            database.update_image_status(
                image.id,
                ImageStatus::Skipped,
                Some(&reason),
                now_unix(),
            )?;
            database.add_problem(
                &ProblemRecord {
                    image_id: image.id,
                    file_name: image.file_name.clone(),
                    full_path: image.source_path.clone(),
                    status: ImageStatus::Skipped,
                    reason: reason.clone(),
                    timestamp: now_unix(),
                },
                job_id,
            )?;
            send_event(events, EngineEvent::ImageSkipped {
                image_id: image.id,
                file_name: image.file_name.clone(),
                reason,
            });
        } else {
            match compress_one(database, &image, settings) {
                Ok(result) if result.skipped => {
                    send_event(events, EngineEvent::ImageSkipped {
                        image_id: image.id,
                        file_name: image.file_name.clone(),
                        reason: "طبق تنظیمات، خروجی برای این تصویر نصب نشد.".to_string(),
                    });
                }
                Ok(result) => {
                    send_event(events, EngineEvent::ImageCompleted {
                        image_id: image.id,
                        file_name: image.file_name.clone(),
                        original_size: result.original_size,
                        compressed_size: result.compressed_size,
                    });
                }
                Err(error) => {
                    let reason = format!("{error:#}");
                    // Only operations that have not reached the install stage are marked
                    // cancelled. Installed/uncertain operations remain journaled for review.
                    database.cancel_uninstalled_operation(image.id, now_unix())?;
                    database.update_image_status(
                        image.id,
                        ImageStatus::Failed,
                        Some(&reason),
                        now_unix(),
                    )?;
                    database.add_problem(
                        &ProblemRecord {
                            image_id: image.id,
                            file_name: image.file_name.clone(),
                            full_path: image.source_path.clone(),
                            status: ImageStatus::Failed,
                            reason: reason.clone(),
                            timestamp: now_unix(),
                        },
                        job_id,
                    )?;
                    send_event(events, EngineEvent::ImageFailed {
                        image_id: image.id,
                        file_name: image.file_name.clone(),
                        reason,
                    });
                }
            }
        }

        database.update_job_counts(job_id, now_unix())?;
        if let Ok(stats) = database.get_processing_stats(job_id) {
            send_event(events, EngineEvent::StatsUpdated(stats));
        }
    }
}
