//! PostgreSQL adapter for the `delete-object` cascade task.
//!
//! The task mirrors `app.tasks.delete-object`: it soft-deletes one profile,
//! team, project, file or snapshot and all dependent rows in one transaction.
//! `objects-gc` later removes the marked rows and touches the media objects
//! they referenced.
//!
//! Library absorption runs in a savepoint when a shared file is removed.
//! Clojure treats an absorb failure as non-fatal, so the deletion still
//! proceeds after a warning.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use errors::Cause;
use rpc::commands::files::{FileBlobStore, FileDataBackend};
use rpc::file_update::FileDataWriter;
use sqlx::{Postgres, Row, Transaction};
use transit::{Map, Value};
use uuid::Uuid;
use worker::{DeleteObject, ServiceError};

use crate::library::{self, AbsorbSource};

const SQL_MARK_SNAPSHOT_CHANGE: &str = "UPDATE file_change \
        SET deleted_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 AND file_id = $2";

const SQL_MARK_SNAPSHOT_DATA: &str = "UPDATE file_data \
        SET deleted_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 AND file_id = $2 AND type = 'snapshot'";

const SQL_FILE_FOR_DELETE: &str = "SELECT is_shared FROM file WHERE id = $1";

const SQL_MARK_FILE: &str = "UPDATE file \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0), \
            is_shared = false \
      WHERE id = $1";

const SQL_MARK_FILE_CHANGES: &str = "UPDATE file_change \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1";

const SQL_MARK_FILE_DATA: &str = "UPDATE file_data \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1";

const SQL_MARK_FILE_MEDIA: &str = "UPDATE file_media_object \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1";

const SQL_MARK_FILE_THUMBNAILS: &str = "UPDATE file_thumbnail \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1";

const SQL_MARK_FILE_OBJECT_THUMBNAILS: &str = "UPDATE file_tagged_object_thumbnail \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE file_id = $1";

const SQL_MARK_PROJECT: &str = "UPDATE project \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE id = $1";

const SQL_ACTIVE_FILES_OF_PROJECT: &str =
    "SELECT id FROM file WHERE project_id = $1 AND deleted_at IS NULL";

const SQL_MARK_TEAM: &str = "UPDATE team \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE id = $1";

const SQL_MARK_TEAM_FONTS: &str = "UPDATE team_font_variant \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE team_id = $1";

const SQL_ACTIVE_PROJECTS_OF_TEAM: &str =
    "SELECT id FROM project WHERE team_id = $1 AND deleted_at IS NULL";

const SQL_MARK_PROFILE: &str = "UPDATE profile \
        SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
      WHERE id = $1";

const SQL_ACTIVE_OWNED_TEAMS: &str = "SELECT t.id \
   FROM team_profile_rel AS tpr \
   JOIN team AS t ON (t.id = tpr.team_id) \
  WHERE tpr.is_owner IS TRUE \
    AND tpr.profile_id = $1 \
    AND t.deleted_at IS NULL";

/// PostgreSQL `delete-object` service.
#[derive(Clone)]
pub struct PgDeleteObject {
    database: db::Database,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    file_data_writer: Option<Arc<dyn FileDataWriter>>,
    file_data_backend: FileDataBackend,
}

impl PgDeleteObject {
    /// Wrap a database handle.
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self {
            database,
            blob_store: None,
            file_data_writer: None,
            file_data_backend: FileDataBackend::Db,
        }
    }

    /// Attach the blob access used to absorb shared libraries before the
    /// file is deleted.
    #[must_use]
    pub fn with_file_data(
        mut self,
        blob_store: Arc<dyn FileBlobStore>,
        file_data_writer: Arc<dyn FileDataWriter>,
        file_data_backend: FileDataBackend,
    ) -> Self {
        self.blob_store = Some(blob_store);
        self.file_data_writer = Some(file_data_writer);
        self.file_data_backend = file_data_backend;
        self
    }

    /// The wrapped database handle.
    #[must_use]
    pub fn database(&self) -> &db::Database {
        &self.database
    }
}

#[async_trait]
impl DeleteObject for PgDeleteObject {
    async fn run(&self, props: &Map) -> std::result::Result<u64, ServiceError> {
        let options = options(props)?;
        let mut tx = self
            .database
            .begin()
            .await
            .map_err(|cause| ServiceError::new(format!("{cause:?}")))?;
        let affected = match options.object.as_str() {
            "snapshot" => delete_snapshot(&mut tx, &options).await?,
            "file" => {
                self.delete_file(&mut tx, options.id, options.deleted_at)
                    .await?
            }
            "project" => {
                self.delete_project(&mut tx, options.id, options.deleted_at)
                    .await?
            }
            "team" => {
                self.delete_team(&mut tx, options.id, options.deleted_at)
                    .await?
            }
            "profile" => {
                self.delete_profile(&mut tx, options.id, options.deleted_at)
                    .await?
            }
            _ => {
                tracing::warn!(object = %options.object, "delete-object has no handler");
                0
            }
        };
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(affected)
    }
}

#[derive(Debug, Clone)]
struct Options {
    object: String,
    id: Uuid,
    deleted_at: DateTime<Utc>,
    file_id: Option<Uuid>,
}

fn options(props: &Map) -> std::result::Result<Options, ServiceError> {
    let object = match props.get_kw("object") {
        Some(Value::Keyword(value) | Value::Str(value)) => value.clone(),
        Some(_) => return Err(ServiceError::new("property `object` must be a string")),
        None => return Err(ServiceError::new("missing property `object`")),
    };
    let id = match props.get_kw("id") {
        Some(Value::Uuid(id)) => *id,
        Some(_) => return Err(ServiceError::new("property `id` must be a UUID")),
        None => return Err(ServiceError::new("missing property `id`")),
    };
    let deleted_at = match props.get_kw("deleted-at") {
        Some(Value::Instant(millis) | Value::Integer(millis)) => {
            DateTime::from_timestamp_millis(*millis).ok_or_else(|| {
                ServiceError::new(format!(
                    "property `deleted-at` instant {millis} is outside the supported range"
                ))
            })?
        }
        Some(_) => {
            return Err(ServiceError::new(
                "property `deleted-at` must be an instant",
            ))
        }
        None => return Err(ServiceError::new("missing property `deleted-at`")),
    };
    let file_id = match props.get_kw("file-id") {
        Some(Value::Uuid(id)) => Some(*id),
        _ => None,
    };
    if object == "snapshot" && file_id.is_none() {
        return Err(ServiceError::new(
            "snapshot delete-object requires property `file-id`",
        ));
    }

    Ok(Options {
        object,
        id,
        deleted_at,
        file_id,
    })
}

fn millis(value: DateTime<Utc>) -> i64 {
    value.timestamp_millis()
}

async fn delete_snapshot(
    tx: &mut Transaction<'static, Postgres>,
    options: &Options,
) -> std::result::Result<u64, ServiceError> {
    let file_id = options
        .file_id
        .ok_or_else(|| ServiceError::new("snapshot delete-object requires property `file-id`"))?;
    let changes = sqlx::query(SQL_MARK_SNAPSHOT_CHANGE)
        .bind(options.id)
        .bind(file_id)
        .bind(millis(options.deleted_at))
        .execute(&mut **tx)
        .await
        .map_err(error)?;
    let data = sqlx::query(SQL_MARK_SNAPSHOT_DATA)
        .bind(options.id)
        .bind(file_id)
        .bind(millis(options.deleted_at))
        .execute(&mut **tx)
        .await
        .map_err(error)?;
    Ok(changes.rows_affected() + data.rows_affected())
}

impl PgDeleteObject {
    async fn delete_file(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        id: Uuid,
        deleted_at: DateTime<Utc>,
    ) -> std::result::Result<u64, ServiceError> {
        let row = sqlx::query(SQL_FILE_FOR_DELETE)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(error)?;
        let Some(row) = row else {
            return Ok(0);
        };
        let is_shared: Option<bool> = row.try_get("is_shared").map_err(error)?;
        if is_shared.unwrap_or(false) {
            if let Err(cause) = self.absorb_in_savepoint(tx, id).await {
                tracing::warn!(
                    file_id = %id,
                    error = ?cause,
                    "library absorb failed; deleting the file anyway"
                );
            }
        }

        let mut affected = 0_u64;
        for statement in [
            SQL_MARK_FILE,
            SQL_MARK_FILE_CHANGES,
            SQL_MARK_FILE_DATA,
            SQL_MARK_FILE_MEDIA,
            SQL_MARK_FILE_THUMBNAILS,
            SQL_MARK_FILE_OBJECT_THUMBNAILS,
        ] {
            affected += sqlx::query(statement)
                .bind(id)
                .bind(millis(deleted_at))
                .execute(&mut **tx)
                .await
                .map_err(error)?
                .rows_affected();
        }
        Ok(affected)
    }

    /// `db/tx-run!` inside the Clojure handler: a failure rolls back to the
    /// savepoint and the deletion continues.
    async fn absorb_in_savepoint(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        file_id: Uuid,
    ) -> std::result::Result<(), Cause> {
        sqlx::query("SAVEPOINT absorb_library")
            .execute(&mut **tx)
            .await
            .map_err(absorb_error)?;
        let result = library::absorb_library(
            tx,
            AbsorbSource {
                blobs: self.blob_store.as_deref(),
                writer: self.file_data_writer.as_deref(),
                backend: self.file_data_backend,
            },
            file_id,
            Utc::now().timestamp_millis(),
        )
        .await;
        match result {
            Ok(_) => {
                sqlx::query("RELEASE SAVEPOINT absorb_library")
                    .execute(&mut **tx)
                    .await
                    .map_err(absorb_error)?;
                Ok(())
            }
            Err(cause) => {
                sqlx::query("ROLLBACK TO SAVEPOINT absorb_library")
                    .execute(&mut **tx)
                    .await
                    .map_err(absorb_error)?;
                sqlx::query("RELEASE SAVEPOINT absorb_library")
                    .execute(&mut **tx)
                    .await
                    .map_err(absorb_error)?;
                Err(cause)
            }
        }
    }

    async fn delete_project(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        id: Uuid,
        deleted_at: DateTime<Utc>,
    ) -> std::result::Result<u64, ServiceError> {
        let mut affected = sqlx::query(SQL_MARK_PROJECT)
            .bind(id)
            .bind(millis(deleted_at))
            .execute(&mut **tx)
            .await
            .map_err(error)?
            .rows_affected();
        let files: Vec<Uuid> = sqlx::query_scalar(SQL_ACTIVE_FILES_OF_PROJECT)
            .bind(id)
            .fetch_all(&mut **tx)
            .await
            .map_err(error)?;
        for file in files {
            affected += self.delete_file(tx, file, deleted_at).await?;
        }
        Ok(affected)
    }

    async fn delete_team(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        id: Uuid,
        deleted_at: DateTime<Utc>,
    ) -> std::result::Result<u64, ServiceError> {
        let mut affected = 0_u64;
        for statement in [SQL_MARK_TEAM, SQL_MARK_TEAM_FONTS] {
            affected += sqlx::query(statement)
                .bind(id)
                .bind(millis(deleted_at))
                .execute(&mut **tx)
                .await
                .map_err(error)?
                .rows_affected();
        }
        let projects: Vec<Uuid> = sqlx::query_scalar(SQL_ACTIVE_PROJECTS_OF_TEAM)
            .bind(id)
            .fetch_all(&mut **tx)
            .await
            .map_err(error)?;
        for project in projects {
            affected += self.delete_project(tx, project, deleted_at).await?;
        }
        Ok(affected)
    }

    async fn delete_profile(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        id: Uuid,
        deleted_at: DateTime<Utc>,
    ) -> std::result::Result<u64, ServiceError> {
        let mut affected = sqlx::query(SQL_MARK_PROFILE)
            .bind(id)
            .bind(millis(deleted_at))
            .execute(&mut **tx)
            .await
            .map_err(error)?
            .rows_affected();
        let teams: Vec<Uuid> = sqlx::query_scalar(SQL_ACTIVE_OWNED_TEAMS)
            .bind(id)
            .fetch_all(&mut **tx)
            .await
            .map_err(error)?;
        for team in teams {
            affected += self.delete_team(tx, team, deleted_at).await?;
        }
        Ok(affected)
    }
}

fn absorb_error(cause: sqlx::Error) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("internal")),
        (Value::kw("code"), Value::kw("library-absorb-failed")),
        (Value::kw("hint"), Value::str(cause.to_string())),
    ]))
}

fn error(cause: sqlx::Error) -> ServiceError {
    ServiceError::new(cause.to_string())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn props(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Map {
        entries
            .into_iter()
            .map(|(key, value)| (Value::Keyword(key.to_owned()), value))
            .collect()
    }

    #[test]
    fn options_decode_the_task_props() {
        let id = Uuid::new_v4();
        let file_id = Uuid::new_v4();
        let deleted_at = Utc
            .with_ymd_and_hms(2026, 11, 30, 12, 0, 0)
            .single()
            .expect("instant");
        let decoded = options(&props([
            ("object", Value::Keyword("snapshot".into())),
            ("id", Value::Uuid(id)),
            ("file-id", Value::Uuid(file_id)),
            ("deleted-at", Value::Instant(deleted_at.timestamp_millis())),
        ]))
        .expect("options");

        assert_eq!(decoded.object, "snapshot");
        assert_eq!(decoded.id, id);
        assert_eq!(decoded.file_id, Some(file_id));
        assert_eq!(decoded.deleted_at, deleted_at);
    }

    #[test]
    fn options_accept_an_integer_instant_and_reject_bad_values() {
        let id = Uuid::new_v4();
        let decoded = options(&props([
            ("object", Value::str("file")),
            ("id", Value::Uuid(id)),
            ("deleted-at", Value::Integer(1_800_000_000_000)),
        ]))
        .expect("options");
        assert_eq!(decoded.object, "file");
        assert_eq!(decoded.deleted_at.timestamp_millis(), 1_800_000_000_000);

        assert!(options(&Map::new()).is_err());
        assert!(options(&props([("object", Value::str("file"))])).is_err());
        assert!(options(&props([
            ("object", Value::str("file")),
            ("id", Value::str("not-a-uuid")),
            ("deleted-at", Value::Integer(1)),
        ]))
        .is_err());
        assert!(options(&props([
            ("object", Value::str("file")),
            ("id", Value::Uuid(id)),
            ("deleted-at", Value::Integer(i64::MAX)),
        ]))
        .is_err());
    }

    #[tokio::test]
    async fn a_snapshot_without_a_file_id_is_rejected_before_sql_runs() {
        let service = PgDeleteObject::new(
            db::Database::connect(db::DbOptions::new(
                "postgres://penpot:penpot@127.0.0.1:9/penpot",
            ))
            .expect("lazy pool"),
        );
        let error = service
            .run(&props([
                ("object", Value::str("snapshot")),
                ("id", Value::Uuid(Uuid::new_v4())),
                ("deleted-at", Value::Integer(1)),
            ]))
            .await
            .expect_err("missing file id");
        assert!(error.message().contains("file-id"));
    }
}
