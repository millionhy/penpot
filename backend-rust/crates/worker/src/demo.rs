//! Delayed demo-profile deletion.
//!
//! The task marks the profile as deleted and enqueues `delete-object` in the
//! same transaction, matching `app.tasks.demo-purge`.

use std::sync::Arc;

use async_trait::async_trait;
use transit::Value;
use uuid::Uuid;

use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Database side of the demo purge.
#[async_trait]
pub trait DemoPurgeTasks: Send + Sync {
    /// Soft-delete the profile and enqueue its `delete-object` task.
    async fn purge(&self, profile_id: Uuid) -> Result<bool, ServiceError>;
}

pub(crate) struct DemoPurgeHandler {
    pub service: Arc<dyn DemoPurgeTasks>,
}

#[async_trait]
impl TaskHandler for DemoPurgeHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let profile_id = match task.props.get_kw("profile-id") {
            Some(Value::Uuid(profile_id)) => *profile_id,
            _ => return Err(HandlerFailure::new("demo-purge requires a UUID profile-id")),
        };
        self.service
            .purge(profile_id)
            .await
            .map_err(|error| HandlerFailure::new(error.message()))?;
        Ok(HandlerResult::Completed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::tasks::TASK_DEMO_PURGE;
    use crate::SubmitOptions;

    #[derive(Default)]
    struct FakeTasks {
        purged: Mutex<Vec<Uuid>>,
    }

    #[async_trait]
    impl DemoPurgeTasks for FakeTasks {
        async fn purge(&self, profile_id: Uuid) -> Result<bool, ServiceError> {
            self.purged.lock().expect("lock").push(profile_id);
            Ok(true)
        }
    }

    fn task(props: transit::Map) -> Task {
        Task::new(
            Uuid::from_u128(1),
            "acme",
            SubmitOptions::new(TASK_DEMO_PURGE).props(props),
            Utc.timestamp_opt(1_800_000_000, 0)
                .single()
                .expect("instant"),
        )
    }

    #[tokio::test]
    async fn the_profile_id_is_forwarded() {
        let service = Arc::new(FakeTasks::default());
        let profile_id = Uuid::from_u128(7);
        let props: transit::Map = [(Value::kw("profile-id"), Value::Uuid(profile_id))]
            .into_iter()
            .collect();

        DemoPurgeHandler {
            service: Arc::clone(&service) as Arc<dyn DemoPurgeTasks>,
        }
        .handle(&task(props))
        .await
        .expect("handler");

        assert_eq!(*service.purged.lock().expect("lock"), vec![profile_id]);
    }

    #[tokio::test]
    async fn a_missing_profile_id_is_rejected() {
        let service = Arc::new(FakeTasks::default());

        let error = DemoPurgeHandler {
            service: Arc::clone(&service) as Arc<dyn DemoPurgeTasks>,
        }
        .handle(&task(transit::Map::new()))
        .await
        .expect_err("missing profile id");

        assert!(error.message().contains("profile-id"));
        assert!(service.purged.lock().expect("lock").is_empty());
    }
}
