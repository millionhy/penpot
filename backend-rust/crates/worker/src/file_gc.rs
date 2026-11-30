//! `file-gc-scheduler` and `file-gc`.
//!
//! Mirrors `app.tasks.file-gc-scheduler`: pick files whose media has not
//! been trimmed and whose `modified_at` is older than the configured
//! delay, then enqueue `file-gc` with priority 10, a 10 second delay and
//! no retries. The `file-gc` side lives in the PostgreSQL adapter; the
//! handler only forwards `file-id` and `revn`.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use transit::Value;
use uuid::Uuid;

use crate::handler::duration_value;
use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Database side of the scheduler.
#[async_trait]
pub trait FileGcSchedulerTasks: Send + Sync {
    /// Enqueue `file-gc` for every eligible file and return the count.
    async fn schedule(&self, min_age: Duration) -> Result<u64, ServiceError>;
}

/// Task prop read/write delay between the scheduler and one `file-gc` run,
/// as `:wrk/delay 10000` in Clojure.
pub const FILE_GC_TASK_DELAY: Duration = Duration::from_secs(10);
/// Priority the scheduler stamps on every `file-gc` task.
pub const FILE_GC_TASK_PRIORITY: i16 = 10;

/// Database side of the `file-gc` task.
#[async_trait]
pub trait FileGcTasks: Send + Sync {
    /// Trim unused media and thumbnails for one file.
    ///
    /// Returns `false` when the file is gone, already deleted, or its `revn`
    /// no longer matches the scheduled value.
    async fn clean(&self, file_id: Uuid, revn: Option<i64>) -> Result<bool, ServiceError>;
}

/// Reads one encoded blob from object storage.
///
/// `file_data` rows with `backend = 'storage'` keep only a
/// `storage-ref-id` in their metadata, so the cleaner needs the blob
/// service to see what they reference.
#[async_trait]
pub trait FileDataBlobReader: Send + Sync {
    /// Return the encoded bytes of one storage object.
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, ServiceError>;
}

pub(crate) struct FileGcHandler {
    pub service: Arc<dyn FileGcTasks>,
}

#[async_trait]
impl TaskHandler for FileGcHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let file_id = match task.props.get_kw("file-id") {
            Some(Value::Uuid(file_id)) => *file_id,
            _ => return Err(HandlerFailure::new("file-gc requires a UUID file-id")),
        };
        let revn = match task.props.get_kw("revn") {
            Some(value) => Some(
                value
                    .as_i64()
                    .ok_or_else(|| HandlerFailure::new("property `revn` must be an integer"))?,
            ),
            None => None,
        };
        self.service
            .clean(file_id, revn)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(|error| HandlerFailure::new(error.message()))
    }
}

pub(crate) struct FileGcSchedulerHandler {
    pub service: Arc<dyn FileGcSchedulerTasks>,
    pub default_min_age: Duration,
}

#[async_trait]
impl TaskHandler for FileGcSchedulerHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let min_age = match task.props.get_kw("min-age") {
            Some(value) => duration_value(value).ok_or_else(|| {
                HandlerFailure::new("property `min-age` must be a non-negative duration")
            })?,
            None => self.default_min_age,
        };
        self.service
            .schedule(min_age)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(|error| HandlerFailure::new(error.message()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use transit::Value;
    use uuid::Uuid;

    use super::*;
    use crate::tasks::TASK_FILE_GC_SCHEDULER;
    use crate::SubmitOptions;

    #[derive(Default)]
    struct FakeTasks {
        min_ages: Mutex<Vec<Duration>>,
    }

    #[async_trait]
    impl FileGcSchedulerTasks for FakeTasks {
        async fn schedule(&self, min_age: Duration) -> Result<u64, ServiceError> {
            self.min_ages.lock().expect("lock").push(min_age);
            Ok(2)
        }
    }

    fn task(props: transit::Map) -> Task {
        Task::new(
            Uuid::from_u128(1),
            "acme",
            SubmitOptions::new(TASK_FILE_GC_SCHEDULER).props(props),
            Utc.timestamp_opt(1_800_000_000, 0)
                .single()
                .expect("instant"),
        )
    }

    fn handler(service: Arc<FakeTasks>) -> FileGcSchedulerHandler {
        FileGcSchedulerHandler {
            service: service as Arc<dyn FileGcSchedulerTasks>,
            default_min_age: Duration::from_hours(48),
        }
    }

    #[tokio::test]
    async fn the_default_age_is_used_without_a_prop() {
        let service = Arc::new(FakeTasks::default());
        handler(Arc::clone(&service))
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");
        assert_eq!(
            *service.min_ages.lock().expect("lock"),
            vec![Duration::from_hours(48)]
        );
    }

    #[tokio::test]
    async fn the_min_age_prop_overrides_the_default() {
        let service = Arc::new(FakeTasks::default());
        let props = [(Value::kw("min-age"), Value::Duration(3_600_000))]
            .into_iter()
            .collect();
        handler(Arc::clone(&service))
            .handle(&task(props))
            .await
            .expect("handler");
        assert_eq!(
            *service.min_ages.lock().expect("lock"),
            vec![Duration::from_hours(1)]
        );
    }

    #[tokio::test]
    async fn a_negative_prop_is_rejected() {
        let service = Arc::new(FakeTasks::default());
        let props = [(Value::kw("min-age"), Value::Integer(-1))]
            .into_iter()
            .collect();
        let error = handler(Arc::clone(&service))
            .handle(&task(props))
            .await
            .expect_err("negative age");
        assert!(error.message().contains("min-age"));
        assert!(service.min_ages.lock().expect("lock").is_empty());
    }

    #[derive(Default)]
    struct FakeFileGc {
        calls: Mutex<Vec<(Uuid, Option<i64>)>>,
    }

    #[async_trait]
    impl FileGcTasks for FakeFileGc {
        async fn clean(&self, file_id: Uuid, revn: Option<i64>) -> Result<bool, ServiceError> {
            self.calls.lock().expect("lock").push((file_id, revn));
            Ok(true)
        }
    }

    #[tokio::test]
    async fn the_file_gc_handler_forwards_the_revision() {
        let service = Arc::new(FakeFileGc::default());
        let file_id = Uuid::from_u128(9);
        let props = [
            (Value::kw("file-id"), Value::Uuid(file_id)),
            (Value::kw("revn"), Value::Integer(7)),
        ]
        .into_iter()
        .collect();
        FileGcHandler {
            service: Arc::clone(&service) as Arc<dyn FileGcTasks>,
        }
        .handle(&task(props))
        .await
        .expect("handler");
        assert_eq!(
            *service.calls.lock().expect("lock"),
            vec![(file_id, Some(7))]
        );
    }

    #[tokio::test]
    async fn a_missing_file_id_is_rejected() {
        let service = Arc::new(FakeFileGc::default());
        let error = FileGcHandler {
            service: Arc::clone(&service) as Arc<dyn FileGcTasks>,
        }
        .handle(&task(transit::Map::new()))
        .await
        .expect_err("missing file id");
        assert!(error.message().contains("file-id"));
        assert!(service.calls.lock().expect("lock").is_empty());
    }
}
