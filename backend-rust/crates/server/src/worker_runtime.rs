//! `backend-worker` runtime: dispatcher plus the `default` and `webhooks`
//! runner pools.
//!
//! The Clojure backend merges `worker-config` into the system map only when
//! `backend-worker` is on. That adds a dispatcher, two runner pools and the
//! six Penpot task handlers. This module does the same for the Rust server and
//! takes the shutdown receiver used by the HTTP listener, so Ctrl-C stops both
//! halves together.

use std::{sync::Arc, time::Duration};

use config::Config;
use db::Database;
use httpclient::{ReqwestTransport, SsrfPolicy};
use mailer::SmtpMailer;
use pg::{
    PgAuditStore, PgAuditTasks, PgCronLock, PgDeleteObject, PgDemoPurge, PgFileDataOffload,
    PgFileGc, PgFileGcScheduler, PgObjectsGc, PgSessionGc, PgStorageGcRepository, PgStorageGcTasks,
    PgStorageRepository, PgTaskRepository, PgTasksGc, PgTelemetryTasks, PgWebhookFanout,
    PgWebhookRunner,
};
use rpc::commands::files::FileBlobStore;
use rpc::file_update::FileDataWriter;
use session::CookiePolicy;
use storage::{
    Bucket, Content, FsStore, PutParams, S3Config, S3Store, Storage, StorageBackend, StorageGc,
    StorageMetadata,
};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;
use worker::{
    penpot_cron_entries, penpot_registry, task_queue, AuditArchiveSink, CronScheduleConfig,
    CronScheduler, Dispatcher, DispatcherConfig, FileDataBlobReader, FileDataBlobStore,
    PenpotTaskServices, RedisTaskQueue, Runner, RunnerConfig, ServiceError, TelemetryEventSink,
    TelemetryLegacySink,
};

use crate::audit_archive::{
    CompositeAuditArchiveSink, DisabledAuditArchiveSink, NexusAuditArchiveSink,
    NitrateAuditArchiveSink,
};
use crate::telemetry::{TelemetryHttpSink, TelemetryLegacyHttpSink};

/// Queue name used by the general runner pool.
const DEFAULT_QUEUE: &str = "default";
/// Queue name used by the outbound webhook runner pool.
const WEBHOOK_QUEUE: &str = "webhooks";

/// Tenant-prefixed queue names and runner pool sizes read from the
/// environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSettings {
    tenant: String,
    default_parallelism: usize,
    webhook_parallelism: usize,
}

impl RuntimeSettings {
    /// Read `tenant`, `worker-default-parallelism` and
    /// `worker-webhook-parallelism`.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            tenant: config.tenant().to_owned(),
            default_parallelism: parallelism(config.worker_default_parallelism()),
            webhook_parallelism: parallelism(config.worker_webhook_parallelism()),
        }
    }

    /// `<tenant>:<queue>`, the same shape `task.queue` stores.
    #[must_use]
    pub fn queue(&self, queue: &str) -> String {
        task_queue(&self.tenant, queue)
    }
}

/// A worker pool size. Clojure falls back to one when the key is missing; a
/// non-positive value would strand the queue, so it maps to one as well.
fn parallelism(value: i64) -> usize {
    usize::try_from(value).map_or(1, |value| value.max(1))
}

/// Build the task adapters handed to [`penpot_registry`].
///
/// Kept apart from [`WorkerRuntime::spawn`] so the spawn path stays short.
async fn task_services(
    config: &Config,
    database: &Database,
    cookie: &CookiePolicy,
    deletion_delay: Duration,
    tenant: &str,
) -> Result<PenpotTaskServices, Box<dyn std::error::Error>> {
    let storage_gc = storage_gc_runner(config, database).await?;
    let (telemetry_tasks, telemetry_sink, telemetry_legacy_sink) =
        telemetry_services(config, database).await;
    let blobs = file_data_blobs(config, database).await?;
    let file_data_backend = crate::file_data_backend(config);
    let blob_reader: Arc<dyn FileBlobStore> = blobs.clone();
    let blob_writer: Arc<dyn FileDataWriter> = blobs.clone();
    Ok(PenpotTaskServices {
        sendmail: Arc::new(SmtpMailer::from_config(config)),
        delete_object: Arc::new(PgDeleteObject::new(database.clone()).with_file_data(
            blob_reader,
            blob_writer,
            file_data_backend,
        )),
        objects_gc: Arc::new(PgObjectsGc::new(database.clone())),
        tasks_gc: Arc::new(PgTasksGc::new(database.clone(), deletion_delay)),
        session_gc: Arc::new(PgSessionGc::new(
            database.clone(),
            cookie.max_age,
            cookie.absolute_max_age,
        )),
        webhook: Arc::new(PgWebhookRunner::new(
            database.clone(),
            Arc::new(ReqwestTransport::new(SsrfPolicy::from_config(config))),
        )),
        webhook_fanout: Arc::new(PgWebhookFanout::new(
            database.clone(),
            format!("{tenant}:webhooks"),
            Arc::new(PgAuditStore::new(database.clone())),
        )),
        storage_gc: Arc::new(PgStorageGcTasks::new(storage_gc)),
        audit_log: Arc::new(PgAuditTasks::new(database.clone())),
        audit_archive: audit_archive_sink(config),
        telemetry: telemetry_tasks,
        telemetry_sink,
        telemetry_legacy: Arc::new(PgTelemetryTasks::new(database.clone())),
        telemetry_legacy_sink,
        telemetry_enabled: config.flags().contains("telemetry"),
        audit_log_enabled: config.flags().contains("audit-log"),
        telemetry_excluded: config.telemetry_excluded(),
        demo_purge: Arc::new(PgDemoPurge::new(database.clone(), tenant.to_owned())),
        file_gc_scheduler: Arc::new(PgFileGcScheduler::new(database.clone(), tenant.to_owned())),
        file_gc: Arc::new(
            PgFileGc::new(database.clone(), tenant.to_owned())
                .with_offload(config.flags().contains("tiered-file-data-storage"))
                .with_blob_reader(Arc::clone(&blobs) as Arc<dyn FileDataBlobReader>)
                .with_blob_store(Arc::clone(&blobs) as Arc<dyn FileDataBlobStore>),
        ),
        offload_file_data: Arc::new(PgFileDataOffload::new(
            database.clone(),
            blobs as Arc<dyn FileDataBlobStore>,
        )),
        file_clean_delay: config
            .duration("file-clean-delay")
            .unwrap_or_else(|| Duration::from_hours(48)),
    })
}

/// Reads and writes encoded file-data blobs in the `file-data` bucket.
struct StorageFileDataBlobs {
    storage: Arc<Storage<PgStorageRepository>>,
}

#[async_trait::async_trait]
impl FileDataBlobStore for StorageFileDataBlobs {
    async fn put(&self, file_id: Uuid, id: Uuid, content: Vec<u8>) -> Result<Uuid, ServiceError> {
        let content = Content::bytes(content);
        let hash = content
            .hash()
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let metadata = StorageMetadata::new(Bucket::FileData, "application/octet-stream")
            .with_file_id(file_id)
            .with_id(id)
            .with_hash(hash.clone());
        let params = PutParams::new(content.with_hash(hash), metadata)
            .touch(true)
            .deduplicate(false);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl FileDataBlobReader for StorageFileDataBlobs {
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, ServiceError> {
        let object = self
            .storage
            .get_object(id)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?
            .ok_or_else(|| ServiceError::new(format!("storage object {id} was not found")))?;
        self.storage
            .get_data(&object)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?
            .ok_or_else(|| ServiceError::new(format!("storage object {id} is not readable")))
    }
}

#[async_trait::async_trait]
impl FileBlobStore for StorageFileDataBlobs {
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, String> {
        FileDataBlobReader::read(self, id)
            .await
            .map_err(|error| error.to_string())
    }
}

#[async_trait::async_trait]
impl FileDataWriter for StorageFileDataBlobs {
    async fn put_file_data(&self, file_id: Uuid, data: Vec<u8>) -> Result<Uuid, String> {
        FileDataBlobStore::put(self, file_id, file_id, data)
            .await
            .map_err(|error| error.to_string())
    }
}

async fn file_data_blobs(
    config: &Config,
    database: &Database,
) -> Result<Arc<StorageFileDataBlobs>, Box<dyn std::error::Error>> {
    let backend = StorageBackend::from_name(config.objects_storage_backend()).ok_or_else(|| {
        format!(
            "unknown objects storage backend: {}",
            config.objects_storage_backend()
        )
    })?;
    let mut storage = Storage::new(
        PgStorageRepository::new(database.clone()),
        backend,
        Arc::new(FsStore::new(config.objects_storage_fs_directory())),
    );
    if let Some(s3) = S3Config::from_environment()? {
        storage = storage.with_store(Arc::new(S3Store::new(s3).await?));
    }
    Ok(Arc::new(StorageFileDataBlobs {
        storage: Arc::new(storage),
    }))
}

/// Handles owned by the running worker.
pub struct WorkerRuntime {
    handles: Vec<JoinHandle<()>>,
}

impl WorkerRuntime {
    /// Connect Redis, build the six handlers and spawn the dispatcher plus both
    /// runner pools.
    ///
    /// # Errors
    ///
    /// Returns a Redis connection error when the configured `redis-uri` cannot
    /// be reached. Handler construction does not touch the database yet.
    pub async fn spawn(
        config: &Config,
        database: &Database,
        cookie: &CookiePolicy,
        deletion_delay: Duration,
        shutdown: watch::Receiver<bool>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let settings = RuntimeSettings::from_config(config);
        let repository = Arc::new(PgTaskRepository::new(database.clone()));
        let queue = Arc::new(RedisTaskQueue::connect(config.redis_uri()).await?);
        let audit_enabled = audit_archive_enabled(config);
        let registry = penpot_registry(
            task_services(config, database, cookie, deletion_delay, &settings.tenant).await?,
        );

        let cron = CronScheduler::new(
            Arc::new(PgCronLock::new(database.clone())),
            registry.clone(),
            penpot_cron_entries(audit_enabled)?,
            CronScheduleConfig {
                tenant: settings.tenant.clone(),
                ..CronScheduleConfig::default()
            },
        );

        let dispatcher = Dispatcher::new(
            Arc::clone(&repository),
            Arc::clone(&queue),
            DispatcherConfig {
                tenant: settings.tenant.clone(),
                ..DispatcherConfig::default()
            },
        );

        let mut handles =
            Vec::with_capacity(3 + settings.default_parallelism + settings.webhook_parallelism);
        let cron_shutdown = shutdown.clone();
        handles.push(tokio::spawn(async move {
            if let Err(error) = cron.run_loop(cron_shutdown).await {
                tracing::error!(%error, "cron scheduler stopped");
            }
        }));
        let dispatcher_shutdown = shutdown.clone();
        handles.push(tokio::spawn(async move {
            if let Err(error) = dispatcher.run_loop(dispatcher_shutdown).await {
                tracing::error!(%error, "worker dispatcher stopped");
            }
        }));

        let default_runner = Runner::new(
            Arc::clone(&repository),
            Arc::clone(&queue),
            registry.clone(),
            RunnerConfig {
                queue: settings.queue(DEFAULT_QUEUE),
                id: DEFAULT_QUEUE.to_owned(),
                ..RunnerConfig::default()
            },
        );
        handles.extend(default_runner.spawn_pool(settings.default_parallelism, shutdown.clone()));

        let webhook_runner = Runner::new(
            repository,
            queue,
            registry,
            RunnerConfig {
                queue: settings.queue(WEBHOOK_QUEUE),
                id: WEBHOOK_QUEUE.to_owned(),
                ..RunnerConfig::default()
            },
        );
        handles.extend(webhook_runner.spawn_pool(settings.webhook_parallelism, shutdown));

        println!(
            "backend-rust worker running: {}x {}, {}x {}",
            settings.default_parallelism,
            settings.queue(DEFAULT_QUEUE),
            settings.webhook_parallelism,
            settings.queue(WEBHOOK_QUEUE)
        );
        Ok(Self { handles })
    }

    /// Wait for every dispatcher and runner loop to finish.
    pub async fn join(self) {
        for handle in self.handles {
            if let Err(error) = handle.await {
                tracing::error!(%error, "worker task did not finish cleanly");
            }
        }
    }
}

fn audit_archive_sink(config: &Config) -> Arc<dyn AuditArchiveSink> {
    let nitrate = admin_console_ready(config).then(|| {
        Arc::new(NitrateAuditArchiveSink::new(
            Arc::new(NexusAuditArchiveSink::transport()),
            join_uri(
                config.admin_console_uri().unwrap_or_default(),
                "api/audit-log",
            ),
            config.admin_console_shared_key().unwrap_or_default(),
        )) as Arc<dyn AuditArchiveSink>
    });
    let nexus = nexus_ready(config).then(|| {
        Arc::new(NexusAuditArchiveSink::new(
            Arc::new(NexusAuditArchiveSink::transport()),
            config.audit_log_archive_uri().unwrap_or_default(),
            config.nexus_shared_key().unwrap_or_default(),
            config.public_uri(),
        )) as Arc<dyn AuditArchiveSink>
    });
    if nitrate.is_none() && nexus.is_none() {
        Arc::new(DisabledAuditArchiveSink)
    } else {
        Arc::new(CompositeAuditArchiveSink { nitrate, nexus })
    }
}

fn join_uri(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path)
}

fn nexus_ready(config: &Config) -> bool {
    config.flags().contains("nexus")
        && config.audit_log_archive_uri().is_some()
        && config.nexus_shared_key().is_some()
}

fn admin_console_ready(config: &Config) -> bool {
    config.flags().contains("admin-console")
        && config.admin_console_uri().is_some()
        && config.admin_console_shared_key().is_some()
}

/// Telemetry buffer plus the HTTP sink that carries the persisted instance id.
async fn telemetry_services(
    config: &Config,
    database: &Database,
) -> (
    Arc<PgTelemetryTasks>,
    Arc<dyn TelemetryEventSink>,
    Arc<dyn TelemetryLegacySink>,
) {
    let tasks = Arc::new(PgTelemetryTasks::new(database.clone()));
    let instance_id = match tasks.instance_id().await {
        Ok(instance_id) => instance_id,
        Err(error) => {
            tracing::warn!(%error, "telemetry instance id is unavailable");
            None
        }
    };
    let sink: Arc<dyn TelemetryEventSink> = Arc::new(TelemetryHttpSink::new(
        Arc::new(TelemetryHttpSink::transport()),
        config.telemetry_uri(),
        env!("CARGO_PKG_VERSION"),
        instance_id,
    ));
    let legacy_sink: Arc<dyn TelemetryLegacySink> = Arc::new(TelemetryLegacyHttpSink::new(
        Arc::new(TelemetryHttpSink::transport()),
        config.telemetry_uri(),
        env!("CARGO_PKG_VERSION"),
        instance_id,
        config.public_uri(),
        config.telemetry_with_taiga().then(|| "taiga".to_owned()),
    ));
    (tasks, sink, legacy_sink)
}

fn audit_archive_enabled(config: &Config) -> bool {
    if config.flags().contains("nexus") && !nexus_ready(config) {
        tracing::error!(
            "audit archive is disabled: `nexus` needs both `audit-log-archive-uri` and \
             `nexus-shared-key`"
        );
    }
    if config.flags().contains("admin-console") && !admin_console_ready(config) {
        tracing::error!(
            "audit archive is disabled: `admin-console` needs both `admin-console-uri` and \
             `admin-console-shared-key`"
        );
    }
    nexus_ready(config) || admin_console_ready(config)
}

/// Storage GC executor with the same file and S3 stores the HTTP side uses.
async fn storage_gc_runner(
    config: &Config,
    database: &Database,
) -> Result<Arc<StorageGc<PgStorageGcRepository>>, Box<dyn std::error::Error>> {
    let mut gc = StorageGc::new(
        PgStorageGcRepository::new(database.clone()),
        Arc::new(FsStore::new(config.objects_storage_fs_directory())),
    );
    if let Some(s3) = S3Config::from_environment()? {
        gc = gc.with_store(Arc::new(S3Store::new(s3).await?));
    }
    Ok(Arc::new(gc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(env: &[(&str, &str)]) -> Config {
        Config::from_env(env.iter().copied()).expect("config")
    }

    #[test]
    fn defaults_match_the_clj_worker_config() {
        let settings = RuntimeSettings::from_config(&config(&[]));
        assert_eq!(settings.queue(DEFAULT_QUEUE), "default:default");
        assert_eq!(settings.queue(WEBHOOK_QUEUE), "default:webhooks");
        assert_eq!(settings.default_parallelism, 1);
        assert_eq!(settings.webhook_parallelism, 1);
    }

    #[test]
    fn tenant_and_parallelism_follow_the_environment() {
        let settings = RuntimeSettings::from_config(&config(&[
            ("PENPOT_TENANT", "acme"),
            ("PENPOT_WORKER_DEFAULT_PARALLELISM", "4"),
            ("PENPOT_WORKER_WEBHOOK_PARALLELISM", "0"),
        ]));
        assert_eq!(settings.queue(DEFAULT_QUEUE), "acme:default");
        assert_eq!(settings.queue(WEBHOOK_QUEUE), "acme:webhooks");
        assert_eq!(settings.default_parallelism, 4);
        assert_eq!(settings.webhook_parallelism, 1);
    }

    #[test]
    fn audit_archive_accepts_either_nexus_or_admin_console() {
        let complete = config(&[
            ("PENPOT_FLAGS", "enable-nexus"),
            ("PENPOT_AUDIT_LOG_ARCHIVE_URI", "https://nexus.test/audit"),
            ("PENPOT_NEXUS_SHARED_KEY", "secret"),
        ]);
        assert!(audit_archive_enabled(&complete));

        let missing_key = config(&[
            ("PENPOT_FLAGS", "enable-nexus"),
            ("PENPOT_AUDIT_LOG_ARCHIVE_URI", "https://nexus.test/audit"),
        ]);
        assert!(!audit_archive_enabled(&missing_key));

        let admin_complete = config(&[
            ("PENPOT_FLAGS", "enable-admin-console"),
            ("PENPOT_ADMIN_CONSOLE_URI", "https://admin.test"),
            ("PENPOT_ADMIN_CONSOLE_SHARED_KEY", "secret"),
        ]);
        assert!(audit_archive_enabled(&admin_complete));

        let admin_only = config(&[("PENPOT_FLAGS", "enable-admin-console")]);
        assert!(!audit_archive_enabled(&admin_only));
    }
}
