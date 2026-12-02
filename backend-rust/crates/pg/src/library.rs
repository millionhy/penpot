//! Library absorption shared by `set-file-shared`, `delete-file` and the
//! `delete-object` worker task.
//!
//! `app.rpc.commands.files/absorb-library` loads a shared library with
//! `:include-deleted? true` and copies every asset its consumers use into
//! those consumer files. Each consumer gets `revn + 1`, a fresh
//! `modified_at` and a cleared `has_media_trimmed` flag. The caller deletes
//! `file_library_rel` and unsets `is_shared` in the same transaction.
//!
//! Known deviations: consumer files are not migrated before the absorption
//! and pointer pages are written back realized instead of being repacked
//! into fragments.

use std::collections::BTreeMap;

use errors::Cause;
use rpc::commands::files::{decode_file_blob, FileBlobStore, FileDataBackend};
use rpc::file_update::FileDataWriter;
use sqlx::{Postgres, Row, Transaction};
use transit::{Map, Value};
use uuid::Uuid;

use crate::file_gc::{apply_resolved_pointers, collect_used_pointer_ids, has_unresolved_pointers};
use crate::file_update::{
    metadata_with_storage_ref, metadata_without_storage_ref, SQL_UPSERT_FILE_DATA,
    SQL_UPSERT_STORAGE_FILE_DATA,
};

/// `sql:get-referenced-files`, keeping the reference order.
const SQL_LIBRARY_CONSUMERS: &str = "SELECT f.id \
   FROM file_library_rel AS flr \
   INNER JOIN file AS f ON (f.id = flr.file_id) \
  WHERE flr.library_file_id = $1 \
    AND (f.deleted_at IS NULL OR f.deleted_at > now()) \
  ORDER BY f.created_at ASC";

/// `bfc/get-file` with `:include-deleted? true` and `:lock-for-update? true`.
const SQL_LOCK_FILE: &str = "SELECT f.id, \
        COALESCE(f.revn, 0)::bigint AS revn, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        fd.metadata->>'storage-ref-id' AS storage_ref_id, \
        COALESCE(fd.metadata::text, '{}') AS metadata, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
  WHERE f.id = $1 \
    FOR UPDATE OF f";

/// One live pointer fragment, like `fdata/load-pointer`.
const SQL_FRAGMENT: &str = "SELECT COALESCE(backend, 'db') AS backend, \
        metadata->>'storage-ref-id' AS storage_ref_id, \
        data \
   FROM file_data \
  WHERE file_id = $1 \
    AND id = $2 \
    AND type = 'fragment' \
    AND deleted_at IS NULL";

/// `bfc/update-file!` part that touches the `file` row.
const SQL_UPDATE_FILE: &str = "UPDATE file \
   SET revn = $2, \
       modified_at = to_timestamp($3::bigint::double precision / 1000.0), \
       has_media_trimmed = false \
 WHERE id = $1";

/// Blob access for one absorption pass.
#[derive(Clone, Copy)]
pub(crate) struct AbsorbSource<'a> {
    pub blobs: Option<&'a dyn FileBlobStore>,
    pub writer: Option<&'a dyn FileDataWriter>,
    /// `file-data-backend`; `fdata/upsert!` applies it to every write.
    pub backend: FileDataBackend,
}

struct LockedFile {
    revn: i64,
    backend: FileDataBackend,
    storage_ref_id: Option<String>,
    metadata: String,
    data: Option<Vec<u8>>,
}

/// Copy the assets `library_data` contributes into `file_data`.
///
/// Both maps need their `:id`; the caller has them from the rows even when
/// the stored blob predates the field.
#[must_use]
pub fn absorbed_value(
    file_id: Uuid,
    file_data: &Value,
    library_id: Uuid,
    library_data: &Value,
    now_ms: i64,
) -> Value {
    let consumer = with_file_id(file_data.clone(), file_id);
    let library = with_file_id(library_data.clone(), library_id);
    binfile::merge::absorb_assets(&consumer, &library, now_ms)
}

/// Absorb `library_id` into every live file that links it.
///
/// Returns the number of rewritten consumer files. Missing fragments or a
/// failing storage write abort the pass so the caller can roll back.
pub(crate) async fn absorb_library(
    tx: &mut Transaction<'_, Postgres>,
    source: AbsorbSource<'_>,
    library_id: Uuid,
    now_ms: i64,
) -> Result<usize, Cause> {
    let consumers: Vec<Uuid> = sqlx::query_scalar(SQL_LIBRARY_CONSUMERS)
        .bind(library_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    if consumers.is_empty() {
        return Ok(0);
    }

    let library = lock_file(tx, library_id).await?;
    let library_data = load_data(tx, source.blobs, library_id, &library).await?;
    let mut absorbed = 0;
    for consumer_id in consumers {
        if consumer_id == library_id {
            continue;
        }
        let consumer = lock_file(tx, consumer_id).await?;
        let data = load_data(tx, source.blobs, consumer_id, &consumer).await?;
        let merged = absorbed_value(consumer_id, &data, library_id, &library_data, now_ms);
        let blob = fdata::encode(&merged, &fdata::Limits::default()).map_err(|error| {
            internal(
                "file-data-encode-failed",
                Some(&format!(
                    "the absorbed file data could not be encoded: {error}"
                )),
            )
        })?;
        write_file_data(tx, source, consumer_id, &consumer.metadata, blob, now_ms).await?;
        sqlx::query(SQL_UPDATE_FILE)
            .bind(consumer_id)
            .bind(consumer.revn.saturating_add(1))
            .bind(now_ms)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
        absorbed += 1;
    }
    Ok(absorbed)
}

/// `sql:get-referenced-files` as a boolean for callers that only need the
/// decision.
pub(crate) async fn has_consumers(
    tx: &mut Transaction<'_, Postgres>,
    library_id: Uuid,
) -> Result<bool, Cause> {
    let consumers: Option<Uuid> = sqlx::query_scalar(SQL_LIBRARY_CONSUMERS)
        .bind(library_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    Ok(consumers.is_some())
}

async fn lock_file(tx: &mut Transaction<'_, Postgres>, file_id: Uuid) -> Result<LockedFile, Cause> {
    let row = sqlx::query(SQL_LOCK_FILE)
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    let Some(row) = row else {
        return Err(not_found());
    };
    let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
    Ok(LockedFile {
        revn: row.try_get("revn").map_err(db::map_sqlx)?,
        backend: FileDataBackend::parse(&backend)?,
        storage_ref_id: row.try_get("storage_ref_id").map_err(db::map_sqlx)?,
        metadata: row.try_get("metadata").map_err(db::map_sqlx)?,
        data: row.try_get("data").map_err(db::map_sqlx)?,
    })
}

async fn load_data(
    tx: &mut Transaction<'_, Postgres>,
    blobs: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    file: &LockedFile,
) -> Result<Value, Cause> {
    let data = decode_file_blob(
        file.backend,
        file.data.as_deref(),
        file.storage_ref_id.as_deref(),
        blobs,
    )
    .await?;
    let data = with_file_id(data, file_id);
    realize_pointers(tx, blobs, file_id, data).await
}

async fn realize_pointers(
    tx: &mut Transaction<'_, Postgres>,
    blobs: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    mut data: Value,
) -> Result<Value, Cause> {
    let ids = collect_used_pointer_ids(&data);
    if ids.is_empty() {
        return Ok(data);
    }
    let mut resolved = BTreeMap::new();
    for id in ids {
        if let Some(value) = load_fragment(tx, blobs, file_id, id).await? {
            resolved.insert(id, value);
        }
    }
    let _ = apply_resolved_pointers(&mut data, &resolved);
    if has_unresolved_pointers(&data) {
        return Err(internal(
            "fragment-not-found",
            Some("a file fragment could not be resolved"),
        ));
    }
    Ok(data)
}

async fn load_fragment(
    tx: &mut Transaction<'_, Postgres>,
    blobs: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    fragment_id: Uuid,
) -> Result<Option<Value>, Cause> {
    let row = sqlx::query(SQL_FRAGMENT)
        .bind(file_id)
        .bind(fragment_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
    let inline: Option<Vec<u8>> = row.try_get("data").map_err(db::map_sqlx)?;
    let storage_ref_id: Option<String> = row.try_get("storage_ref_id").map_err(db::map_sqlx)?;
    let value = decode_file_blob(
        FileDataBackend::parse(&backend)?,
        inline.as_deref(),
        storage_ref_id.as_deref(),
        blobs,
    )
    .await?;
    Ok(Some(value))
}

async fn write_file_data(
    tx: &mut Transaction<'_, Postgres>,
    source: AbsorbSource<'_>,
    file_id: Uuid,
    metadata: &str,
    blob: Vec<u8>,
    now_ms: i64,
) -> Result<(), Cause> {
    match source.backend {
        FileDataBackend::Storage => {
            let Some(writer) = source.writer else {
                return Err(internal(
                    "file-data-storage-unsupported",
                    Some("storage-backed file data is not configured"),
                ));
            };
            let object_id = writer
                .put_file_data(file_id, blob)
                .await
                .map_err(|error| internal("file-data-storage-write-failed", Some(&error)))?;
            sqlx::query(SQL_UPSERT_STORAGE_FILE_DATA)
                .bind(file_id)
                .bind(metadata_with_storage_ref(metadata, object_id))
                .bind(now_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        FileDataBackend::LegacyDb | FileDataBackend::Db => {
            sqlx::query(SQL_UPSERT_FILE_DATA)
                .bind(file_id)
                .bind(metadata_without_storage_ref(metadata))
                .bind(&blob)
                .bind(now_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
    }
    Ok(())
}

fn with_file_id(mut data: Value, file_id: Uuid) -> Value {
    if let Some(map) = map_mut(&mut data) {
        map.insert(Value::kw("id"), Value::Uuid(file_id));
    }
    data
}

fn map_mut(value: &mut Value) -> Option<&mut Map> {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => Some(map),
        _ => None,
    }
}

fn not_found() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}

fn internal(code: &str, hint: Option<&str>) -> Cause {
    let mut entries = vec![
        (Value::kw("type"), Value::kw("internal")),
        (Value::kw("code"), Value::kw(code)),
    ];
    if let Some(hint) = hint {
        entries.push((Value::kw("hint"), Value::str(hint)));
    }
    Cause::error(Value::map(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: Uuid = Uuid::from_u128(1);
    const PAGE: Uuid = Uuid::from_u128(2);
    const LIBRARY: Uuid = Uuid::from_u128(3);
    const LIB_PAGE: Uuid = Uuid::from_u128(4);
    const COMPONENT: Uuid = Uuid::from_u128(5);
    const COMPONENT_ROOT: Uuid = Uuid::from_u128(6);
    const INSTANCE: Uuid = Uuid::from_u128(7);

    fn shape(id: Uuid, component: Option<(Uuid, Uuid)>) -> Value {
        let mut entries = vec![
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("name"), Value::str("Shape")),
            (Value::kw("x"), Value::Double(0.0)),
            (Value::kw("y"), Value::Double(0.0)),
            (Value::kw("width"), Value::Double(100.0)),
            (Value::kw("height"), Value::Double(100.0)),
        ];
        if let Some((component_id, component_file)) = component {
            entries.push((Value::kw("component-id"), Value::Uuid(component_id)));
            entries.push((Value::kw("component-file"), Value::Uuid(component_file)));
        }
        Value::map(entries)
    }

    fn file(shape: Value) -> Value {
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(PAGE),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(PAGE)),
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(Value::Uuid(INSTANCE), shape)]),
                        ),
                    ]),
                )]),
            ),
            (Value::kw("components"), Value::map([])),
        ])
    }

    fn library() -> Value {
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(LIB_PAGE),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(LIB_PAGE)),
                        (Value::kw("name"), Value::str("Library")),
                        (
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(COMPONENT_ROOT),
                                shape(COMPONENT_ROOT, None),
                            )]),
                        ),
                    ]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(COMPONENT),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(COMPONENT)),
                        (Value::kw("name"), Value::str("Card")),
                        (Value::kw("main-instance-id"), Value::Uuid(COMPONENT_ROOT)),
                        (Value::kw("main-instance-page"), Value::Uuid(LIB_PAGE)),
                    ]),
                )]),
            ),
        ])
    }

    #[test]
    fn absorb_copies_used_components_and_remaps_them() {
        let consumer = file(shape(INSTANCE, Some((COMPONENT, LIBRARY))));
        let absorbed = absorbed_value(FILE, &consumer, LIBRARY, &library(), 10);

        let components = absorbed
            .get_kw("components")
            .and_then(Value::as_map)
            .expect("components");
        let component = components
            .get(&Value::Uuid(COMPONENT))
            .expect("absorbed component");
        let main_page = component
            .get_kw("main-instance-page")
            .and_then(Value::as_uuid)
            .expect("main page");
        let main_page_name = absorbed
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(main_page)))
            .and_then(|page| page.get_kw("name"))
            .and_then(Value::as_str);
        assert_eq!(main_page_name, Some("Main components"));

        let instance = absorbed
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(PAGE)))
            .and_then(|page| page.get_kw("objects"))
            .and_then(Value::as_map)
            .and_then(|objects| objects.get(&Value::Uuid(INSTANCE)))
            .expect("instance");
        assert_eq!(
            instance.get_kw("component-file").and_then(Value::as_uuid),
            Some(FILE)
        );
    }

    #[test]
    fn absorb_is_idempotent() {
        let consumer = file(shape(INSTANCE, Some((COMPONENT, LIBRARY))));
        let first = absorbed_value(FILE, &consumer, LIBRARY, &library(), 10);
        let second = absorbed_value(FILE, &first, LIBRARY, &library(), 20);
        assert_eq!(first, second);
    }
}
