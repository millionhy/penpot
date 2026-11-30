//! `file-gc-scheduler`: queue one `file-gc` task per idle file.
//!
//! Mirrors `app.tasks.file-gc-scheduler`: pick files whose media has not
//! been trimmed and whose `modified_at` is older than the configured
//! delay, then enqueue `file-gc` with priority 10, a 10 second delay and
//! no retries.

use std::{sync::Arc, time::Duration};

use crate::handler::duration_value;
use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};
use async_trait::async_trait;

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
}
