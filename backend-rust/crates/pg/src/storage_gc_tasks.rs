//! Worker task adapters over the storage GC executor.

use std::sync::Arc;

use async_trait::async_trait;
use storage::StorageGc;
use worker::{ServiceError, StorageGcTasks};

use crate::PgStorageGcRepository;

/// The three `storage-gc-*` tasks over one shared executor.
pub struct PgStorageGcTasks {
    runner: Arc<StorageGc<PgStorageGcRepository>>,
}

impl PgStorageGcTasks {
    /// Wrap an executor that already knows its object stores.
    #[must_use]
    pub fn new(runner: Arc<StorageGc<PgStorageGcRepository>>) -> Self {
        Self { runner }
    }
}

#[async_trait]
impl StorageGcTasks for PgStorageGcTasks {
    async fn pending(&self) -> std::result::Result<u64, ServiceError> {
        self.runner
            .run_pending()
            .await
            .map(|report| report.pending_removed)
            .map_err(failure)
    }

    async fn touched(&self, skip_delay: bool) -> std::result::Result<u64, ServiceError> {
        self.runner
            .run_touched(skip_delay)
            .await
            .map(|report| report.frozen + report.marked_deleted + report.poisoned)
            .map_err(failure)
    }

    async fn deleted(&self) -> std::result::Result<u64, ServiceError> {
        self.runner
            .run_deleted()
            .await
            .map(|report| report.deleted + report.abandoned)
            .map_err(failure)
    }
}

fn failure(error: storage::StorageError) -> ServiceError {
    ServiceError::new(error.to_string())
}
