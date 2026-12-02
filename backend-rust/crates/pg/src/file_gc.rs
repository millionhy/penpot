//! PostgreSQL adapters for `file-gc-scheduler` and `file-gc`.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use chrono::Utc;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;
use worker::{
    task_queue, FileDataBlobReader, FileDataBlobStore, FileGcSchedulerTasks, FileGcTasks,
    ServiceError,
};

use rpc::commands::media_refs::collect_used_media;

use crate::task;

/// `sql:get-candidates` of `app.tasks.file-gc-scheduler`.
const SQL_GET_CANDIDATES: &str = "SELECT f.id, COALESCE(f.revn, 0)::bigint AS revn \
     FROM file AS f \
    WHERE f.has_media_trimmed IS false \
      AND f.modified_at < to_timestamp($1::bigint::double precision / 1000.0) \
      AND f.deleted_at IS NULL \
    ORDER BY f.modified_at DESC \
      FOR UPDATE OF f \
     SKIP LOCKED";

/// Queues `file-gc` for idle files of one tenant.
#[derive(Debug, Clone)]
pub struct PgFileGcScheduler {
    database: db::Database,
    tenant: String,
}

impl PgFileGcScheduler {
    /// Build the adapter for one tenant.
    #[must_use]
    pub fn new(database: db::Database, tenant: impl Into<String>) -> Self {
        Self {
            database,
            tenant: tenant.into(),
        }
    }
}

#[async_trait]
impl FileGcSchedulerTasks for PgFileGcScheduler {
    async fn schedule(&self, min_age: Duration) -> Result<u64, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let threshold =
            now_ms.saturating_sub(i64::try_from(min_age.as_millis()).unwrap_or(i64::MAX));
        let rows = sqlx::query(SQL_GET_CANDIDATES)
            .bind(threshold)
            .fetch_all(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let queue = task_queue(&self.tenant, "default");
        for row in &rows {
            let file_id: Uuid = row
                .try_get("id")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            let revn: i64 = row
                .try_get("revn")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            task::enqueue_file_gc(&mut tx, file_id, revn, now_ms, &queue)
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
        }
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(rows.len() as u64)
    }
}

/// `sql:mark-file-media-object-deleted`.
const SQL_MARK_FILE_MEDIA_OBJECTS_DELETED: &str = "UPDATE file_media_object \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1 \
        AND id != ALL($3::uuid[]) \
        AND deleted_at IS NULL \
   RETURNING id";

/// `sql:mark-file-thumbnails-deleted`.
const SQL_MARK_FILE_THUMBNAILS_DELETED: &str = "UPDATE file_thumbnail \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1 \
        AND revn < $3 \
        AND deleted_at IS NULL \
   RETURNING revn";

/// `sql:mark-file-object-thumbnails-deleted`.
const SQL_MARK_OBJECT_THUMBNAILS_DELETED: &str = "UPDATE file_tagged_object_thumbnail \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1 \
        AND object_id != ALL($3::text[]) \
   RETURNING object_id";

/// `sql:mark-deleted-data-fragments`.
const SQL_MARK_FRAGMENTS_DELETED: &str = "UPDATE file_data \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1 \
        AND id != ALL($3::uuid[]) \
        AND type = 'fragment' \
        AND deleted_at IS NULL \
   RETURNING id";

/// `bfc/update-file!` only toggles the trimmed flag in this slice.
const SQL_MARK_FILE_TRIMMED: &str = "UPDATE file \
        SET has_media_trimmed = true, \
            modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE id = $1";

/// `sql:get-files-for-library`: files that link this file as a library.
const SQL_LIBRARY_CONSUMERS: &str = "SELECT f.id, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data, \
        fd.metadata->>'storage-ref-id' AS storage_ref_id \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
   JOIN file_library_rel AS fl ON (fl.file_id = f.id) \
  WHERE fl.library_file_id = $1 \
    AND f.deleted_at IS NULL \
  ORDER BY f.modified_at ASC";

/// Write the pruned data back to the legacy `file.data` column.
const SQL_WRITE_LEGACY_DATA: &str = "UPDATE file SET data = $2 WHERE id = $1";

/// Write the pruned data back to the `db`-backed `file_data` row.
const SQL_WRITE_FILE_DATA: &str = "UPDATE file_data \
        SET data = $2, modified_at = now() \
      WHERE file_id = $1 AND id = $1";

/// Point the `storage`-backed `file_data` row at a freshly written object,
/// keeping the other metadata keys.
const SQL_WRITE_STORAGE_FILE_DATA: &str = "UPDATE file_data \
        SET backend = 'storage', \
            data = NULL, \
            metadata = jsonb_set(COALESCE(metadata, '{}'::jsonb), \
                                 '{storage-ref-id}', to_jsonb($2::text), true), \
            modified_at = now() \
      WHERE file_id = $1 AND id = $1";

/// One live pointer fragment of the file being cleaned.
const SQL_FILE_FRAGMENT: &str = "SELECT COALESCE(backend, 'db') AS backend, \
        metadata->>'storage-ref-id' AS storage_ref_id, \
        data \
   FROM file_data \
  WHERE file_id = $1 \
    AND id = $2 \
    AND type = 'fragment' \
    AND deleted_at IS NULL";

/// Locks one live file and returns its revision and stored data.
const SQL_LOCK_FILE: &str = "SELECT f.id, \
        COALESCE(f.revn, 0)::bigint AS revn, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data \
        , fd.metadata->>'storage-ref-id' AS storage_ref_id \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL \
    FOR UPDATE OF f";

/// File-data blobs of every snapshot, deleted ones included, like
/// `fsnap/reduce-snapshots`.
const SQL_SNAPSHOT_DATA: &str = "SELECT COALESCE(fd.backend, 'legacy-db') AS backend, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN c.data ELSE fd.data END AS data \
        , fd.metadata->>'storage-ref-id' AS storage_ref_id \
   FROM file_change AS c \
   LEFT JOIN file_data AS fd ON (fd.file_id = c.file_id AND fd.id = c.id) \
  WHERE c.file_id = $1";

/// Trims unused media and thumbnails of one file.
#[derive(Clone)]
pub struct PgFileGc {
    database: db::Database,
    tenant: String,
    offload: bool,
    blobs: Option<Arc<dyn FileDataBlobReader>>,
    blob_store: Option<Arc<dyn FileDataBlobStore>>,
}

impl PgFileGc {
    /// Build the adapter for one tenant.
    #[must_use]
    pub fn new(database: db::Database, tenant: impl Into<String>) -> Self {
        Self {
            database,
            tenant: tenant.into(),
            offload: false,
            blobs: None,
            blob_store: None,
        }
    }

    /// Enqueue `offload-file-data` after a successful trim, like the
    /// `tiered-file-data-storage` branch of the Clojure handler.
    #[must_use]
    pub fn with_offload(mut self, enabled: bool) -> Self {
        self.offload = enabled;
        self
    }

    /// Read `storage`-backed file data through this blob reader. Without it
    /// those files are skipped, as they were before M87.
    #[must_use]
    pub fn with_blob_reader(mut self, blobs: Arc<dyn FileDataBlobReader>) -> Self {
        self.blobs = Some(blobs);
        self
    }

    /// Write cleaned `storage`-backed data through this blob store. Without
    /// it those files are pruned in memory only, as they were before M224.
    #[must_use]
    pub fn with_blob_store(mut self, store: Arc<dyn FileDataBlobStore>) -> Self {
        self.blob_store = Some(store);
        self
    }
}

#[async_trait]
impl FileGcTasks for PgFileGc {
    async fn clean(&self, file_id: Uuid, revn: Option<i64>) -> Result<bool, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let row = sqlx::query(SQL_LOCK_FILE)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(row) = row else {
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        };
        let current: i64 = row
            .try_get("revn")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        if revn.is_some_and(|revn| revn != current) {
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        }
        let backend: String = row
            .try_get("backend")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let data: Option<Vec<u8>> = row
            .try_get("data")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let storage_ref: Option<String> = row
            .try_get("storage_ref_id")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(data) =
            load_file_data(self.blobs.as_ref(), file_id, &backend, data, storage_ref).await?
        else {
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        };
        let data = fdata::decode(&data, &fdata::Limits::default()).map_err(|error| {
            ServiceError::new(format!("file data could not be decoded: {error}"))
        })?;
        let (mut data, realized) =
            realize_file_pointers(&mut tx, self.blobs.as_ref(), file_id, data).await?;
        let cleaned = rpc::file_migrations::clean_file_data(&mut data);
        ensure_schema(&data)?;

        let writable = backend != "storage" || self.blob_store.is_some();
        let pruned = writable
            && prune_deleted_components(&mut tx, self.blobs.as_ref(), file_id, &mut data).await?;
        if realized || cleaned || pruned {
            let store = self.blob_store.as_deref();
            persist_cleaned_data(&mut tx, file_id, &backend, store, &data).await?;
        }

        let mut used_media = collect_used_media(&data);
        if !collect_snapshot_media(self.blobs.as_ref(), &mut tx, file_id, &mut used_media).await? {
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        }
        let used_objects = collect_frame_object_ids(&data, file_id);
        let now_ms = Utc::now().timestamp_millis();
        mark_unused_rows(
            &mut tx,
            file_id,
            current,
            now_ms,
            &data,
            &used_media,
            used_objects,
        )
        .await?;
        sqlx::query(SQL_MARK_FILE_TRIMMED)
            .bind(file_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        if self.offload {
            task::enqueue_offload_file_data(
                &mut tx,
                file_id,
                current,
                now_ms,
                &task_queue(&self.tenant, "default"),
            )
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        }
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(true)
    }
}

/// Mark every row of the file that the decoded data no longer references.
async fn mark_unused_rows(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    revn: i64,
    now_ms: i64,
    data: &Value,
    used_media: &BTreeSet<Uuid>,
    used_objects: Vec<String>,
) -> Result<(), ServiceError> {
    sqlx::query(SQL_MARK_FILE_MEDIA_OBJECTS_DELETED)
        .bind(file_id)
        .bind(now_ms)
        .bind(used_media.iter().copied().collect::<Vec<_>>())
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    sqlx::query(SQL_MARK_FILE_THUMBNAILS_DELETED)
        .bind(file_id)
        .bind(now_ms)
        .bind(revn)
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    sqlx::query(SQL_MARK_OBJECT_THUMBNAILS_DELETED)
        .bind(file_id)
        .bind(now_ms)
        .bind(used_objects)
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    sqlx::query(SQL_MARK_FRAGMENTS_DELETED)
        .bind(file_id)
        .bind(now_ms)
        .bind(collect_used_pointer_ids(data))
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(())
}

/// `clean-deleted-components!`: drop deleted components that no file uses.
///
/// A component counts as used when any shape in this file or in a file that
/// links this one as a library points at it. Returns whether the data
/// changed and must be written back.
async fn prune_deleted_components(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    blobs: Option<&Arc<dyn FileDataBlobReader>>,
    file_id: Uuid,
    data: &mut Value,
) -> Result<bool, ServiceError> {
    let deleted = collect_deleted_component_ids(data);
    if deleted.is_empty() {
        return Ok(false);
    }
    // Clojure reads this file with `:realize? true`. A pointer page hides its
    // shapes, so pruning now could delete a component that is still in use.
    if has_unresolved_pointers(data) {
        return Ok(false);
    }
    let mut used: BTreeSet<Uuid> = deleted
        .iter()
        .copied()
        .filter(|id| component_used_in(data, file_id, *id))
        .collect();
    for row in sqlx::query(SQL_LIBRARY_CONSUMERS)
        .bind(file_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?
    {
        let consumer: Uuid = row
            .try_get("id")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        if consumer == file_id {
            continue;
        }
        let backend: String = row
            .try_get("backend")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let raw: Option<Vec<u8>> = row
            .try_get("data")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let storage_ref: Option<String> = row
            .try_get("storage_ref_id")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(raw) = load_file_data(blobs, consumer, &backend, raw, storage_ref).await? else {
            // An unreadable consumer keeps every candidate alive.
            return Ok(false);
        };
        let consumer_data = fdata::decode(&raw, &fdata::Limits::default()).map_err(|error| {
            ServiceError::new(format!("consumer file data could not be decoded: {error}"))
        })?;
        if has_unresolved_pointers(&consumer_data) {
            return Ok(false);
        }
        for id in &deleted {
            if component_used_in(&consumer_data, file_id, *id) {
                used.insert(*id);
            }
        }
    }
    let unused: BTreeSet<Uuid> = deleted.difference(&used).copied().collect();
    if unused.is_empty() {
        return Ok(false);
    }
    Ok(remove_components(data, &unused))
}

fn ensure_schema(data: &Value) -> Result<(), ServiceError> {
    let errors = rpc::file_schema::validate_file_data(data);
    if errors.is_empty() {
        return Ok(());
    }
    Err(ServiceError::new(format!(
        "file data is not valid: {}",
        errors.join("; ")
    )))
}

/// Encode and write the pruned data back to its original backend column.
async fn persist_file_data(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    backend: &str,
    data: &Value,
) -> Result<(), ServiceError> {
    let encoded = fdata::encode(data, &fdata::Limits::default())
        .map_err(|error| ServiceError::new(format!("file data could not be encoded: {error}")))?;
    let sql = if backend == "legacy-db" {
        SQL_WRITE_LEGACY_DATA
    } else {
        SQL_WRITE_FILE_DATA
    };
    sqlx::query(sql)
        .bind(file_id)
        .bind(encoded)
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(())
}

/// Write the cleaned data back to the backend that held it. A `storage`
/// file without a writer keeps its in-memory-only result.
async fn persist_cleaned_data(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    backend: &str,
    store: Option<&dyn FileDataBlobStore>,
    data: &Value,
) -> Result<(), ServiceError> {
    if backend == "storage" {
        if let Some(store) = store {
            persist_storage_file_data(tx, file_id, store, data).await?;
        }
    } else {
        persist_file_data(tx, file_id, backend, data).await?;
    }
    Ok(())
}

/// Encode the cleaned data, store it as a new `file-data` object and point
/// the existing row at it. The old object is left for the touched-object GC.
async fn persist_storage_file_data(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    store: &dyn FileDataBlobStore,
    data: &Value,
) -> Result<(), ServiceError> {
    let object_id = upload_storage_blob(store, file_id, data).await?;
    sqlx::query(SQL_WRITE_STORAGE_FILE_DATA)
        .bind(file_id)
        .bind(object_id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(())
}

/// Encode one file-data value and hand it to the object store.
async fn upload_storage_blob(
    store: &dyn FileDataBlobStore,
    file_id: Uuid,
    data: &Value,
) -> Result<Uuid, ServiceError> {
    let encoded = fdata::encode(data, &fdata::Limits::default())
        .map_err(|error| ServiceError::new(format!("file data could not be encoded: {error}")))?;
    store.put(file_id, file_id, encoded).await
}

/// Resolve pointer pages before inspecting shapes, like `bfc/get-file` with
/// `:realize? true`. Missing fragments stay as pointers, and the component
/// pruning pass then skips the file.
async fn realize_file_pointers(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    blobs: Option<&Arc<dyn FileDataBlobReader>>,
    file_id: Uuid,
    mut data: Value,
) -> Result<(Value, bool), ServiceError> {
    let ids = collect_used_pointer_ids(&data);
    if ids.is_empty() {
        return Ok((data, false));
    }
    let mut resolved = BTreeMap::new();
    for id in ids {
        if let Some(value) = load_fragment(tx, blobs, file_id, id).await? {
            resolved.insert(id, value);
        }
    }
    let changed = apply_resolved_pointers(&mut data, &resolved);
    Ok((data, changed))
}

async fn load_fragment(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    blobs: Option<&Arc<dyn FileDataBlobReader>>,
    file_id: Uuid,
    fragment_id: Uuid,
) -> Result<Option<Value>, ServiceError> {
    let row = sqlx::query(SQL_FILE_FRAGMENT)
        .bind(file_id)
        .bind(fragment_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let Some(row) = row else {
        return Ok(None);
    };
    let backend: String = row
        .try_get("backend")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let inline: Option<Vec<u8>> = row
        .try_get("data")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let storage_ref: Option<String> = row
        .try_get("storage_ref_id")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let Some(raw) = load_file_data(blobs, file_id, &backend, inline, storage_ref).await? else {
        return Ok(None);
    };
    let value = fdata::decode(&raw, &fdata::Limits::default()).map_err(|error| {
        ServiceError::new(format!(
            "fragment {fragment_id} could not be decoded: {error}"
        ))
    })?;
    Ok(Some(value))
}

/// Replace pointer values at the data top level and in `pages-index`.
#[must_use]
pub fn apply_resolved_pointers(data: &mut Value, resolved: &BTreeMap<Uuid, Value>) -> bool {
    let (Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map)) = data else {
        return false;
    };
    let mut changed = replace_pointers_in_map(map, resolved);
    let Some(mut pages) = map.get(&Value::kw("pages-index")).cloned() else {
        return changed;
    };
    let page_changed = match &mut pages {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            replace_pointers_in_map(map, resolved)
        }
        _ => false,
    };
    if page_changed {
        map.insert(Value::kw("pages-index"), pages);
        changed = true;
    }
    changed
}

fn replace_pointers_in_map(map: &mut transit::Map, resolved: &BTreeMap<Uuid, Value>) -> bool {
    let entries: Vec<(Value, Value)> = map
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut changed = false;
    for (key, value) in entries {
        if let Some(replacement) = resolved_value(&value, resolved) {
            map.insert(key, replacement);
            changed = true;
        }
    }
    changed
}

fn resolved_value(value: &Value, resolved: &BTreeMap<Uuid, Value>) -> Option<Value> {
    let Value::Pointer { id, .. } = value else {
        return None;
    };
    resolved.get(&id.as_uuid()?).cloned()
}

/// True when a top-level value or a `pages-index` page is still a pointer.
///
/// Callers must realize these before they inspect shapes; otherwise a page
/// that points at a fragment looks empty.
#[must_use]
pub fn has_unresolved_pointers(data: &Value) -> bool {
    let Some(map) = data.as_map() else {
        return false;
    };
    if map
        .values()
        .any(|value| matches!(value, Value::Pointer { .. }))
    {
        return true;
    }
    map.get_kw("pages-index")
        .and_then(Value::as_map)
        .is_some_and(|pages| {
            pages
                .values()
                .any(|page| matches!(page, Value::Pointer { .. }))
        })
}

/// Ids of components marked `:deleted true`.
#[must_use]
pub fn collect_deleted_component_ids(data: &Value) -> BTreeSet<Uuid> {
    let mut ids = BTreeSet::new();
    let Some(components) = data.get_kw("components").and_then(Value::as_map) else {
        return ids;
    };
    for (key, component) in components.iter() {
        let Some(id) = key.as_uuid() else {
            continue;
        };
        if matches!(component.get_kw("deleted"), Some(Value::Bool(true))) {
            ids.insert(id);
        }
    }
    ids
}

/// `ctf/used-in?` for components: any shape in the pages or in the component
/// bodies points at `component_id` of `library_id`.
#[must_use]
pub fn component_used_in(data: &Value, library_id: Uuid, component_id: Uuid) -> bool {
    let containers = ["pages-index", "components"].into_iter().filter_map(|key| {
        data.get_kw(key).and_then(Value::as_map).map(|map| {
            map.iter()
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        })
    });
    for container in containers {
        for entry in container {
            let Some(objects) = entry.get_kw("objects").and_then(Value::as_map) else {
                continue;
            };
            if objects.iter().any(|(_, shape)| {
                shape.get_kw("component-id").and_then(Value::as_uuid) == Some(component_id)
                    && shape.get_kw("component-file").and_then(Value::as_uuid) == Some(library_id)
            }) {
                return true;
            }
        }
    }
    false
}

/// `ctkl/delete-component`: remove the entries from the components map.
pub fn remove_components(data: &mut Value, ids: &BTreeSet<Uuid>) -> bool {
    let Some(current) = data.get_kw("components").cloned() else {
        return false;
    };
    let Some((filtered, removed)) = filter_component_map(&current, ids) else {
        return false;
    };
    if !removed {
        return false;
    }
    match data {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            map.insert(Value::kw("components"), filtered);
            true
        }
        _ => false,
    }
}

/// Rebuild the components map without `ids`, keeping its variant.
fn filter_component_map(value: &Value, ids: &BTreeSet<Uuid>) -> Option<(Value, bool)> {
    let keep = |key: &Value| !key.as_uuid().is_some_and(|id| ids.contains(&id));
    let rebuild = |map: &transit::Map| {
        let mut out = transit::Map::new();
        for (key, value) in map.iter() {
            if keep(key) {
                out.insert(key.clone(), value.clone());
            }
        }
        out
    };
    match value {
        Value::Map(map) => {
            let out = rebuild(map);
            Some((Value::Map(out.clone()), out.len() != map.len()))
        }
        Value::OrderedMap(map) => {
            let out = rebuild(map);
            Some((Value::OrderedMap(out.clone()), out.len() != map.len()))
        }
        Value::ObjectsMap(map) => {
            let out = rebuild(map);
            Some((Value::ObjectsMap(out.clone()), out.len() != map.len()))
        }
        _ => None,
    }
}

/// Extend `used` with the media referenced by every snapshot of the file.
///
/// Returns `false` when a snapshot needs the blob store, in which case the
/// caller must skip the whole file.
async fn collect_snapshot_media(
    blobs: Option<&Arc<dyn FileDataBlobReader>>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    used: &mut BTreeSet<Uuid>,
) -> Result<bool, ServiceError> {
    for snapshot in sqlx::query(SQL_SNAPSHOT_DATA)
        .bind(file_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?
    {
        let backend: String = snapshot
            .try_get("backend")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let snapshot_data: Option<Vec<u8>> = snapshot
            .try_get("data")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let storage_ref: Option<String> = snapshot
            .try_get("storage_ref_id")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(snapshot_data) =
            load_file_data(blobs, file_id, &backend, snapshot_data, storage_ref).await?
        else {
            return Ok(false);
        };
        let snapshot_data = fdata::decode(&snapshot_data, &fdata::Limits::default())
            .map_err(|error| ServiceError::new(format!("snapshot data is corrupt: {error}")))?;
        used.extend(collect_used_media(&snapshot_data));
    }
    Ok(true)
}

/// Resolve one `file_data` blob from its row: inline bytes when the backend
/// keeps them in the database, object storage otherwise.
///
/// Returns `None` when the row is storage-backed and no reader is wired, so
/// the caller can skip the file instead of trimming blind.
async fn load_file_data(
    blobs: Option<&Arc<dyn FileDataBlobReader>>,
    file_id: Uuid,
    backend: &str,
    inline: Option<Vec<u8>>,
    storage_ref: Option<String>,
) -> Result<Option<Vec<u8>>, ServiceError> {
    if backend != "storage" {
        return Ok(inline);
    }
    let Some(blobs) = blobs else {
        tracing::debug!(%file_id, "file-gc skipped: no blob reader for storage data");
        return Ok(None);
    };
    let Some(storage_ref) = storage_ref else {
        return Err(ServiceError::new(format!(
            "file {file_id}: storage-backed data has no storage-ref-id"
        )));
    };
    let object_id = Uuid::parse_str(&storage_ref).map_err(|error| {
        ServiceError::new(format!(
            "file {file_id}: storage-ref-id is not a UUID ({storage_ref}): {error}"
        ))
    })?;
    blobs.read(object_id).await.map(Some)
}

/// Pointer ids held by the top-level data map and its `pages-index` values,
/// like `feat.fdata/get-used-pointer-ids`.
#[must_use]
pub fn collect_used_pointer_ids(data: &Value) -> Vec<Uuid> {
    let mut used = BTreeSet::new();
    let Value::Map(data) = data else {
        return Vec::new();
    };
    for value in data.values() {
        collect_pointer_id(value, &mut used);
    }
    if let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) {
        for value in pages.values() {
            collect_pointer_id(value, &mut used);
        }
    }
    used.into_iter().collect()
}

fn collect_pointer_id(value: &Value, used: &mut BTreeSet<Uuid>) {
    if let Value::Pointer { id, .. } = value {
        if let Some(id) = id.as_uuid() {
            used.insert(id);
        }
    }
}

/// `<file>/<page>/<frame>/{frame,component}` for every frame in every page.
#[must_use]
pub fn collect_frame_object_ids(data: &Value, file_id: Uuid) -> Vec<String> {
    let mut ids = Vec::new();
    let Value::Map(data) = data else {
        return ids;
    };
    let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) else {
        return ids;
    };
    for (page_id, page) in pages.iter() {
        let Some(page_id) = page_id.as_uuid() else {
            continue;
        };
        let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
            continue;
        };
        for (object_id, shape) in objects.iter() {
            if shape.get_kw("type").and_then(Value::as_keyword) != Some("frame") {
                continue;
            }
            let Some(object_id) = object_id.as_uuid() else {
                continue;
            };
            ids.push(format!("{file_id}/{page_id}/{object_id}/frame"));
            ids.push(format!("{file_id}/{page_id}/{object_id}/component"));
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use transit::Map;

    use super::*;

    fn media(id: u128) -> Value {
        Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(id)))])
    }

    fn file_data() -> Value {
        let page_id = Uuid::from_u128(200);
        let frame_id = Uuid::from_u128(300);
        let rect_id = Uuid::from_u128(301);
        let frame = Value::map([
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("fill-image"), media(1)),
            (
                Value::kw("fills"),
                Value::Array(vec![Value::map([(Value::kw("fill-image"), media(2))])]),
            ),
            (
                Value::kw("strokes"),
                Value::Array(vec![Value::map([(Value::kw("stroke-image"), media(3))])]),
            ),
        ]);
        let rect = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("metadata"), media(4)),
            (
                Value::kw("content"),
                Value::map([(
                    Value::kw("children"),
                    Value::Array(vec![Value::map([(
                        Value::kw("fills"),
                        Value::Array(vec![Value::map([(Value::kw("fill-image"), media(5))])]),
                    )])]),
                )]),
            ),
        ]);
        let page = Value::map([(
            Value::kw("objects"),
            Value::map([(Value::Uuid(frame_id), frame), (Value::Uuid(rect_id), rect)]),
        )]);
        let component = Value::map([(
            Value::kw("objects"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(302)),
                Value::map([(Value::kw("metadata"), media(6))]),
            )]),
        )]);
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(Value::Uuid(page_id), page)]),
            ),
            (
                Value::kw("components"),
                Value::map([(Value::Uuid(Uuid::from_u128(400)), component)]),
            ),
            (
                Value::kw("media"),
                Value::map([(Value::Uuid(Uuid::from_u128(7)), Value::map([]))]),
            ),
        ])
    }

    #[test]
    fn media_refs_from_every_shape_position_are_collected() {
        let used = collect_used_media(&file_data());
        let expected: BTreeSet<Uuid> = (1..=7).map(Uuid::from_u128).collect();
        assert_eq!(used, expected);
    }

    #[test]
    fn only_frames_produce_object_thumbnail_ids() {
        let file_id = Uuid::from_u128(100);
        let ids = collect_frame_object_ids(&file_data(), file_id);
        let page_id = Uuid::from_u128(200);
        let frame_id = Uuid::from_u128(300);
        assert_eq!(
            ids,
            vec![
                format!("{file_id}/{page_id}/{frame_id}/frame"),
                format!("{file_id}/{page_id}/{frame_id}/component"),
            ]
        );
    }

    #[test]
    fn an_unexpected_shape_still_returns_an_empty_set() {
        assert!(collect_used_media(&Value::map([])).is_empty());
        assert!(collect_frame_object_ids(&Value::Integer(1), Uuid::nil()).is_empty());
    }

    #[test]
    fn pointers_at_known_positions_are_collected() {
        let data = Value::map([
            (Value::kw("components"), pointer(10)),
            (Value::kw("media"), Value::map([])),
            (
                Value::kw("pages-index"),
                Value::map([
                    (Value::Uuid(Uuid::from_u128(1)), pointer(11)),
                    (Value::Uuid(Uuid::from_u128(2)), Value::map([])),
                ]),
            ),
        ]);
        assert_eq!(
            collect_used_pointer_ids(&data),
            vec![Uuid::from_u128(10), Uuid::from_u128(11)]
        );
    }

    #[test]
    fn a_file_without_pointers_holds_no_fragments() {
        assert!(collect_used_pointer_ids(&file_data()).is_empty());
        assert!(collect_used_pointer_ids(&Value::Integer(1)).is_empty());
    }

    #[test]
    fn only_deleted_true_components_are_collected() {
        let deleted = Uuid::from_u128(1);
        let live = Uuid::from_u128(2);
        let data = Value::map([(
            Value::kw("components"),
            Value::map([
                (
                    Value::Uuid(deleted),
                    Value::map([(Value::kw("deleted"), Value::Bool(true))]),
                ),
                (
                    Value::Uuid(live),
                    Value::map([(Value::kw("deleted"), Value::Bool(false))]),
                ),
                (Value::Uuid(Uuid::from_u128(3)), Value::map([])),
            ]),
        )]);
        assert_eq!(
            collect_deleted_component_ids(&data),
            BTreeSet::from([deleted])
        );
    }

    #[test]
    fn a_component_is_used_by_matching_id_and_file() {
        let library = Uuid::from_u128(10);
        let component = Uuid::from_u128(20);
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(30)),
                Value::map([(
                    Value::kw("objects"),
                    Value::map([(
                        Value::Uuid(Uuid::from_u128(40)),
                        Value::map([
                            (Value::kw("component-id"), Value::Uuid(component)),
                            (Value::kw("component-file"), Value::Uuid(library)),
                        ]),
                    )]),
                )]),
            )]),
        )]);
        assert!(component_used_in(&data, library, component));
    }

    #[test]
    fn a_component_from_another_library_is_not_used() {
        let library = Uuid::from_u128(10);
        let component = Uuid::from_u128(20);
        let data = Value::map([(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(50)),
                Value::map([(
                    Value::kw("objects"),
                    Value::map([(
                        Value::Uuid(Uuid::from_u128(40)),
                        Value::map([
                            (Value::kw("component-id"), Value::Uuid(component)),
                            (
                                Value::kw("component-file"),
                                Value::Uuid(Uuid::from_u128(99)),
                            ),
                        ]),
                    )]),
                )]),
            )]),
        )]);
        assert!(!component_used_in(&data, library, component));
    }

    #[test]
    fn remove_components_keeps_the_map_variant() {
        let gone = Uuid::from_u128(1);
        let kept = Uuid::from_u128(2);
        let mut ordered = Map::new();
        ordered.insert(Value::Uuid(gone), Value::map([]));
        ordered.insert(Value::Uuid(kept), Value::map([]));
        let objects = ordered.clone();
        let mut outer = Map::new();
        outer.insert(Value::kw("components"), Value::OrderedMap(ordered.clone()));
        let mut data = Value::Map(outer.clone());
        assert!(remove_components(&mut data, &BTreeSet::from([gone])));
        assert!(matches!(
            data.get_kw("components"),
            Some(Value::OrderedMap(_))
        ));

        outer.insert(Value::kw("components"), Value::ObjectsMap(objects.clone()));
        let mut data = Value::Map(outer);
        assert!(remove_components(&mut data, &BTreeSet::from([gone])));
        let components = data.get_kw("components").expect("components");
        assert!(matches!(components, Value::ObjectsMap(_)));
        let ids: Vec<Uuid> = components
            .as_map()
            .expect("map")
            .keys()
            .filter_map(Value::as_uuid)
            .collect();
        assert_eq!(ids, vec![kept]);
    }

    #[test]
    fn remove_components_reports_no_change_when_nothing_matches() {
        let mut data = Value::map([(
            Value::kw("components"),
            Value::map([(Value::Uuid(Uuid::from_u128(1)), Value::map([]))]),
        )]);
        assert!(!remove_components(
            &mut data,
            &BTreeSet::from([Uuid::from_u128(9)])
        ));
    }

    #[test]
    fn pointer_pages_are_detected_as_unresolved() {
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(Uuid::from_u128(1)), pointer(11))]),
        )]);
        assert!(has_unresolved_pointers(&data));
        assert!(!has_unresolved_pointers(&file_data()));
    }

    #[test]
    fn resolved_pointers_replace_top_level_and_pages() {
        let components = Uuid::from_u128(10);
        let page = Uuid::from_u128(11);
        let mut data = Value::map([
            (Value::kw("components"), pointer(10)),
            (
                Value::kw("pages-index"),
                Value::map([(Value::Uuid(Uuid::from_u128(1)), pointer(11))]),
            ),
        ]);
        let resolved = BTreeMap::from([
            (
                components,
                Value::map([(Value::kw("marker"), Value::Integer(1))]),
            ),
            (page, Value::map([(Value::kw("objects"), Value::map([]))])),
        ]);
        assert!(apply_resolved_pointers(&mut data, &resolved));
        assert!(!has_unresolved_pointers(&data));
        assert_eq!(
            data.get_kw("components")
                .and_then(|value| value.get_kw("marker"))
                .and_then(Value::as_i64),
            Some(1)
        );
    }

    #[test]
    fn missing_fragments_leave_pointers_alone() {
        let mut data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(Uuid::from_u128(1)), pointer(11))]),
        )]);
        assert!(!apply_resolved_pointers(&mut data, &BTreeMap::new()));
        assert!(has_unresolved_pointers(&data));
    }

    fn pointer(id: u128) -> Value {
        Value::Pointer {
            id: Box::new(Value::Uuid(Uuid::from_u128(id))),
            meta: None,
        }
    }

    #[derive(Default)]
    struct FakeBlobs {
        content: Vec<u8>,
        reads: Mutex<Vec<Uuid>>,
    }

    #[derive(Default)]
    struct FakeStore {
        puts: Mutex<Vec<(Uuid, Uuid, Vec<u8>)>>,
    }

    #[async_trait]
    impl FileDataBlobStore for FakeStore {
        async fn put(
            &self,
            file_id: Uuid,
            id: Uuid,
            content: Vec<u8>,
        ) -> Result<Uuid, ServiceError> {
            self.puts.lock().expect("lock").push((file_id, id, content));
            Ok(Uuid::from_u128(900))
        }
    }

    #[tokio::test]
    async fn storage_write_back_uploads_the_reencoded_file() {
        let store = FakeStore::default();
        let file_id = Uuid::from_u128(1);
        let data = file_data();
        let object_id = upload_storage_blob(&store, file_id, &data)
            .await
            .expect("upload");
        assert_eq!(object_id, Uuid::from_u128(900));
        let puts = store.puts.lock().expect("lock");
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].0, file_id);
        assert_eq!(puts[0].1, file_id);
        let decoded = fdata::decode(&puts[0].2, &fdata::Limits::default()).expect("decode");
        let reencoded = fdata::encode(&decoded, &fdata::Limits::default()).expect("re-encode");
        assert_eq!(reencoded, puts[0].2);
    }

    #[async_trait]
    impl FileDataBlobReader for FakeBlobs {
        async fn read(&self, id: Uuid) -> Result<Vec<u8>, ServiceError> {
            self.reads.lock().expect("lock").push(id);
            Ok(self.content.clone())
        }
    }

    #[tokio::test]
    async fn inline_data_needs_no_reader() {
        let data = load_file_data(None, Uuid::from_u128(1), "db", Some(vec![1, 2]), None)
            .await
            .expect("inline");
        assert_eq!(data, Some(vec![1, 2]));
    }

    #[tokio::test]
    async fn storage_data_goes_through_the_reader() {
        let blobs = Arc::new(FakeBlobs {
            content: vec![3, 4],
            ..FakeBlobs::default()
        });
        let object_id = Uuid::from_u128(20);
        let data = load_file_data(
            Some(&(Arc::clone(&blobs) as Arc<dyn FileDataBlobReader>)),
            Uuid::from_u128(1),
            "storage",
            None,
            Some(object_id.to_string()),
        )
        .await
        .expect("storage");
        assert_eq!(data, Some(vec![3, 4]));
        assert_eq!(*blobs.reads.lock().expect("lock"), vec![object_id]);
    }

    #[tokio::test]
    async fn storage_data_without_a_reader_is_skipped() {
        let data = load_file_data(
            None,
            Uuid::from_u128(1),
            "storage",
            None,
            Some(Uuid::from_u128(20).to_string()),
        )
        .await
        .expect("skip");
        assert_eq!(data, None);
    }

    #[tokio::test]
    async fn a_broken_storage_ref_is_an_error() {
        let blobs = Arc::new(FakeBlobs::default());
        let error = load_file_data(
            Some(&(blobs as Arc<dyn FileDataBlobReader>)),
            Uuid::from_u128(1),
            "storage",
            None,
            Some("not-a-uuid".to_owned()),
        )
        .await
        .expect_err("broken ref");
        assert!(error.message().contains("storage-ref-id"));
    }
}
