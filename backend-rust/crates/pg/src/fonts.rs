//! `team_font_variant` writes for the M100 font metadata commands.
//!
//! Each command runs in one transaction. The delete commands lock the live
//! rows before stamping `deleted_at`, mirroring `::sql/for-update true` in
//! Clojure. `rename_font_family` follows `db/update!`, which does not filter
//! `deleted_at`.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::fonts::FontStore;
use rpc::commands::projects::RoleFlags;
use uuid::Uuid;

use crate::team::PgTeamStore;
use rpc::commands::teams::TeamStore;

/// Team permission reads plus the font metadata writes.
#[derive(Debug, Clone)]
pub struct PgFontStore {
    database: Database,
    teams: PgTeamStore,
}

impl PgFontStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self {
            teams: PgTeamStore::new(database.clone()),
            database,
        }
    }
}

#[async_trait]
impl FontStore for PgFontStore {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.teams.team_permissions(profile_id, team_id).await
    }

    async fn rename_font_family(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        name: &str,
    ) -> Result<u64, Cause> {
        let result = sqlx::query(
            "UPDATE team_font_variant \
                SET font_family = $3 \
              WHERE font_id = $1 \
                AND team_id = $2",
        )
        .bind(font_id)
        .bind(team_id)
        .bind(name)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(result.rows_affected())
    }

    async fn delete_font(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let rows = sqlx::query(
            "SELECT id FROM team_font_variant \
              WHERE team_id = $1 \
                AND font_id = $2 \
                AND deleted_at IS NULL \
              FOR UPDATE",
        )
        .bind(team_id)
        .bind(font_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        if rows.is_empty() {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE team_font_variant \
                SET deleted_at = to_timestamp($3::bigint / 1000.0) \
              WHERE team_id = $1 \
                AND font_id = $2 \
                AND deleted_at IS NULL",
        )
        .bind(team_id)
        .bind(font_id)
        .bind(deleted_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }

    async fn delete_font_variant(
        &self,
        team_id: Uuid,
        variant_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT id FROM team_font_variant \
              WHERE id = $1 \
                AND team_id = $2 \
                AND deleted_at IS NULL \
              FOR UPDATE",
        )
        .bind(variant_id)
        .bind(team_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        if row.is_none() {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE team_font_variant \
                SET deleted_at = to_timestamp($2::bigint / 1000.0) \
              WHERE id = $1",
        )
        .bind(variant_id)
        .bind(deleted_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }
}
