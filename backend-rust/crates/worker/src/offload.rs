//! `offload-file-data`: move one file's encoded blobs out of the database.
//!
//! Mirrors `app.tasks.offload-file-data`. Rows still stored with
//! `backend = 'db'` are written to object storage and then marked
//! `storage` with a `storage-ref-id` in their metadata.

use std::sync::Arc;

use async_trait::async_trait;
use transit::Value;
use uuid::Uuid;

use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Writes encoded file-data blobs to object storage.
#[async_trait]
pub trait FileDataBlobStore: Send + Sync {
    /// Store one blob and return its storage object id.
    async fn put(&self, file_id: Uuid, id: Uuid, content: Vec<u8>) -> Result<Uuid, ServiceError>;
}

/// Database side of the task.
#[async_trait]
pub trait OffloadFileDataTasks: Send + Sync {
    /// Offload every inline `file_data` row of one file and return the count.
    async fn offload(&self, file_id: Uuid) -> Result<u64, ServiceError>;
}

pub(crate) struct OffloadFileDataHandler {
    pub service: Arc<dyn OffloadFileDataTasks>,
}

#[async_trait]
impl TaskHandler for OffloadFileDataHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let file_id = match task.props.get_kw("file-id") {
            Some(Value::Uuid(file_id)) => *file_id,
            _ => {
                return Err(HandlerFailure::new(
                    "offload-file-data requires a UUID file-id",
                ))
            }
        };
        self.service
            .offload(file_id)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(|error| HandlerFailure::new(error.message()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::tasks::TASK_OFFLOAD_FILE_DATA;
    use crate::SubmitOptions;

    #[derive(Default)]
    struct FakeTasks {
        files: Mutex<Vec<Uuid>>,
    }

    #[async_trait]
    impl OffloadFileDataTasks for FakeTasks {
        async fn offload(&self, file_id: Uuid) -> Result<u64, ServiceError> {
            self.files.lock().expect("lock").push(file_id);
            Ok(1)
        }
    }

    fn task(props: transit::Map) -> Task {
        Task::new(
            Uuid::from_u128(1),
            "acme",
            SubmitOptions::new(TASK_OFFLOAD_FILE_DATA).props(props),
            Utc.timestamp_opt(1_800_000_000, 0)
                .single()
                .expect("instant"),
        )
    }

    #[tokio::test]
    async fn the_file_id_is_forwarded() {
        let service = Arc::new(FakeTasks::default());
        let file_id = Uuid::from_u128(11);
        let props = [(Value::kw("file-id"), Value::Uuid(file_id))]
            .into_iter()
            .collect();
        OffloadFileDataHandler {
            service: Arc::clone(&service) as Arc<dyn OffloadFileDataTasks>,
        }
        .handle(&task(props))
        .await
        .expect("handler");
        assert_eq!(*service.files.lock().expect("lock"), vec![file_id]);
    }

    #[tokio::test]
    async fn a_missing_file_id_is_rejected() {
        let service = Arc::new(FakeTasks::default());
        let error = OffloadFileDataHandler {
            service: Arc::clone(&service) as Arc<dyn OffloadFileDataTasks>,
        }
        .handle(&task(transit::Map::new()))
        .await
        .expect_err("missing file id");
        assert!(error.message().contains("file-id"));
        assert!(service.files.lock().expect("lock").is_empty());
    }
}
