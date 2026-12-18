use std::path::PathBuf;

use crate::database::Database;
use crate::models::{ImageStatus, JobStatus, ProblemRecord};

fn make_database() -> Database {
    Database::open_in_memory().expect("in-memory database should initialize")
}

fn make_job(db: &Database, status: JobStatus) -> i64 {
    let job_id = db
        .create_job("C:/isolated-test-input", "{}", 100)
        .expect("job should be created");
    db.update_job_status(job_id, status, 101)
        .expect("job status should update");
    job_id
}

fn make_image(db: &Database, job_id: i64, name: &str) -> i64 {
    db.add_image(
        job_id,
        name,
        name,
        &format!("C:/isolated-test-input/{name}"),
        102,
    )
    .expect("image row should be inserted")
}

#[test]
fn queue_returns_pending_images_in_insertion_order() {
    let db = make_database();
    let job_id = make_job(&db, JobStatus::Ready);
    let first = make_image(&db, job_id, "first.jpg");
    let second = make_image(&db, job_id, "second.jpg");

    assert_eq!(db.next_pending_image(job_id).unwrap().unwrap().id, first);
    db.update_image_status(first, ImageStatus::Completed, None, 103)
        .unwrap();
    assert_eq!(db.next_pending_image(job_id).unwrap().unwrap().id, second);
}

#[test]
fn processing_statistics_are_consistent() {
    let db = make_database();
    let job_id = make_job(&db, JobStatus::Ready);
    let completed = make_image(&db, job_id, "completed.jpg");
    let skipped = make_image(&db, job_id, "skipped.jpg");
    let failed = make_image(&db, job_id, "failed.jpg");
    let _pending = make_image(&db, job_id, "pending.jpg");

    db.update_image_status(completed, ImageStatus::Completed, None, 110).unwrap();
    db.update_image_status(skipped, ImageStatus::Skipped, Some("duplicate"), 111).unwrap();
    db.update_image_status(failed, ImageStatus::Failed, Some("decode error"), 112).unwrap();
    db.update_job_counts(job_id, 113).unwrap();

    let stats = db.get_processing_stats(job_id).unwrap();
    assert_eq!(stats.total, 4);
    assert_eq!(stats.processed, 3);
    assert_eq!(stats.completed, 1);
    assert_eq!(stats.skipped, 1);
    assert_eq!(stats.failed, 1);
    assert_eq!(stats.remaining, 1);
}

#[test]
fn unfinished_operation_cannot_be_overwritten() {
    let db = make_database();
    let job_id = make_job(&db, JobStatus::Ready);
    let image_id = make_image(&db, job_id, "operation.jpg");

    db.begin_operation(
        image_id,
        "C:/isolated-test-input/operation.jpg",
        "C:/isolated-test-output/operation.jpg",
        "C:/isolated-test-output/operation.tmp.jpg",
        120,
    )
    .unwrap();

    assert!(db
        .begin_operation(
            image_id,
            "C:/different-source.jpg",
            "C:/different-output.jpg",
            "C:/different-temp.jpg",
            121,
        )
        .is_err());

    assert_eq!(db.pending_recovery_operations().unwrap().len(), 1);
}

#[test]
fn completed_operation_can_be_restarted_as_a_new_attempt() {
    let db = make_database();
    let job_id = make_job(&db, JobStatus::Ready);
    let image_id = make_image(&db, job_id, "retry.jpg");

    db.begin_operation(image_id, "source", "destination", "temporary", 130)
        .unwrap();
    db.finish_operation(image_id, 131).unwrap();
    db.begin_operation(image_id, "source", "destination-2", "temporary-2", 132)
        .unwrap();

    let operation = db.get_operation(image_id).unwrap().unwrap();
    assert_eq!(operation.destination_path, "destination-2");
    assert_eq!(operation.status, "planned");
}

#[test]
fn interrupted_processing_without_operation_returns_to_pending() {
    let db = make_database();
    let job_id = make_job(&db, JobStatus::Stopped);
    let image_id = make_image(&db, job_id, "interrupted.jpg");
    db.update_image_status(image_id, ImageStatus::Processing, None, 140)
        .unwrap();

    assert_eq!(db.recover_interrupted_images(141).unwrap(), 1);
    let image = db.next_pending_image(job_id).unwrap().unwrap();
    assert_eq!(image.id, image_id);
    assert_eq!(image.status, ImageStatus::Pending);
}

#[test]
fn reset_is_blocked_while_job_is_active() {
    let mut db = make_database();
    let _job_id = make_job(&db, JobStatus::Running);
    assert!(db.reset_database().is_err());
}

#[test]
fn reset_clears_database_records_after_job_is_stopped_and_operations_are_finished() {
    let mut db = make_database();
    let job_id = make_job(&db, JobStatus::Completed);
    let image_id = make_image(&db, job_id, "reported.jpg");
    db.update_image_status(image_id, ImageStatus::Failed, Some("test error"), 150)
        .unwrap();
    db.add_problem(
        &ProblemRecord {
            image_id,
            file_name: "reported.jpg".to_string(),
            full_path: PathBuf::from("C:/isolated-test-input/reported.jpg"),
            status: ImageStatus::Failed,
            reason: "test error".to_string(),
            timestamp: 151,
        },
        job_id,
    )
    .unwrap();
    db.begin_operation(image_id, "source", "destination", "temporary", 152)
        .unwrap();
    db.finish_operation(image_id, 153).unwrap();

    db.reset_database().unwrap();

    assert!(db.find_latest_job("C:/isolated-test-input").unwrap().is_none());
    assert_eq!(db.problem_count(job_id).unwrap(), 0);
    assert!(db.pending_recovery_operations().unwrap().is_empty());
}
