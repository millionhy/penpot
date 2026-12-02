//! PostgreSQL adapter for `update-file` (M173).
//!
//! `app.rpc.commands.files-update` runs inside one transaction: it locks the
//! file row, checks `revn`/`vern`, applies the changes to the latest main
//! blob, then writes `file_change`, `project`, `file` and `file_data` before
//! reading the rows the caller lagged behind. This adapter restates that
//! order; the command layer keeps the permission and feature checks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::files::{decode_file_blob, FileBlobStore, FileDataBackend};
use rpc::file_migrations;
use rpc::file_update::{
    auto_snapshot_label, libraries_required, AutoSnapshotPolicy, FileDataWriter, FileUpdateInput,
    FileUpdateResult, FileUpdateStore, LaggedChange,
};
use rpc::file_validation::{self, Libraries};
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
        COALESCE((SELECT array_agg(fm.name ORDER BY fm.created_at) \
                    FROM file_migration AS fm \
                   WHERE fm.file_id = f.id), '{}'::text[]) AS migrations, \
        f.project_id, \
        (extract(epoch FROM f.modified_at) * 1000)::bigint AS modified_at_ms, \
        p.team_id, \
        (SELECT jsonb_build_object( \
                    'type', COALESCE(op.props->'~:subscription'->>'~:type', 'professional'), \
                    'status', CASE COALESCE(op.props->'~:subscription'->>'~:type', 'professional') \
                                WHEN 'professional' THEN 'active' \
                                ELSE COALESCE(op.props->'~:subscription'->>'~:status', 'incomplete') \
                              END) \
           FROM team_profile_rel AS tpr \
           JOIN profile AS op ON (op.id = tpr.profile_id) \
          WHERE tpr.team_id = p.team_id \
            AND tpr.is_owner IS true \
          LIMIT 1)::text AS subscription, \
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

/// `bfc/get-resolved-file-libraries`, without the columns the validation pass
/// does not read. The recursive arm follows indirect libraries; every row is
/// returned once and deleted libraries are skipped.
const SQL_LIBRARY_FILES: &str = "WITH RECURSIVE libs AS ( \
        SELECT fl.id \
          FROM file AS fl \
          JOIN file_library_rel AS flr ON (flr.library_file_id = fl.id) \
         WHERE flr.file_id = $1 \
        UNION \
        SELECT fl.id \
          FROM file AS fl \
          JOIN file_library_rel AS flr ON (flr.library_file_id = fl.id) \
          JOIN libs AS l ON (flr.file_id = l.id) \
    ) \
    SELECT f.id, \
           COALESCE(fd.backend, 'legacy-db') AS backend, \
           fd.metadata->>'storage-ref-id' AS storage_ref_id, \
           CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
                THEN f.data ELSE fd.data END AS data \
      FROM file AS f \
      LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
     WHERE f.id IN (SELECT id FROM libs) \
       AND f.deleted_at IS NULL";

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

/// `fmigr/upsert-migrations!` inside the update transaction.
const SQL_INSERT_MIGRATIONS: &str = "INSERT INTO file_migration (file_id, name) \
 SELECT $1, unnest($2::text[]) \
 ON CONFLICT DO NOTHING";

/// `fdata/upsert!` with `file-data-backend = "db"`.
pub(crate) const SQL_UPSERT_FILE_DATA: &str = "INSERT INTO file_data \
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

/// `fdata/upsert!` with `file-data-backend = "storage"`.
pub(crate) const SQL_UPSERT_STORAGE_FILE_DATA: &str = "INSERT INTO file_data \
        (file_id, id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'storage', $2::jsonb, NULL, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0)) \
 ON CONFLICT (file_id, id) DO UPDATE \
    SET backend = EXCLUDED.backend, \
        metadata = EXCLUDED.metadata, \
        data = NULL, \
        deleted_at = NULL, \
        modified_at = EXCLUDED.modified_at";

/// `sql:lagged-changes` of `files-update`.
const SQL_LAGGED_CHANGES: &str = "SELECT s.id, s.revn, s.file_id, s.session_id, s.changes \
   FROM file_change AS s \
  WHERE s.file_id = $1 \
    AND s.revn > $2 \
  ORDER BY s.created_at ASC";

/// `fsnap/create!` first insert for an automatic snapshot.
const SQL_INSERT_AUTO_SNAPSHOT: &str = "INSERT INTO file_change \
        (id, file_id, revn, version, label, created_by, profile_id, session_id, \
         features, migrations, created_at, updated_at, deleted_at) \
 VALUES ($1, $2, $3, $4, $5, 'system', $6, $7, $8, $9, \
         to_timestamp($10::bigint::double precision / 1000.0), \
         to_timestamp($10::bigint::double precision / 1000.0), \
         to_timestamp($11::bigint::double precision / 1000.0))";

/// `fdata/upsert!` for the snapshot's `db` row.
const SQL_INSERT_AUTO_SNAPSHOT_DATA: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, metadata, data, created_at, modified_at, \
         deleted_at) \
 VALUES ($1, $2, 'snapshot', 'db', '{}'::jsonb, $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($5::bigint::double precision / 1000.0))";

/// `sql:get-missing-media-references`: ids that belong to another file.
const SQL_MEDIA_FROM_OTHER_FILES: &str = "SELECT id, file_id, is_local, name, width, \
        height, mtype, media_id, thumbnail_id \
   FROM file_media_object \
  WHERE id = ANY($1) \
    AND file_id <> $2";

/// `db/insert! :file-media-object` for the copied row.
const SQL_CLONE_MEDIA_REF: &str = "INSERT INTO file_media_object \
        (id, file_id, is_local, name, media_id, thumbnail_id, width, height, mtype) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";

/// Automatic snapshot settings captured from the server config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoSnapshotSettings {
    pub policy: AutoSnapshotPolicy,
    /// Global fallback for `ldel/get-deletion-delay`.
    pub deletion_delay_ms: i64,
}

use rpc::logical_deletion::{deletion_delay_ms as snapshot_deletion_delay_ms, TeamSubscription};

/// The PostgreSQL `FileUpdateStore`.
#[derive(Clone)]
pub struct PgFileUpdateStore {
    database: Database,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    snapshots: Option<AutoSnapshotSettings>,
    file_data_backend: FileDataBackend,
    file_data_writer: Option<Arc<dyn FileDataWriter>>,
}

impl PgFileUpdateStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self {
            database,
            blob_store: None,
            snapshots: None,
            file_data_backend: FileDataBackend::Db,
            file_data_writer: None,
        }
    }

    /// Inject the object store used by `storage`-backed file data.
    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
        self
    }

    /// Enable `:auto-file-snapshot`.
    #[must_use]
    pub fn with_auto_snapshot(mut self, settings: AutoSnapshotSettings) -> Self {
        self.snapshots = Some(settings);
        self
    }

    /// Select where the main blob lands. `storage` needs a writer.
    #[must_use]
    pub fn with_file_data_backend(
        mut self,
        backend: FileDataBackend,
        writer: Option<Arc<dyn FileDataWriter>>,
    ) -> Self {
        self.file_data_backend = backend;
        self.file_data_writer = writer;
        self
    }
}

/// The columns the locked row must keep.
struct LockedFile {
    revn: i64,
    vern: i32,
    version: Option<i32>,
    /// Stored feature set. Writes persist the freshly computed
    /// [`FileUpdateInput::features`], which already unions this set.
    #[allow(dead_code)]
    features: Vec<String>,
    migrations: Vec<String>,
    project_id: Uuid,
    team_id: Uuid,
    modified_at_ms: Option<i64>,
    subscription: Option<TeamSubscription>,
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

        let take_snapshot = self.snapshots.is_some_and(|settings| {
            settings
                .policy
                .should_snapshot(locked.revn, locked.modified_at_ms, input.timestamp_ms)
        });
        // `update-file-data!` always resolves the libraries before the
        // migration pass; validation reads the same map.
        let migration =
            file_migrations::need_migration(locked.version.map(i64::from), &locked.migrations);
        let libraries = if libraries_required(input.validation, migration) {
            load_libraries(&mut tx, input.file_id, self.blob_store.as_deref()).await?
        } else {
            Libraries::new()
        };
        let built = build_data(
            self.blob_store.as_deref(),
            &locked,
            &input,
            take_snapshot,
            &libraries,
        )
        .await?;
        if let (Some(settings), Some(snapshot)) = (self.snapshots, built.snapshot.as_deref()) {
            let delay = snapshot_deletion_delay_ms(
                settings.deletion_delay_ms,
                locked.subscription.as_ref(),
            );
            insert_auto_snapshot(
                &mut tx,
                &locked,
                &input,
                snapshot,
                delay,
                built.version,
                &built.migrations,
                &built.features,
            )
            .await?;
        }
        let mut data = built.updated;
        repair_media_refs(&mut tx, &mut data, &input).await?;
        let blob = encode_data(&without_nils(data), "file-data-encode-failed")?;
        let write = match self.file_data_backend {
            FileDataBackend::Storage => {
                let Some(writer) = self.file_data_writer.as_ref() else {
                    return Err(internal(
                        "file-data-storage-unsupported",
                        Some("storage-backed file data is not configured"),
                    ));
                };
                let object_id = writer
                    .put_file_data(input.file_id, blob)
                    .await
                    .map_err(|error| internal("file-data-storage-write-failed", Some(&error)))?;
                FileDataWrite::Storage(object_id)
            }
            // `legacy-db` writes go to `file_data` too; the read path still
            // understands the old `file.data` layout.
            FileDataBackend::LegacyDb | FileDataBackend::Db => FileDataWrite::Db(blob),
        };
        let revn = locked.revn.saturating_add(1);
        persist(
            &mut tx,
            &locked,
            &input,
            revn,
            &write,
            built.version,
            &built.migrations,
            &built.features,
        )
        .await?;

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
        migrations: row
            .try_get::<Option<Vec<String>>, _>("migrations")
            .map_err(db::map_sqlx)?
            .unwrap_or_default(),
        project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
        team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
        modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
        subscription: row
            .try_get::<Option<String>, _>("subscription")
            .map_err(db::map_sqlx)?
            .as_deref()
            .and_then(TeamSubscription::parse),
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

/// The pre-change blob saved as a snapshot, when asked, and the updated data.
struct BuiltData {
    snapshot: Option<Vec<u8>>,
    updated: Value,
    /// `file.version` after the migration pass.
    version: Option<i32>,
    /// `file_migration` rows after the migration pass.
    migrations: Vec<String>,
    /// `file.features` after the migration pass.
    features: Vec<String>,
}

/// Decode the main blob, migrate it, and apply the changes.
async fn build_data(
    blob_store: Option<&dyn FileBlobStore>,
    locked: &LockedFile,
    input: &FileUpdateInput,
    take_snapshot: bool,
    libraries: &Libraries,
) -> Result<BuiltData, Cause> {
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

    // `update-file-data!` migrates before it snapshots and before it applies
    // the incoming changes, so a snapshot holds the migrated pre-change data.
    let mut version = locked.version;
    let mut migrations = locked.migrations.clone();
    let mut features = input.features.clone();
    let declared = locked.version.map(i64::from);
    if file_migrations::need_migration(declared, &locked.migrations) {
        let outcome = file_migrations::migrate_file_with_libraries(
            declared,
            &locked.migrations,
            input.file_id,
            &mut data,
            libraries,
        )?;
        version = Some(i32::try_from(outcome.version).map_err(|_| {
            internal(
                "file-migration-version-invalid",
                Some("the migration version does not fit the file column"),
            )
        })?);
        migrations = outcome.migrations;
        for feature in outcome.features {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }

    check_change_schema(input)?;
    let snapshot = if take_snapshot {
        Some(encode_data(&data, "file-snapshot-encode-failed")?)
    } else {
        None
    };
    changes::process_changes_at(&mut data, &input.changes, input.timestamp_ms)?;
    if input.validation.strict || input.validation.soft {
        let errors = file_validation::validate_affected_with_libraries(
            input.file_id,
            &features,
            &data,
            libraries,
            &input.changes,
        );
        if !errors.is_empty() {
            if input.validation.strict {
                return Err(file_validation::referential_integrity(
                    input.file_id,
                    errors,
                ));
            }
            tracing::error!(
                file_id = %input.file_id,
                errors = errors.len(),
                "update-file referential integrity validation failed"
            );
        }
    }
    if input.validation.schema_strict || input.validation.schema_soft {
        let errors = rpc::file_schema::validate_file_data(&data);
        if !errors.is_empty() {
            if input.validation.schema_strict {
                return Err(rpc::file_schema::schema_invalid(input.file_id, errors));
            }
            tracing::error!(
                file_id = %input.file_id,
                errors = errors.len(),
                "update-file schema validation failed"
            );
        }
    }
    Ok(BuiltData {
        snapshot,
        updated: data,
        version,
        migrations,
        features,
    })
}

/// The reference `process-changes` always verifies the incoming schema.
/// `skip-validate` opts out for repair flows and `soft-file-schema-validation`
/// downgrades a failure to a log line.
fn check_change_schema(input: &FileUpdateInput) -> Result<(), Cause> {
    if input.validation.skip_changes {
        return Ok(());
    }
    if let Err(cause) = changes::check_changes(&input.changes) {
        if input.validation.schema_soft && !input.validation.schema_strict {
            tracing::error!(
                file_id = %input.file_id,
                cause = ?cause,
                "update-file change schema validation failed"
            );
            return Ok(());
        }
        return Err(cause);
    }
    Ok(())
}

fn encode_data(value: &Value, code: &str) -> Result<Vec<u8>, Cause> {
    fdata::encode(value, &fdata::Limits::default()).map_err(|error| {
        internal(
            code,
            Some(&format!("the file data could not be encoded: {error}")),
        )
    })
}

/// Decode every library file linked to `file_id` (direct or indirect).
///
/// Mirrors `get-resolved-file-libraries`: the reference implementation hands
/// the validation pass a map from library file id to that file's decoded
/// `:data`. Libraries are not migrated here.
async fn load_libraries(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: Uuid,
    blob_store: Option<&dyn FileBlobStore>,
) -> Result<Libraries, Cause> {
    let rows = sqlx::query(SQL_LIBRARY_FILES)
        .bind(file_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    let mut libraries = Libraries::new();
    for row in rows {
        let id: Uuid = row.try_get("id").map_err(db::map_sqlx)?;
        if id == file_id {
            continue;
        }
        let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
        let storage_ref_id: Option<String> = row.try_get("storage_ref_id").map_err(db::map_sqlx)?;
        let data: Option<Vec<u8>> = row.try_get("data").map_err(db::map_sqlx)?;
        let decoded = decode_file_blob(
            FileDataBackend::parse(&backend)?,
            data.as_deref(),
            storage_ref_id.as_deref(),
            blob_store,
        )
        .await?;
        libraries.insert(id, decoded);
    }
    Ok(libraries)
}

/// `fsnap/create!` inside the update transaction, so the snapshot always
/// sees the pre-change data and the same clock as the change row.
async fn insert_auto_snapshot(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    locked: &LockedFile,
    input: &FileUpdateInput,
    data: &[u8],
    deletion_delay_ms: i64,
    version: Option<i32>,
    migrations: &[String],
    features: &[String],
) -> Result<(), Cause> {
    let id = Uuid::new_v4();
    let deleted_at_ms = input.timestamp_ms.saturating_add(deletion_delay_ms);
    sqlx::query(SQL_INSERT_AUTO_SNAPSHOT)
        .bind(id)
        .bind(input.file_id)
        .bind(locked.revn)
        .bind(version)
        .bind(auto_snapshot_label(locked.revn))
        .bind(input.profile_id)
        .bind(input.session_id)
        .bind(features)
        .bind(migrations)
        .bind(input.timestamp_ms)
        .bind(deleted_at_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    sqlx::query(SQL_INSERT_AUTO_SNAPSHOT_DATA)
        .bind(id)
        .bind(input.file_id)
        .bind(data)
        .bind(input.timestamp_ms)
        .bind(deleted_at_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    Ok(())
}

/// `bfc/update-media-references!`: copy rows owned by other files and
/// rewrite the shapes added by this change set.
async fn repair_media_refs(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    data: &mut Value,
    input: &FileUpdateInput,
) -> Result<(), Cause> {
    let refs = changes::media_refs::collect_added_media_refs(&input.changes);
    if refs.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = refs
        .iter()
        .map(|entry| entry.media_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let rows = sqlx::query(SQL_MEDIA_FROM_OTHER_FILES)
        .bind(&ids)
        .bind(input.file_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    if rows.is_empty() {
        return Ok(());
    }

    let mut lookup = BTreeMap::new();
    for row in rows {
        let old_id: Uuid = row.try_get("id").map_err(db::map_sqlx)?;
        let new_id = Uuid::new_v4();
        sqlx::query(SQL_CLONE_MEDIA_REF)
            .bind(new_id)
            .bind(input.file_id)
            .bind(row.try_get::<bool, _>("is_local").map_err(db::map_sqlx)?)
            .bind(
                row.try_get::<Option<String>, _>("name")
                    .map_err(db::map_sqlx)?,
            )
            .bind(row.try_get::<Uuid, _>("media_id").map_err(db::map_sqlx)?)
            .bind(
                row.try_get::<Option<Uuid>, _>("thumbnail_id")
                    .map_err(db::map_sqlx)?,
            )
            .bind(row.try_get::<i64, _>("width").map_err(db::map_sqlx)?)
            .bind(row.try_get::<i64, _>("height").map_err(db::map_sqlx)?)
            .bind(
                row.try_get::<Option<String>, _>("mtype")
                    .map_err(db::map_sqlx)?,
            )
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
        lookup.insert(old_id, new_id);
    }

    changes::media_refs::apply_media_refs(data, &refs, &lookup);
    Ok(())
}

/// `file_change` → project timestamp → `file` → `file_data`, the order
/// `update-file*` and `persist-file!` use.
async fn persist(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    locked: &LockedFile,
    input: &FileUpdateInput,
    revn: i64,
    write: &FileDataWrite,
    version: Option<i32>,
    migrations: &[String],
    features: &[String],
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
        .bind(version)
        .bind(features)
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
        .bind(features)
        .bind(version)
        .bind(input.timestamp_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    if !migrations.is_empty() {
        sqlx::query(SQL_INSERT_MIGRATIONS)
            .bind(input.file_id)
            .bind(migrations)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
    }
    match write {
        FileDataWrite::Db(blob) => {
            sqlx::query(SQL_UPSERT_FILE_DATA)
                .bind(input.file_id)
                .bind(metadata_without_storage_ref(&locked.metadata))
                .bind(blob)
                .bind(input.timestamp_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        FileDataWrite::Storage(object_id) => {
            sqlx::query(SQL_UPSERT_STORAGE_FILE_DATA)
                .bind(input.file_id)
                .bind(metadata_with_storage_ref(&locked.metadata, *object_id))
                .bind(input.timestamp_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
    }
    Ok(())
}

/// Where the freshly encoded main blob is written.
enum FileDataWrite {
    Db(Vec<u8>),
    Storage(Uuid),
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
pub(crate) fn metadata_without_storage_ref(raw: &str) -> String {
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

/// `(assoc metadata :storage-ref-id id)` for the `storage` backend.
pub(crate) fn metadata_with_storage_ref(raw: &str, id: Uuid) -> String {
    let mut value = serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
    if let serde_json::Value::Object(map) = &mut value {
        map.insert(
            "storage-ref-id".to_owned(),
            serde_json::Value::String(id.to_string()),
        );
    }
    value.to_string()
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
    use rpc::commands::file_create::{AVAILABLE_MIGRATIONS, FILE_VERSION};
    use rpc::logical_deletion::DAY_MS;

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

    #[test]
    fn storage_metadata_replaces_the_reference() {
        let id = Uuid::from_u128(0xabc);
        let raw = r#"{"generated-by":"penpot","storage-ref-id":"old"}"#;
        let parsed: serde_json::Value =
            serde_json::from_str(&metadata_with_storage_ref(raw, id)).expect("json");
        assert_eq!(parsed["generated-by"], "penpot");
        assert_eq!(parsed["storage-ref-id"], id.to_string());
        assert_eq!(
            metadata_with_storage_ref("not json", id),
            format!(r#"{{"storage-ref-id":"{id}"}}"#)
        );
    }

    #[test]
    fn subscription_sets_the_snapshot_retention_window() {
        let global = 7 * DAY_MS;
        let sub = |kind: &str, status: &str| TeamSubscription {
            kind: kind.to_owned(),
            status: status.to_owned(),
        };

        assert_eq!(snapshot_deletion_delay_ms(global, None), global);
        assert_eq!(
            snapshot_deletion_delay_ms(global, Some(&sub("unlimited", "active"))),
            30 * DAY_MS
        );
        assert_eq!(
            snapshot_deletion_delay_ms(global, Some(&sub("enterprise", "active"))),
            90 * DAY_MS
        );
        assert_eq!(
            snapshot_deletion_delay_ms(global, Some(&sub("nitrate", "active"))),
            90 * DAY_MS
        );
        assert_eq!(
            snapshot_deletion_delay_ms(global, Some(&sub("unlimited", "canceled"))),
            global
        );
        assert_eq!(
            snapshot_deletion_delay_ms(global, Some(&sub("professional", "active"))),
            global
        );
    }

    #[test]
    fn subscription_json_requires_both_fields() {
        let raw = r#"{"type":"unlimited","status":"active"}"#;
        assert_eq!(
            TeamSubscription::parse(raw),
            Some(TeamSubscription {
                kind: "unlimited".to_owned(),
                status: "active".to_owned(),
            })
        );
        assert!(TeamSubscription::parse(r#"{"type":"unlimited"}"#).is_none());
        assert!(TeamSubscription::parse(r#"{"status":"active"}"#).is_none());
        assert!(TeamSubscription::parse("not json").is_none());
    }

    fn locked_file(data: Value) -> LockedFile {
        LockedFile {
            revn: 10,
            vern: 0,
            version: Some(i32::try_from(FILE_VERSION).expect("fits")),
            features: vec!["fdata/pointer-map".to_owned()],
            migrations: AVAILABLE_MIGRATIONS
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            project_id: Uuid::nil(),
            team_id: Uuid::nil(),
            modified_at_ms: Some(1_000),
            subscription: None,
            backend: FileDataBackend::Db,
            storage_ref_id: None,
            metadata: "{}".to_owned(),
            data: Some(fdata::encode(&data, &fdata::Limits::default()).expect("encode")),
        }
    }

    fn update_input() -> FileUpdateInput {
        FileUpdateInput {
            file_id: Uuid::nil(),
            profile_id: Uuid::nil(),
            session_id: Uuid::nil(),
            incoming_revn: 10,
            expected_vern: 0,
            features: Vec::new(),
            team_features: None,
            changes: vec![Value::map([
                (Value::kw("type"), Value::kw("set-base-font-size")),
                (Value::kw("base-font-size"), Value::str("18px")),
            ])],
            timestamp_ms: 2_000,
            validation: rpc::file_update::ValidationMode::default(),
        }
    }

    #[tokio::test]
    async fn snapshot_blob_holds_the_pre_change_data() {
        let locked = locked_file(Value::map([(
            Value::kw("options"),
            Value::map([(Value::kw("base-font-size"), Value::str("16px"))]),
        )]));
        let built = build_data(None, &locked, &update_input(), true, &Libraries::new())
            .await
            .expect("build");

        let snapshot = fdata::decode(
            built.snapshot.as_deref().expect("snapshot"),
            &fdata::Limits::default(),
        )
        .expect("decode snapshot");
        assert_eq!(
            snapshot
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size"))
                .and_then(Value::as_str),
            Some("16px")
        );

        let encoded = encode_data(&without_nils(built.updated), "test").expect("encode");
        let updated = fdata::decode(&encoded, &fdata::Limits::default()).expect("decode");
        assert_eq!(
            updated
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size"))
                .and_then(Value::as_str),
            Some("18px")
        );
    }

    #[tokio::test]
    async fn no_snapshot_blob_when_the_policy_declines() {
        let locked = locked_file(Value::map([(
            Value::kw("options"),
            Value::Map(transit::Map::new()),
        )]));
        let built = build_data(None, &locked, &update_input(), false, &Libraries::new())
            .await
            .expect("build");
        assert!(built.snapshot.is_none());
    }

    #[tokio::test]
    async fn change_schema_is_rejected_by_default() {
        let locked = locked_file(Value::map([]));
        let mut input = update_input();
        input.changes = vec![Value::map([(Value::kw("type"), Value::kw("del-page"))])];
        let Err(cause) = build_data(None, &locked, &input, false, &Libraries::new()).await else {
            panic!("schema error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("change 0: del-page has no :id"), "{text}");

        let mut input = update_input();
        input.changes = vec![Value::map([
            (Value::kw("type"), Value::kw("add-obj")),
            (Value::kw("id"), Value::Uuid(Uuid::nil())),
            (Value::kw("frame-id"), Value::Uuid(Uuid::nil())),
            (
                Value::kw("obj"),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("name"), Value::str("Rect")),
                    (Value::kw("x"), Value::Double(0.0)),
                    (Value::kw("y"), Value::Double(0.0)),
                    (Value::kw("width"), Value::Double(10.0)),
                    (Value::kw("height"), Value::Double(10.0)),
                ]),
            ),
        ])];
        let Err(cause) = build_data(None, &locked, &input, false, &Libraries::new()).await else {
            panic!("shape schema error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("has no :selrect"), "{text}");
    }

    #[tokio::test]
    async fn soft_schema_validation_keeps_applying_changes() {
        let locked = locked_file(Value::map([(
            Value::kw("options"),
            Value::Map(transit::Map::new()),
        )]));
        let mut input = update_input();
        input.changes = vec![Value::map([
            (Value::kw("type"), Value::kw("set-base-font-size")),
            (Value::kw("base-font-size"), Value::Integer(18)),
        ])];
        input.validation = rpc::file_update::ValidationMode {
            schema_soft: true,
            ..rpc::file_update::ValidationMode::default()
        };
        let built = build_data(None, &locked, &input, false, &Libraries::new())
            .await
            .expect("soft validation keeps going");
        assert_eq!(
            built
                .updated
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size")),
            Some(&Value::Integer(18))
        );
    }

    #[tokio::test]
    async fn skip_changes_bypasses_the_schema_check() {
        let locked = locked_file(Value::map([(
            Value::kw("options"),
            Value::Map(transit::Map::new()),
        )]));
        let mut input = update_input();
        input.changes = vec![Value::map([
            (Value::kw("type"), Value::kw("set-base-font-size")),
            (Value::kw("base-font-size"), Value::Integer(18)),
        ])];
        input.validation = rpc::file_update::ValidationMode {
            skip_changes: true,
            ..rpc::file_update::ValidationMode::default()
        };
        let built = build_data(None, &locked, &input, false, &Libraries::new())
            .await
            .expect("skip-validate keeps going");
        assert_eq!(
            built
                .updated
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size")),
            Some(&Value::Integer(18))
        );
    }

    #[tokio::test]
    async fn migrations_land_before_the_snapshot_and_the_changes() {
        let mut locked = locked_file(Value::map([
            (
                Value::kw("options"),
                Value::map([(Value::kw("base-font-size"), Value::str("16px"))]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::nil()),
                    Value::map([(
                        Value::kw("objects"),
                        Value::Map(Map::from_iter([(
                            Value::Uuid(Uuid::from_u128(3)),
                            Value::map([
                                (Value::kw("type"), Value::kw("path")),
                                (
                                    Value::kw("strokes"),
                                    Value::List(vec![Value::map([(
                                        Value::kw("stroke-per-side"),
                                        Value::Bool(true),
                                    )])]),
                                ),
                            ]),
                        )])),
                    )]),
                )]),
            ),
        ]));
        locked.version = Some(66);
        locked.migrations = AVAILABLE_MIGRATIONS
            .iter()
            .filter(|name| {
                !matches!(
                    **name,
                    "0030-remove-stroke-per-side-attr" | "0021-fix-shape-svg-attrs"
                )
            })
            .map(|name| (*name).to_owned())
            .collect();

        let mut input = update_input();
        input.features = vec!["fdata/pointer-map".to_owned()];
        let built = build_data(None, &locked, &input, true, &Libraries::new())
            .await
            .expect("build");
        assert_eq!(
            built.version,
            Some(i32::try_from(FILE_VERSION).expect("fits"))
        );
        assert_eq!(built.migrations.len(), AVAILABLE_MIGRATIONS.len());
        assert_eq!(
            built.features,
            vec![
                "fdata/pointer-map".to_owned(),
                "fdata/shape-data-type".to_owned()
            ]
        );

        let snapshot = fdata::decode(
            built.snapshot.as_deref().expect("snapshot"),
            &fdata::Limits::default(),
        )
        .expect("decode snapshot");
        assert_eq!(
            snapshot
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size"))
                .and_then(Value::as_str),
            Some("16px")
        );
        let stroke = snapshot
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(3))))
            .and_then(|shape| shape.get_kw("strokes"))
            .and_then(|strokes| match strokes {
                Value::List(items) => items.first().cloned(),
                _ => None,
            })
            .expect("stroke");
        assert!(stroke.get_kw("stroke-per-side").is_none());

        let encoded = encode_data(&without_nils(built.updated), "test").expect("encode");
        let updated = fdata::decode(&encoded, &fdata::Limits::default()).expect("decode");
        assert_eq!(
            updated
                .get_kw("options")
                .and_then(|options| options.get_kw("base-font-size"))
                .and_then(Value::as_str),
            Some("18px")
        );
    }

    #[tokio::test]
    async fn current_files_skip_the_migration_pass() {
        let locked = locked_file(Value::Map(transit::Map::new()));
        let built = build_data(None, &locked, &update_input(), false, &Libraries::new())
            .await
            .expect("build");
        assert_eq!(built.version, locked.version);
        assert_eq!(built.migrations, locked.migrations);
    }
}
