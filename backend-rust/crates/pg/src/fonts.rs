//! `team_font_variant` writes for the M100 font metadata commands.
//!
//! Each command runs in one transaction. The delete commands lock the live
//! rows before stamping `deleted_at`, mirroring `::sql/for-update true` in
//! Clojure. `rename_font_family` follows `db/update!`, which does not filter
//! `deleted_at`.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::files::{FileStore, UploadSessionChunks};
use rpc::commands::fonts::FontStore;
use rpc::commands::fonts::NewFontVariant;
use rpc::commands::projects::RoleFlags;
use uuid::Uuid;

use rpc::commands::dashboard::FontVariantRow;
use sqlx::Row;

use crate::team::PgTeamStore;
use rpc::commands::teams::TeamStore;

/// `db/get :team-font-variant`, widened to the dashboard font projection.
const SQL_FONT_VARIANT: &str = "SELECT id, team_id, profile_id, font_id, font_family, \
        font_weight, font_style, variant_name, \
        otf_file_id, ttf_file_id, woff1_file_id, woff2_file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms \
   FROM team_font_variant \
  WHERE id = $1 \
    AND deleted_at IS NULL";

/// `db/query :team-font-variant {:font-id font-id :deleted-at nil}`.
const SQL_FONT_FAMILY: &str = "SELECT id, team_id, profile_id, font_id, font_family, \
        font_weight, font_style, variant_name, \
        otf_file_id, ttf_file_id, woff1_file_id, woff2_file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms \
   FROM team_font_variant \
  WHERE font_id = $1 \
    AND deleted_at IS NULL \
  ORDER BY font_weight, font_style";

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

    async fn team_subscription(
        &self,
        team_id: Uuid,
    ) -> Result<Option<rpc::logical_deletion::TeamSubscription>, Cause> {
        self.teams.team_subscription(team_id).await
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

    async fn font_variant(&self, id: Uuid) -> Result<Option<FontVariantRow>, Cause> {
        let row = sqlx::query(SQL_FONT_VARIANT)
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.as_ref().map(font_variant_row).transpose()
    }

    async fn font_family(&self, font_id: Uuid) -> Result<Vec<FontVariantRow>, Cause> {
        let rows = sqlx::query(SQL_FONT_FAMILY)
            .bind(font_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.iter().map(font_variant_row).collect()
    }

    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        let files = crate::files::PgFileStore::new(self.database.clone());
        files.upload_session_chunks(session_id, profile_id).await
    }

    async fn font_variant_team(&self, font_id: Uuid) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query("SELECT team_id FROM team_font_variant WHERE font_id = $1 LIMIT 1")
            .bind(font_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("team_id").map_err(db::map_sqlx))
            .transpose()
    }

    async fn insert_font_variant(&self, variant: NewFontVariant) -> Result<FontVariantRow, Cause> {
        let row = sqlx::query(
            "INSERT INTO team_font_variant \
                (id, team_id, font_id, font_family, font_weight, font_style, \
                 variant_name, otf_file_id, ttf_file_id, woff1_file_id, \
                 woff2_file_id, created_at, modified_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, \
                     to_timestamp($12::bigint / 1000.0), \
                     to_timestamp($12::bigint / 1000.0)) \
          RETURNING id, team_id, profile_id, font_id, font_family, \
                    font_weight, font_style, variant_name, otf_file_id, \
                    ttf_file_id, woff1_file_id, woff2_file_id, \
                    (extract(epoch FROM created_at) * 1000)::bigint \
                        AS created_at_ms, \
                    (extract(epoch FROM modified_at) * 1000)::bigint \
                        AS modified_at_ms",
        )
        .bind(variant.id)
        .bind(variant.team_id)
        .bind(variant.font_id)
        .bind(variant.font_family)
        .bind(variant.font_weight)
        .bind(variant.font_style)
        .bind(variant.variant_name)
        .bind(variant.otf_file_id)
        .bind(variant.ttf_file_id)
        .bind(variant.woff1_file_id)
        .bind(variant.woff2_file_id)
        .bind(variant.created_at_ms)
        .fetch_one(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        font_variant_row(&row)
    }
}

fn font_variant_row(row: &sqlx::postgres::PgRow) -> Result<FontVariantRow, Cause> {
    Ok(FontVariantRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
        profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
        font_id: row.try_get("font_id").map_err(db::map_sqlx)?,
        font_family: row.try_get("font_family").map_err(db::map_sqlx)?,
        font_weight: row.try_get("font_weight").map_err(db::map_sqlx)?,
        font_style: row.try_get("font_style").map_err(db::map_sqlx)?,
        variant_name: row.try_get("variant_name").map_err(db::map_sqlx)?,
        otf_file_id: row.try_get("otf_file_id").map_err(db::map_sqlx)?,
        ttf_file_id: row.try_get("ttf_file_id").map_err(db::map_sqlx)?,
        woff1_file_id: row.try_get("woff1_file_id").map_err(db::map_sqlx)?,
        woff2_file_id: row.try_get("woff2_file_id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
    })
}
