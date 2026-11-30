//! Cron scheduler: fire `scheduled_task` entries once per matching instant.
//!
//! `app.worker.cron` runs the registered handler in place instead of queueing
//! a task row, and holds `SELECT ... FOR UPDATE SKIP LOCKED` on the
//! `scheduled_task` row for the whole run so only one node executes an entry.
//! This module keeps that shape behind the [`CronLock`] boundary; the
//! PostgreSQL adapter lives in the `pg` crate.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::sync::watch;
use transit::Map;
use uuid::Uuid;

use crate::{
    CronEntry, HandlerFailure, Result, SubmitOptions, Task, TaskRegistry, DEFAULT_MAX_RETRIES,
    DEFAULT_PRIORITY, DEFAULT_QUEUE, TASK_AUDIT_LOG_ARCHIVE, TASK_AUDIT_LOG_GC,
    TASK_FILE_GC_SCHEDULER, TASK_OBJECTS_GC, TASK_SESSION_GC, TASK_STORAGE_GC_DELETED,
    TASK_STORAGE_GC_TOUCHED, TASK_STORAGE_PENDING_GC, TASK_TASKS_GC, TASK_TELEMETRY,
};

/// Durable cron rows used to serialise one entry across nodes.
#[async_trait]
pub trait CronLock: Send + Sync {
    /// Insert the row when missing, keeping an existing expression.
    async fn ensure(&self, id: &str, expression: &str) -> Result<()>;

    /// Lock the row for one run. `None` means another node holds it.
    async fn try_acquire(&self, id: &str, expression: &str) -> Result<Option<Box<dyn CronGuard>>>;
}

/// The open lock held while one cron entry runs.
#[async_trait]
pub trait CronGuard: Send {
    /// Commit the row update and release the lock.
    async fn release(self: Box<Self>) -> Result<()>;
}

/// Scheduler sizing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronScheduleConfig {
    /// Tenant stored on the synthetic task rows.
    pub tenant: String,
    /// Longest sleep between clock checks.
    pub max_wait: Duration,
}

impl Default for CronScheduleConfig {
    fn default() -> Self {
        Self {
            tenant: "default".into(),
            max_wait: Duration::from_secs(60),
        }
    }
}

/// Result of one due entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CronOutcome {
    /// The handler returned success.
    Completed,
    /// The handler returned a failure; the error is logged.
    Failed,
    /// Another node held the row lock.
    Skipped,
    /// No handler is registered for the task name.
    Unhandled,
}

/// One scheduler over a lock boundary and the task registry.
pub struct CronScheduler<L: CronLock> {
    lock: Arc<L>,
    registry: TaskRegistry,
    entries: Vec<CronEntry>,
    config: CronScheduleConfig,
}

impl<L: CronLock + 'static> CronScheduler<L> {
    /// Build a scheduler.
    #[must_use]
    pub fn new(
        lock: Arc<L>,
        registry: TaskRegistry,
        entries: Vec<CronEntry>,
        config: CronScheduleConfig,
    ) -> Self {
        Self {
            lock,
            registry,
            entries,
            config,
        }
    }

    /// Insert every `scheduled_task` row before the first tick.
    ///
    /// # Errors
    ///
    /// Returns the first lock adapter error.
    pub async fn ensure_entries(&self) -> Result<()> {
        for entry in &self.entries {
            self.lock.ensure(&entry.id, entry.cron.as_str()).await?;
        }
        Ok(())
    }

    /// Run one entry at an explicit instant.
    ///
    /// # Errors
    ///
    /// Returns a lock adapter error. Handler failures are logged and mapped
    /// to [`CronOutcome::Failed`].
    pub async fn run_entry(&self, entry: &CronEntry, now: DateTime<Utc>) -> Result<CronOutcome> {
        run_entry(self.lock.as_ref(), &self.registry, &self.config, entry, now).await
    }

    /// Fire matching entries until `shutdown` changes.
    ///
    /// # Errors
    ///
    /// Returns a lock adapter error raised while inserting the rows. Errors
    /// from individual entries are logged and do not stop the loop.
    pub async fn run_loop(&self, mut shutdown: watch::Receiver<bool>) -> Result<()> {
        self.ensure_entries().await?;
        let mut next: Vec<Option<DateTime<Utc>>> = self
            .entries
            .iter()
            .map(|entry| entry.cron.next_after_local(Utc::now()))
            .collect();
        tracing::info!(entries = self.entries.len(), "cron scheduler started");

        while !*shutdown.borrow() {
            let now = Utc::now();
            for (index, slot) in next.iter_mut().enumerate() {
                let Some(at) = *slot else { continue };
                if at > now {
                    continue;
                }
                let entry = self.entries[index].clone();
                *slot = entry.cron.next_after_local(now);
                let lock = Arc::clone(&self.lock);
                let registry = self.registry.clone();
                let config = self.config.clone();
                tokio::spawn(async move {
                    if let Err(error) =
                        run_entry(lock.as_ref(), &registry, &config, &entry, now).await
                    {
                        tracing::error!(entry = %entry.id, %error, "cron entry failed");
                    }
                });
            }

            let delay = self.sleep_for(&next);
            tokio::select! {
                () = tokio::time::sleep(delay) => {}
                result = shutdown.changed() => {
                    if result.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn sleep_for(&self, next: &[Option<DateTime<Utc>>]) -> Duration {
        let now = Utc::now();
        let Some(earliest) = next.iter().flatten().min().copied() else {
            return self.config.max_wait;
        };
        let millis = (earliest - now).num_milliseconds().max(0);
        Duration::from_millis(u64::try_from(millis).unwrap_or(0)).min(self.config.max_wait)
    }
}

async fn run_entry<L: CronLock>(
    lock: &L,
    registry: &TaskRegistry,
    config: &CronScheduleConfig,
    entry: &CronEntry,
    now: DateTime<Utc>,
) -> Result<CronOutcome> {
    let Some(handler) = registry.get(&entry.task) else {
        tracing::warn!(entry = %entry.id, task = %entry.task, "cron entry has no handler");
        return Ok(CronOutcome::Unhandled);
    };
    let Some(guard) = lock.try_acquire(&entry.id, entry.cron.as_str()).await? else {
        tracing::debug!(entry = %entry.id, "cron entry is running on another node");
        return Ok(CronOutcome::Skipped);
    };

    let task = Task::new(
        Uuid::new_v4(),
        &config.tenant,
        SubmitOptions {
            task: entry.task.clone(),
            params: entry.props.clone(),
            delay: Duration::ZERO,
            queue: DEFAULT_QUEUE.to_owned(),
            priority: DEFAULT_PRIORITY,
            max_retries: DEFAULT_MAX_RETRIES,
            label: String::new(),
            dedupe: false,
        },
        now,
    );
    let outcome = match handler.handle(&task).await {
        Ok(_) => CronOutcome::Completed,
        Err(failure) => {
            log_failure(&entry.id, &failure);
            CronOutcome::Failed
        }
    };
    guard.release().await?;
    Ok(outcome)
}

fn log_failure(entry: &str, failure: &HandlerFailure) {
    tracing::error!(entry, error = %failure.message(), "cron entry handler failed");
}

/// The Penpot cron entries whose handlers exist in this workspace.
///
/// The two audit entries run every five minutes, offset from each other, and
/// are opt-in because the Clojure system only registers them when `nexus` or
/// `admin-console` is active. `file-gc-scheduler` runs daily at 02:00.
///
/// # Errors
///
/// Returns [`crate::WorkerError::InvalidCron`] if a literal fails to parse.
pub fn penpot_cron_entries(include_audit: bool) -> Result<Vec<CronEntry>> {
    const DAILY: &str = "0 0 0 * * ?";
    let mut entries: Vec<CronEntry> = [
        TASK_SESSION_GC,
        TASK_OBJECTS_GC,
        TASK_STORAGE_GC_DELETED,
        TASK_STORAGE_GC_TOUCHED,
        TASK_STORAGE_PENDING_GC,
        TASK_TASKS_GC,
    ]
    .into_iter()
    .map(|task| CronEntry::new(task, DAILY, Map::new()))
    .collect::<Result<_>>()?;
    entries.push(CronEntry::new(
        TASK_TELEMETRY,
        "0 30 */3,23 * * ?",
        Map::new(),
    )?);
    entries.push(CronEntry::new(
        TASK_FILE_GC_SCHEDULER,
        "0 0 2 * * ?",
        Map::new(),
    )?);
    if include_audit {
        entries.push(CronEntry::new(
            TASK_AUDIT_LOG_ARCHIVE,
            "0 */5 * * * ?",
            Map::new(),
        )?);
        entries.push(CronEntry::new(
            TASK_AUDIT_LOG_GC,
            "30 */5 * * * ?",
            Map::new(),
        )?);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::{HandlerResult, TaskHandler};

    struct RecordingLock {
        ensured: Mutex<Vec<String>>,
        released: Arc<Mutex<Vec<String>>>,
        busy: bool,
    }

    impl RecordingLock {
        fn new(busy: bool) -> Arc<Self> {
            Arc::new(Self {
                ensured: Mutex::new(Vec::new()),
                released: Arc::new(Mutex::new(Vec::new())),
                busy,
            })
        }
    }

    struct RecordingGuard {
        released: Arc<Mutex<Vec<String>>>,
        id: String,
    }

    #[async_trait]
    impl CronGuard for RecordingGuard {
        async fn release(self: Box<Self>) -> Result<()> {
            self.released.lock().unwrap().push(self.id.clone());
            Ok(())
        }
    }

    #[async_trait]
    impl CronLock for RecordingLock {
        async fn ensure(&self, id: &str, _expression: &str) -> Result<()> {
            self.ensured.lock().unwrap().push(id.to_owned());
            Ok(())
        }

        async fn try_acquire(
            &self,
            id: &str,
            _expression: &str,
        ) -> Result<Option<Box<dyn CronGuard>>> {
            if self.busy {
                return Ok(None);
            }
            Ok(Some(Box::new(RecordingGuard {
                released: Arc::clone(&self.released),
                id: id.to_owned(),
            })))
        }
    }

    struct Counting {
        calls: Arc<Mutex<Vec<String>>>,
        fail: bool,
    }

    #[async_trait]
    impl TaskHandler for Counting {
        async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
            self.calls.lock().unwrap().push(task.name.clone());
            if self.fail {
                return Err(HandlerFailure::new("boom"));
            }
            Ok(HandlerResult::Completed)
        }
    }

    fn scheduler(
        lock: Arc<RecordingLock>,
        fail: bool,
    ) -> (CronScheduler<RecordingLock>, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut registry = TaskRegistry::new();
        registry.register(
            TASK_SESSION_GC,
            Counting {
                calls: Arc::clone(&calls),
                fail,
            },
        );
        let entries = vec![CronEntry::new(TASK_SESSION_GC, "0 0 0 * * ?", Map::new()).unwrap()];
        (
            CronScheduler::new(lock, registry, entries, CronScheduleConfig::default()),
            calls,
        )
    }

    fn midnight() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-30T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[tokio::test]
    async fn entry_runs_once_and_releases_the_lock() {
        let lock = RecordingLock::new(false);
        let (scheduler, calls) = scheduler(Arc::clone(&lock), false);
        let entry = scheduler.entries[0].clone();

        let outcome = scheduler.run_entry(&entry, midnight()).await.unwrap();

        assert_eq!(outcome, CronOutcome::Completed);
        assert_eq!(*calls.lock().unwrap(), vec![TASK_SESSION_GC.to_owned()]);
        assert_eq!(*lock.released.lock().unwrap(), vec![entry.id.clone()]);
    }

    #[tokio::test]
    async fn busy_row_is_skipped() {
        let lock = RecordingLock::new(true);
        let (scheduler, calls) = scheduler(Arc::clone(&lock), false);
        let entry = scheduler.entries[0].clone();

        let outcome = scheduler.run_entry(&entry, midnight()).await.unwrap();

        assert_eq!(outcome, CronOutcome::Skipped);
        assert!(calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn handler_failure_still_releases_the_lock() {
        let lock = RecordingLock::new(false);
        let (scheduler, calls) = scheduler(Arc::clone(&lock), true);
        let entry = scheduler.entries[0].clone();

        let outcome = scheduler.run_entry(&entry, midnight()).await.unwrap();

        assert_eq!(outcome, CronOutcome::Failed);
        assert_eq!(*calls.lock().unwrap(), vec![TASK_SESSION_GC.to_owned()]);
        assert_eq!(*lock.released.lock().unwrap(), vec![entry.id.clone()]);
    }

    #[tokio::test]
    async fn missing_handler_is_reported_without_locking() {
        let lock = RecordingLock::new(false);
        let entries = vec![CronEntry::new("telemetry", "0 0 0 * * ?", Map::new()).unwrap()];
        let scheduler = CronScheduler::new(
            Arc::clone(&lock),
            TaskRegistry::new(),
            entries,
            CronScheduleConfig::default(),
        );
        let entry = scheduler.entries[0].clone();

        let outcome = scheduler.run_entry(&entry, midnight()).await.unwrap();

        assert_eq!(outcome, CronOutcome::Unhandled);
        assert!(lock.released.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn ensure_entries_writes_every_id() {
        let lock = RecordingLock::new(false);
        let (scheduler, _) = scheduler(Arc::clone(&lock), false);

        scheduler.ensure_entries().await.unwrap();

        assert_eq!(
            *lock.ensured.lock().unwrap(),
            vec![TASK_SESSION_GC.to_owned()]
        );
    }

    #[test]
    fn penpot_entries_cover_the_daily_tasks_and_telemetry() {
        let entries = penpot_cron_entries(false).unwrap();
        let names: Vec<_> = entries.iter().map(|entry| entry.task.as_str()).collect();
        assert_eq!(
            names,
            vec![
                TASK_SESSION_GC,
                TASK_OBJECTS_GC,
                TASK_STORAGE_GC_DELETED,
                TASK_STORAGE_GC_TOUCHED,
                TASK_STORAGE_PENDING_GC,
                TASK_TASKS_GC,
                TASK_TELEMETRY,
                TASK_FILE_GC_SCHEDULER,
            ]
        );
        assert!(entries.iter().all(|entry| matches!(
            entry.task.as_str(),
            TASK_TELEMETRY | TASK_FILE_GC_SCHEDULER
        ) || entry.cron.as_str() == "0 0 0 * * ?"));
        assert_eq!(entries.last().unwrap().cron.as_str(), "0 0 2 * * ?");
    }

    #[test]
    fn audit_entries_are_opt_in_and_offset() {
        let entries = penpot_cron_entries(true).unwrap();
        let audit: Vec<_> = entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.task.as_str(),
                    TASK_AUDIT_LOG_ARCHIVE | TASK_AUDIT_LOG_GC
                )
            })
            .collect();
        assert_eq!(audit.len(), 2);
        assert_eq!(audit[0].cron.as_str(), "0 */5 * * * ?");
        assert_eq!(audit[1].cron.as_str(), "30 */5 * * * ?");
    }
}
