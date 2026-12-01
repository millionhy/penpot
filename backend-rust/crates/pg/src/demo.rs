//! PostgreSQL adapters for demo profiles: `create-demo-profile` and the
//! `demo-purge` task.

use async_trait::async_trait;
use chrono::Utc;
use errors::Cause;
use rpc::commands::demo::{DemoStore, NewDemoProfile};
use uuid::Uuid;
use worker::{task_queue, DemoPurgeTasks, ServiceError};

use crate::task;

const SQL_MARK_PROFILE_DELETED: &str = "UPDATE profile \
      SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
    WHERE id = $1";

/// `create-profile` insert with `is_demo` set.
const SQL_INSERT_DEMO_PROFILE: &str = "INSERT INTO profile \
        (id, email, fullname, password, auth_backend, props, is_active, is_demo) \
   VALUES ($1, $2, $3, $4, 'penpot', $5::text::jsonb, $6, $7)";

/// `create-profile-rels`: the `Default` team, owner relation and `Drafts`.
const SQL_INSERT_TEAM: &str = "INSERT INTO team \
        (id, name, features, is_default, created_at, modified_at) \
   VALUES ($1, 'Default', $2, true, \
           to_timestamp($3::bigint::double precision / 1000.0), \
           to_timestamp($4::bigint::double precision / 1000.0))";

const SQL_INSERT_TEAM_OWNER: &str = "INSERT INTO team_profile_rel \
        (id, team_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

const SQL_INSERT_DEFAULT_PROJECT: &str = "INSERT INTO project \
        (id, team_id, name, is_default, created_at, modified_at) \
   VALUES ($1, $2, 'Drafts', true, \
           to_timestamp($3::bigint::double precision / 1000.0), \
           to_timestamp($4::bigint::double precision / 1000.0))";

const SQL_INSERT_PROJECT_OWNER: &str = "INSERT INTO project_profile_rel \
        (id, project_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

const SQL_SET_DEFAULT_REFS: &str =
    "UPDATE profile SET default_team_id = $2, default_project_id = $3 WHERE id = $1";

/// Creates demo profiles and their default relations.
#[derive(Debug, Clone)]
pub struct PgDemoProfiles {
    database: db::Database,
    /// Features stored on the default team, derived from the build flags by
    /// the server.
    features: Vec<String>,
}

impl PgDemoProfiles {
    #[must_use]
    pub fn new(database: db::Database, features: Vec<String>) -> Self {
        Self { database, features }
    }

    #[must_use]
    pub fn database(&self) -> &db::Database {
        &self.database
    }
}

#[async_trait]
impl DemoStore for PgDemoProfiles {
    async fn create_demo_profile(
        &self,
        profile: NewDemoProfile,
        purge_delay_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;

        sqlx::query(SQL_INSERT_DEMO_PROFILE)
            .bind(profile.id)
            .bind(&profile.email)
            .bind(&profile.fullname)
            .bind(&profile.password_hash)
            .bind(transit::encode_verbose(&profile.props))
            .bind(profile.is_active)
            .bind(profile.is_demo)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let team_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_TEAM)
            .bind(team_id)
            .bind(&self.features)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_TEAM_OWNER)
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(profile.id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let project_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_DEFAULT_PROJECT)
            .bind(project_id)
            .bind(team_id)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_PROJECT_OWNER)
            .bind(Uuid::new_v4())
            .bind(project_id)
            .bind(profile.id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_SET_DEFAULT_REFS)
            .bind(profile.id)
            .bind(team_id)
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        task::enqueue_demo_purge(&mut tx, profile.id, purge_delay_ms, now_ms, queue)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// Marks demo profiles for deletion and queues their cleanup.
#[derive(Debug, Clone)]
pub struct PgDemoPurge {
    database: db::Database,
    tenant: String,
}

impl PgDemoPurge {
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
impl DemoPurgeTasks for PgDemoPurge {
    async fn purge(&self, profile_id: Uuid) -> Result<bool, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let now = Utc::now().timestamp_millis();
        let updated = sqlx::query(SQL_MARK_PROFILE_DELETED)
            .bind(profile_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        task::enqueue_delete_object(
            &mut tx,
            "profile",
            profile_id,
            now,
            now,
            &task_queue(&self.tenant, "default"),
        )
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(updated.rows_affected() > 0)
    }
}
