//! PostgreSQL adapter for `update-file` (M173).
//!
//! `app.rpc.commands.files-update` runs inside one transaction: it locks the
//! file row, checks `revn`/`vern`, applies the changes to the latest main
//! blob, then writes `file_change`, `project`, `file` and `file_data` before
//! reading the rows the caller lagged behind. This adapter restates that
//! order; the command layer keeps the permission and feature checks.

use std::sync::Arc;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::files::{decode_file_blob, FileBlobStore, FileDataBackend};
use rpc::file_update::{FileUpdateInput, FileUpdateResult, FileUpdateStore, LaggedChange};
use sqlx::Row;
use transit::{Map, Value};
use uuid::Uuid;

/// `bfc/get-file` with `:lock-for-share? true`, restricted to the columns the
/// write needs. `FOR UPDATE OF f` keeps the lock on `file` even though the
/// `file_data` join is optional.
const SQL_LOCK_FILE: &str = "SELECT f.id, \
        COALESCE(f.revn, 0)::bigint AS revn, \
        COALESCE(f.vern, 0) AS vern, \
        f.version, \
        f.features, \
        f.project_id, \
        p.team_id, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        fd.metadata->>'storage-ref-id' AS storage_ref_id, \
        COALESCE(fd.metadata::text, '{}') AS metadata, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
   JOIN project AS p ON (p.id = f.project_id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL \
    FOR UPDATE OF f";

/// `db/update! :team {:features ...}` from the command's inheritance branch.
const SQL_UPDATE_TEAM_FEATURES: &str = "UPDATE team SET features = $2 WHERE id = $1";

/// `db/insert! :file-change`; `deleted_at` sits one hour ahead so the GC
/// can drop xlog rows after the window.
const SQL_INSERT_CHANGE: &str = "INSERT INTO file_change \
        (id, session_id, profile_id, created_at, updated_at, deleted_at, \
         file_id, revn, version, features, changes) \
 VALUES ($1, $2, $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0) + interval '1 hour', \
         $5, $6, $7, $8, $9)";

const SQL_TOUCH_PROJECT: &str = "UPDATE project \
   SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
 WHERE id = $1";

/// `bfc/update-file!` writes the same row fields `file->params` keeps.
const SQL_UPDATE_FILE: &str = "UPDATE file \
   SET revn = $2, \
       features = $3, \
       version = COALESCE($4, version), \
       modified_at = to_timestamp($5::bigint::double precision / 1000.0), \
       has_media_trimmed = false \
 WHERE id = $1";

/// `fdata/upsert!` with `file-data-backend = "db"`.
const SQL_UPSERT_FILE_DATA: &str = "INSERT INTO file_data \
        (file_id, id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'db', $2::jsonb, $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0)) \
 ON CONFLICT (file_id, id) DO UPDATE \
    SET backend = EXCLUDED.backend, \
        metadata = EXCLUDED.metadata, \
        data = EXCLUDED.data, \
        deleted_at = NULL, \
        modified_at = EXCLUDED.modified_at";

/// `sql:lagged-changes` of `files-update`.
const SQL_LAGGED_CHANGES: &str = "SELECT s.id, s.revn, s.file_id, s.session_id, s.changes \
   FROM file_change AS s \
  WHERE s.file_id = $1 \
    AND s.revn > $2 \
  ORDER BY s.created_at ASC";

/// The PostgreSQL `FileUpdateStore`.
#[derive(Clone)]
pub struct PgFileUpdateStore {
    database: Database,
    blob_store: Option<Arc<dyn FileBlobStore>>,
}

impl PgFileUpdateStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self {
            database,
            blob_store: None,
        }
    }

    /// Inject the object store used by `storage`-backed file data.
    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
        self
    }
}

/// The columns the locked row must keep.
struct LockedFile {
    revn: i64,
    vern: i32,
    version: Option<i32>,
    features: Vec<String>,
    project_id: Uuid,
    team_id: Uuid,
    backend: FileDataBackend,
    storage_ref_id: Option<String>,
    metadata: String,
    data: Option<Vec<u8>>,
}

#[async_trait]
impl FileUpdateStore for PgFileUpdateStore {
    async fn write_update(&self, input: FileUpdateInput) -> Result<FileUpdateResult, Cause> {
        let mut tx = self.database.begin().await?;
        let locked = lock_file(&mut tx, input.file_id).await?;
        check_versions(&locked, &input)?;

        if let Some(features) = &input.team_features {
            sqlx::query(SQL_UPDATE_TEAM_FEATURES)
                .bind(locked.team_id)
                .bind(features)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }

        let blob = build_blob(self.blob_store.as_deref(), &locked, &input).await?;
        let revn = locked.revn.saturating_add(1);
        persist(&mut tx, &locked, &input, revn, &blob).await?;

        let lagged = read_lagged(&mut tx, input.file_id, input.incoming_revn).await?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(FileUpdateResult {
            revn: locked.revn,
            lagged,
        })
    }
}

/// Lock the file row and read the fields the write needs.
async fn lock_file(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
) -> Result<LockedFile, Cause> {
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
        vern: row.try_get("vern").map_err(db::map_sqlx)?,
        version: row.try_get("version").map_err(db::map_sqlx)?,
        features: row
            .try_get::<Option<Vec<String>>, _>("features")
            .map_err(db::map_sqlx)?
            .unwrap_or_default(),
        project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
        team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
        backend: FileDataBackend::parse(&backend)?,
        storage_ref_id: row.try_get("storage_ref_id").map_err(db::map_sqlx)?,
        metadata: row.try_get("metadata").map_err(db::map_sqlx)?,
        data: row.try_get("data").map_err(db::map_sqlx)?,
    })
}

/// The command checks these before the transaction; repeat them under the
/// row lock so concurrent clients cannot slip a revision in.
fn check_versions(locked: &LockedFile, input: &FileUpdateInput) -> Result<(), Cause> {
    if locked.vern != input.expected_vern {
        return Err(conflict(
            "vern-conflict",
            "A different version has been restored for the file.",
            input.incoming_revn,
            locked.revn,
        ));
    }
    if input.incoming_revn > locked.revn {
        return Err(conflict(
            "revn-conflict",
            "The incoming revision number is greater that stored version.",
            input.incoming_revn,
            locked.revn,
        ));
    }
    Ok(())
}

/// Decode the main blob, apply the changes, and encode the v4 replacement.
async fn build_blob(
    blob_store: Option<&dyn FileBlobStore>,
    locked: &LockedFile,
    input: &FileUpdateInput,
) -> Result<Vec<u8>, Cause> {
    let data = decode_file_blob(
        locked.backend,
        locked.data.as_deref(),
        locked.storage_ref_id.as_deref(),
        blob_store,
    )
    .await?;
    let Value::Map(mut map) = data else {
        return Err(internal(
            "file-data-decode-failed",
            Some("the stored file data is not a map"),
        ));
    };
    map.insert(Value::kw("id"), Value::Uuid(input.file_id));
    let mut data = Value::Map(map);
    changes::process_changes_at(&mut data, &input.changes, input.timestamp_ms)?;
    fdata::encode(&without_nils(data), &fdata::Limits::default()).map_err(|error| {
        internal(
            "file-data-encode-failed",
            Some(&format!("the file data could not be encoded: {error}")),
        )
    })
}

/// `file_change` → project timestamp → `file` → `file_data`, the order
/// `update-file*` and `persist-file!` use.
async fn persist(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    locked: &LockedFile,
    input: &FileUpdateInput,
    revn: i64,
    blob: &[u8],
) -> Result<(), Cause> {
    let changes_blob = fdata::encode(
        &Value::List(input.changes.clone()),
        &fdata::Limits::default(),
    )
    .map_err(|error| {
        internal(
            "file-change-encode-failed",
            Some(&format!("the change log could not be encoded: {error}")),
        )
    })?;
    sqlx::query(SQL_INSERT_CHANGE)
        .bind(Uuid::new_v4())
        .bind(input.session_id)
        .bind(input.profile_id)
        .bind(input.timestamp_ms)
        .bind(input.file_id)
        .bind(revn)
        .bind(locked.version)
        .bind(&locked.features)
        .bind(&changes_blob)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    sqlx::query(SQL_TOUCH_PROJECT)
        .bind(locked.project_id)
        .bind(input.timestamp_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    sqlx::query(SQL_UPDATE_FILE)
        .bind(input.file_id)
        .bind(revn)
        .bind(&input.features)
        .bind(locked.version)
        .bind(input.timestamp_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    sqlx::query(SQL_UPSERT_FILE_DATA)
        .bind(input.file_id)
        .bind(metadata_without_storage_ref(&locked.metadata))
        .bind(blob)
        .bind(input.timestamp_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    Ok(())
}

/// `sql:lagged-changes` plus `blob/decode`. A null `changes` column is
/// dropped, like the reference `filter :changes`.
async fn read_lagged(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    revn: i64,
) -> Result<Vec<LaggedChange>, Cause> {
    let rows = sqlx::query(SQL_LAGGED_CHANGES)
        .bind(file_id)
        .bind(revn)
        .fetch_all(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    let mut lagged = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(blob) = row
            .try_get::<Option<Vec<u8>>, _>("changes")
            .map_err(db::map_sqlx)?
        else {
            continue;
        };
        let changes = fdata::decode(&blob, &fdata::Limits::default()).map_err(|error| {
            internal(
                "file-change-decode-failed",
                Some(&format!("a change log could not be decoded: {error}")),
            )
        })?;
        lagged.push(LaggedChange {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            revn: row.try_get("revn").map_err(db::map_sqlx)?,
            file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
            session_id: row.try_get("session_id").map_err(db::map_sqlx)?,
            changes,
        });
    }
    Ok(lagged)
}

/// `d/without-nils` is shallow: only top-level map keys with `nil` values
/// are removed.
fn without_nils(value: Value) -> Value {
    match value {
        Value::Map(map) => Value::Map(
            map.into_entries()
                .into_iter()
                .filter(|(_, value)| !value.is_nil())
                .collect::<Map>(),
        ),
        other => other,
    }
}

/// `(dissoc metadata :storage-ref-id)` for the `db` backend.
fn metadata_without_storage_ref(raw: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return "{}".to_owned();
    };
    if let serde_json::Value::Object(map) = &mut value {
        map.remove("storage-ref-id");
        value.to_string()
    } else {
        "{}".to_owned()
    }
}

fn conflict(code: &str, hint: &str, incoming: i64, stored: i64) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw(code)),
        (Value::kw("hint"), Value::str(hint)),
        (
            Value::kw("context"),
            Value::map([
                (Value::kw("incoming-revn"), Value::Integer(incoming)),
                (Value::kw("stored-revn"), Value::Integer(stored)),
            ]),
        ),
    ]))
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

    #[test]
    fn without_nils_drops_only_top_level_nil_keys() {
        let value = Value::map([
            (Value::kw("keep"), Value::Integer(1)),
            (Value::kw("drop"), Value::Nil),
            (
                Value::kw("nested"),
                Value::map([(Value::kw("inner"), Value::Nil)]),
            ),
        ]);
        let Value::Map(map) = without_nils(value) else {
            panic!("map");
        };
        assert!(map.get_kw("keep").is_some());
        assert!(map.get_kw("drop").is_none());
        // The reference only removes top-level keys, so nested nils stay.
        let Some(Value::Map(nested)) = map.get_kw("nested") else {
            panic!("nested map");
        };
        assert!(nested.get_kw("inner").is_some());
    }

    #[test]
    fn metadata_keeps_generated_by_and_drops_the_storage_ref() {
        let raw = r#"{"generated-by":"penpot","storage-ref-id":"abc"}"#;
        let parsed: serde_json::Value =
            serde_json::from_str(&metadata_without_storage_ref(raw)).expect("json");
        assert_eq!(parsed["generated-by"], "penpot");
        assert!(parsed.get("storage-ref-id").is_none());
    }

    #[test]
    fn malformed_metadata_becomes_an_empty_object() {
        assert_eq!(metadata_without_storage_ref("not json"), "{}");
        assert_eq!(metadata_without_storage_ref("[1,2]"), "{}");
    }
}
