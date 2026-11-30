//! PostgreSQL adapters for `file-gc-scheduler` and `file-gc`.

use std::{collections::BTreeSet, time::Duration};

use async_trait::async_trait;
use chrono::Utc;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;
use worker::{task_queue, FileGcSchedulerTasks, FileGcTasks, ServiceError};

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

/// Locks one live file and returns its revision and stored data.
const SQL_LOCK_FILE: &str = "SELECT f.id, \
        COALESCE(f.revn, 0)::bigint AS revn, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data \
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
   FROM file_change AS c \
   LEFT JOIN file_data AS fd ON (fd.file_id = c.file_id AND fd.id = c.id) \
  WHERE c.file_id = $1";

/// Trims unused media and thumbnails of one file.
#[derive(Debug, Clone)]
pub struct PgFileGc {
    database: db::Database,
    tenant: String,
    offload: bool,
}

impl PgFileGc {
    /// Build the adapter for one tenant.
    #[must_use]
    pub fn new(database: db::Database, tenant: impl Into<String>) -> Self {
        Self {
            database,
            tenant: tenant.into(),
            offload: false,
        }
    }

    /// Enqueue `offload-file-data` after a successful trim, like the
    /// `tiered-file-data-storage` branch of the Clojure handler.
    #[must_use]
    pub fn with_offload(mut self, enabled: bool) -> Self {
        self.offload = enabled;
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
        let Some(data) = data else {
            // Storage-backed file data needs the blob store; this adapter
            // leaves those files untouched instead of trimming blind.
            tracing::debug!(%file_id, %backend, "file-gc skipped: no inline data");
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        };
        let data = fdata::decode(&data, &fdata::Limits::default()).map_err(|error| {
            ServiceError::new(format!("file data could not be decoded: {error}"))
        })?;

        let mut used_media = collect_used_media(&data);
        if !collect_snapshot_media(&mut tx, file_id, &mut used_media).await? {
            tx.commit()
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            return Ok(false);
        }
        let used_objects = collect_frame_object_ids(&data, file_id);
        let now_ms = Utc::now().timestamp_millis();
        sqlx::query(SQL_MARK_FILE_MEDIA_OBJECTS_DELETED)
            .bind(file_id)
            .bind(now_ms)
            .bind(used_media.iter().copied().collect::<Vec<_>>())
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        sqlx::query(SQL_MARK_FILE_THUMBNAILS_DELETED)
            .bind(file_id)
            .bind(now_ms)
            .bind(current)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        sqlx::query(SQL_MARK_OBJECT_THUMBNAILS_DELETED)
            .bind(file_id)
            .bind(now_ms)
            .bind(used_objects)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        sqlx::query(SQL_MARK_FRAGMENTS_DELETED)
            .bind(file_id)
            .bind(now_ms)
            .bind(collect_used_pointer_ids(&data))
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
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

/// Extend `used` with the media referenced by every snapshot of the file.
///
/// Returns `false` when a snapshot needs the blob store, in which case the
/// caller must skip the whole file.
async fn collect_snapshot_media(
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
        let snapshot_data: Option<Vec<u8>> = snapshot
            .try_get("data")
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(snapshot_data) = snapshot_data else {
            // A storage-backed snapshot needs the blob store; keep every
            // media row instead of guessing what it references.
            tracing::debug!(%file_id, "file-gc skipped: snapshot data is not inline");
            return Ok(false);
        };
        let snapshot_data = fdata::decode(&snapshot_data, &fdata::Limits::default())
            .map_err(|error| ServiceError::new(format!("snapshot data is corrupt: {error}")))?;
        used.extend(collect_used_media(&snapshot_data));
    }
    Ok(true)
}

/// Ids referenced by `fill-image`, `metadata`, `fills`, `strokes` and the
/// text content tree, plus every key of the top-level `media` map.
#[must_use]
pub fn collect_used_media(data: &Value) -> BTreeSet<Uuid> {
    let mut used = BTreeSet::new();
    let Value::Map(data) = data else {
        return used;
    };
    for container in ["pages-index", "components"] {
        let Some(entries) = data.get_kw(container).and_then(Value::as_map) else {
            continue;
        };
        for container_value in entries.values() {
            let Some(objects) = container_value.get_kw("objects").and_then(Value::as_map) else {
                continue;
            };
            for shape in objects.values() {
                collect_shape_media(shape, &mut used);
            }
        }
    }
    if let Some(media) = data.get_kw("media").and_then(Value::as_map) {
        for key in media.keys() {
            if let Some(id) = key.as_uuid() {
                used.insert(id);
            }
        }
    }
    used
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

fn collect_shape_media(shape: &Value, used: &mut BTreeSet<Uuid>) {
    let Value::Map(shape) = shape else {
        return;
    };
    for key in ["fill-image", "metadata"] {
        if let Some(id) = shape
            .get_kw(key)
            .and_then(Value::as_map)
            .and_then(|inner| inner.get_kw("id"))
            .and_then(Value::as_uuid)
        {
            used.insert(id);
        }
    }
    for (key, inner) in [("fills", "fill-image"), ("strokes", "stroke-image")] {
        let Some(items) = shape.get_kw(key).and_then(Value::items) else {
            continue;
        };
        for item in items {
            if let Some(id) = item
                .get_kw(inner)
                .and_then(Value::as_map)
                .and_then(|image| image.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                used.insert(id);
            }
        }
    }
    if let Some(content) = shape.get_kw("content") {
        collect_content_media(content, used);
    }
}

fn collect_content_media(node: &Value, used: &mut BTreeSet<Uuid>) {
    let Value::Map(node) = node else {
        return;
    };
    if let Some(fills) = node.get_kw("fills").and_then(Value::items) {
        for fill in fills {
            if let Some(id) = fill
                .get_kw("fill-image")
                .and_then(Value::as_map)
                .and_then(|image| image.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                used.insert(id);
            }
        }
    }
    if let Some(children) = node.get_kw("children").and_then(Value::items) {
        for child in children {
            collect_content_media(child, used);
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

    fn pointer(id: u128) -> Value {
        Value::Pointer {
            id: Box::new(Value::Uuid(Uuid::from_u128(id))),
            meta: None,
        }
    }
}
