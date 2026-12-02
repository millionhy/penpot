//! PostgreSQL adapter for the `import-binfile` transaction (M165).
//!
//! `app.binfile.v3/import-files*` runs one transaction per archive. This
//! adapter restates the write order: lock the project, insert each file and
//! its main `file_data` blob, insert the media / thumbnail rows, then link
//! libraries and touch the project. Like the reference import, it does not
//! add a `file_profile_rel` row: access comes from the project's team.
//!
//! The encoded blob is the v4 Fressian/zstd form `fdata::encode` writes, and
//! `file_data.metadata` keeps the `generated-by` / `referer` keys the export
//! wrote. `comment_thread_seqn` is left to its default of 0.

use async_trait::async_trait;
use binfile::{ImportWritePlan, SharedLibraryFile};
use db::Database;
use errors::Cause;
use rpc::commands::binfile::BinfileImportStore;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::files::SQL_FILE_PERMISSIONS;

/// `sql:get-team-features` of `create-file`.
const SQL_TEAM_FEATURES: &str = "SELECT features \
   FROM team \
  WHERE id = $1 \
    AND deleted_at IS NULL";

/// `sql:get-shared-files-for-team` with the project name joined in.
const SQL_SHARED_FILES: &str = "SELECT f.id, f.name, f.project_id, p.name AS project_name \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
  WHERE p.team_id = $1 \
    AND f.is_shared = true \
    AND f.deleted_at IS NULL \
    AND p.deleted_at IS NULL";

const SQL_LOCK_PROJECT: &str = "SELECT id \
   FROM project \
  WHERE id = $1 \
    AND deleted_at IS NULL \
    FOR UPDATE";

/// `save-file!` / `insert-file!`'s `:file` insert, without the legacy inline
/// `data` column. `revn`, `vern`, `version`, `is_shared`, `has_media_trimmed`
/// and `ignore_sync_until` come from the archive document.
const SQL_INSERT_FILE: &str = "INSERT INTO file \
        (id, project_id, name, revn, vern, version, is_shared, \
         has_media_trimmed, features, ignore_sync_until, created_at, \
         modified_at) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
         CASE WHEN $10::bigint IS NULL THEN NULL \
              ELSE to_timestamp($10::bigint::double precision / 1000.0) END, \
         to_timestamp($11::bigint::double precision / 1000.0), \
         to_timestamp($11::bigint::double precision / 1000.0))";

/// `fdata/upsert!` with the default `file-data-backend = "db"`.
const SQL_INSERT_FILE_DATA: &str = "INSERT INTO file_data \
        (file_id, id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'db', $2::jsonb, $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0))";

/// `fmigr/upsert-migrations!` for the ids the import pass recorded.
const SQL_INSERT_MIGRATIONS: &str = "INSERT INTO file_migration (file_id, name) \
 SELECT $1, unnest($2::text[]) \
    ON CONFLICT DO NOTHING";

/// `import-file`'s `:file-media-object` insert. New imports use fresh ids, so
/// a conflict can only mean a duplicate inside the archive; Clojure keeps the
/// first row in that case.
const SQL_INSERT_MEDIA: &str = "INSERT INTO file_media_object \
        (id, file_id, is_local, name, media_id, thumbnail_id, width, height, \
         mtype, created_at) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
         to_timestamp($10::bigint::double precision / 1000.0)) \
    ON CONFLICT DO NOTHING";

/// `import-file`'s `:file-tagged-object-thumbnail` insert.
const SQL_INSERT_THUMBNAIL: &str = "INSERT INTO file_tagged_object_thumbnail \
        (file_id, object_id, tag, media_id) \
 VALUES ($1, $2, $3, $4) \
    ON CONFLICT DO NOTHING";

const SQL_LINK_LIBRARY: &str = "INSERT INTO file_library_rel \
        (file_id, library_file_id) \
 VALUES ($1, $2) \
    ON CONFLICT DO NOTHING";

const SQL_UPSERT_LIBRARY_SYNC: &str = "INSERT INTO file_library_sync \
        (file_id, library_file_id, synced_at) \
 VALUES ($1, $2, to_timestamp($3::bigint::double precision / 1000.0)) \
    ON CONFLICT (file_id, library_file_id) \
  DO UPDATE SET synced_at = EXCLUDED.synced_at";

const SQL_TOUCH_PROJECT: &str = "UPDATE project \
   SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
 WHERE id = $1";

/// `team.features` and the import write transaction.
#[derive(Debug, Clone)]
pub struct PgBinfileImportStore {
    database: Database,
}

impl PgBinfileImportStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl BinfileImportStore for PgBinfileImportStore {
    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause> {
        let row = sqlx::query(SQL_TEAM_FEATURES)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(not_found("team not found"));
        };
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(features.unwrap_or_default())
    }

    async fn shared_files_by_slug(
        &self,
        team_id: Uuid,
        slug: &str,
    ) -> Result<Vec<SharedLibraryFile>, Cause> {
        let rows = sqlx::query(SQL_SHARED_FILES)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut files = Vec::new();
        for row in rows {
            let name: String = row.try_get("name").map_err(db::map_sqlx)?;
            if binfile::slugify_name(&name) != slug {
                continue;
            }
            files.push(SharedLibraryFile {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                name,
                project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
                project_name: row.try_get("project_name").map_err(db::map_sqlx)?,
            });
        }
        Ok(files)
    }

    async fn file_can_edit(&self, profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_FILE_PERMISSIONS)
            .bind(file_id)
            .bind(profile_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let count: i64 = row.try_get("row_count").map_err(db::map_sqlx)?;
        if count == 0 {
            return Ok(false);
        }
        row.try_get("can_edit").map_err(db::map_sqlx)
    }

    async fn write_import(
        &self,
        plan: &ImportWritePlan,
        _profile_id: Uuid,
        project_id: Uuid,
        timestamp_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let project = sqlx::query(SQL_LOCK_PROJECT)
            .bind(project_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if project.is_none() {
            return Err(not_found("project not found"));
        }

        for file in &plan.files {
            let data = encode_file_data(file)?;
            let metadata = metadata_json(file);
            let stored = &file.file;
            let version = stored.version.and_then(|value| i32::try_from(value).ok());
            sqlx::query(SQL_INSERT_FILE)
                .bind(stored.id)
                .bind(project_id)
                .bind(&stored.name)
                .bind(stored.revn)
                .bind(stored.vern.unwrap_or(0))
                .bind(version)
                .bind(stored.is_shared.unwrap_or(false))
                .bind(stored.has_media_trimmed.unwrap_or(false))
                .bind(&stored.features)
                .bind(stored.ignore_sync_until_ms)
                .bind(stored.created_at_ms)
                .execute(&mut *tx)
                .await
                .map_err(map_file_insert)?;
            sqlx::query(SQL_INSERT_FILE_DATA)
                .bind(stored.id)
                .bind(metadata)
                .bind(&data)
                .bind(stored.modified_at_ms)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
            if !stored.migrations.is_empty() {
                sqlx::query(SQL_INSERT_MIGRATIONS)
                    .bind(stored.id)
                    .bind(&stored.migrations)
                    .execute(&mut *tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
            for media in &file.media {
                sqlx::query(SQL_INSERT_MEDIA)
                    .bind(media.id)
                    .bind(media.file_id)
                    .bind(media.is_local)
                    .bind(&media.name)
                    .bind(media.media_id)
                    .bind(media.thumbnail_id)
                    .bind(media.width)
                    .bind(media.height)
                    .bind(&media.mtype)
                    .bind(media.created_at_ms)
                    .execute(&mut *tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
            for thumbnail in &file.thumbnails {
                sqlx::query(SQL_INSERT_THUMBNAIL)
                    .bind(thumbnail.file_id)
                    .bind(&thumbnail.object_id)
                    .bind(&thumbnail.tag)
                    .bind(thumbnail.media_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
        }

        for (file_id, library_id) in &plan.relations {
            sqlx::query(SQL_LINK_LIBRARY)
                .bind(file_id)
                .bind(library_id)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
            sqlx::query(SQL_UPSERT_LIBRARY_SYNC)
                .bind(file_id)
                .bind(library_id)
                .bind(timestamp_ms)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }

        sqlx::query(SQL_TOUCH_PROJECT)
            .bind(project_id)
            .bind(timestamp_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// `blob/encode` over the assembled `file.data`.
fn encode_file_data(file: &binfile::FileWritePlan) -> Result<Vec<u8>, Cause> {
    fdata::encode(&file.file.data, &fdata::Limits::default()).map_err(|error| {
        internal(
            "file-data-encode-failed",
            Some(&format!("the file data could not be encoded: {error}")),
        )
    })
}

/// `d/without-nils {:generated-by ... :referer ...}` as JSONB text.
fn metadata_json(file: &binfile::FileWritePlan) -> String {
    let mut metadata = serde_json::Map::new();
    if let Some(generated_by) = &file.file.generated_by {
        metadata.insert(
            "generated-by".to_owned(),
            serde_json::Value::String(generated_by.clone()),
        );
    }
    if let Some(referer) = &file.file.referer {
        metadata.insert(
            "referer".to_owned(),
            serde_json::Value::String(referer.clone()),
        );
    }
    serde_json::Value::Object(metadata).to_string()
}

/// Clojure maps a duplicate file id to `object-not-found` with the hint
/// "file already exists".
fn map_file_insert(error: sqlx::Error) -> Cause {
    if let sqlx::Error::Database(database) = &error {
        if database.code().as_deref() == Some("23505") {
            return not_found("file already exists");
        }
    }
    db::map_sqlx(error)
}

fn not_found(hint: &str) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str(hint)),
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
    use std::collections::BTreeMap;

    use binfile::{plan_import, plan_write};
    use transit::Value;

    use super::*;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const NEW_FILE: &str = "22222222-2222-2222-2222-222222222222";
    const PAGE: &str = "33333333-3333-3333-3333-333333333333";
    const MEDIA: &str = "44444444-4444-4444-4444-444444444444";

    fn uuid(text: &str) -> Uuid {
        Uuid::parse_str(text).expect("uuid")
    }

    fn sample() -> ImportWritePlan {
        let mut entries = BTreeMap::new();
        entries.insert(
            "manifest.json".to_owned(),
            serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "generatedBy": "penpot/2.18.0",
                "referer": "workspace",
                "files": [{"id": FILE, "name": "File", "features": ["design-tokens/v1"]}],
                "relations": []
            }))
            .expect("json"),
        );
        entries.insert(
            format!("files/{FILE}.json"),
            serde_json::to_vec(&serde_json::json!({
                "id": FILE,
                "name": "File",
                "revn": 7,
                "vern": 2,
                "version": 67,
                "features": ["design-tokens/v1"],
                "isShared": true,
                "hasMediaTrimmed": false
            }))
            .expect("json"),
        );
        entries.insert(
            format!("files/{FILE}/pages/{PAGE}.json"),
            serde_json::to_vec(&serde_json::json!({
                "id": PAGE,
                "name": "Page",
                "index": 0
            }))
            .expect("json"),
        );
        entries.insert(
            format!("files/{FILE}/media/{MEDIA}.json"),
            serde_json::to_vec(&serde_json::json!({
                "id": MEDIA,
                "mediaId": MEDIA,
                "name": "a.png",
                "width": 4,
                "height": 5,
                "mtype": "image/png"
            }))
            .expect("json"),
        );
        entries.insert(
            format!("objects/{MEDIA}.json"),
            serde_json::to_vec(&serde_json::json!({
                "id": MEDIA,
                "size": 3,
                "contentType": "image/png",
                "bucket": "file-media-object"
            }))
            .expect("json"),
        );
        entries.insert(format!("objects/{MEDIA}.png"), b"png".to_vec());

        let plan = plan_import(&entries).expect("plan");
        let file_ids = [(uuid(FILE), uuid(NEW_FILE))].into_iter().collect();
        let object_ids = [(uuid(MEDIA), uuid(MEDIA))].into_iter().collect();
        plan_write(
            &entries,
            &plan,
            &file_ids,
            &object_ids,
            1_700_000_000_000,
            false,
        )
        .expect("write")
    }

    #[test]
    fn encodes_each_file_as_a_v4_blob() {
        let plan = sample();
        let blob = encode_file_data(&plan.files[0]).expect("encoded");
        assert_eq!(&blob[..2], &4i16.to_be_bytes());
        let value = fdata::decode(&blob, &fdata::Limits::default()).expect("decode");
        let Value::Map(data) = value else {
            panic!("expected map")
        };
        assert_eq!(data.get_kw("id"), Some(&Value::Uuid(uuid(NEW_FILE))));
    }

    #[test]
    fn metadata_keeps_only_the_present_keys() {
        let plan = sample();
        assert_eq!(
            metadata_json(&plan.files[0]),
            r#"{"generated-by":"penpot/2.18.0","referer":"workspace"}"#
        );

        let mut missing = plan;
        missing.files[0].file.generated_by = None;
        missing.files[0].file.referer = None;
        assert_eq!(metadata_json(&missing.files[0]), "{}");
    }

    #[test]
    fn media_rows_mark_local_and_keep_the_import_timestamp() {
        let plan = sample();
        let media = &plan.files[0].media[0];
        assert!(media.is_local);
        assert_eq!(media.file_id, uuid(NEW_FILE));
        assert_eq!(media.created_at_ms, 1_700_000_000_000);
    }
}
