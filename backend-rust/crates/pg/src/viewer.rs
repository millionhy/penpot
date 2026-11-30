//! PostgreSQL adapter for `get-view-only-bundle`.
//!
//! The permission probe folds the same three membership tables as
//! `get-file`, then falls back to the composite `(share_link.id, file_id)`
//! lookup. Every other query restates the viewer command's SQL from
//! `app.rpc.commands.viewer`, `app.rpc.commands.teams` and
//! `app.binfile.common`.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::dashboard::{FontVariantRow, TeamMemberRow};
use rpc::commands::files::{FileBundleRow, FileFragmentRow, FileStore};
use rpc::commands::projects::RoleFlags;
use rpc::commands::viewer::{
    LibraryRow, ShareLinkRow, ViewerGrant, ViewerPermissions, ViewerProjectRow, ViewerStore,
    ViewerTeamRow,
};
use sqlx::Row;
use uuid::Uuid;

use crate::files::{PgFileStore, SQL_FILE_PERMISSIONS};

const SQL_PROJECT: &str = "SELECT id, name, team_id FROM project WHERE id = $1";

const SQL_TEAM: &str = "SELECT id, name, photo_id, is_default, features, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms, \
        CASE WHEN deleted_at IS NULL THEN NULL \
             ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END AS deleted_at_ms \
   FROM team \
  WHERE id = $1";

const SQL_TEAM_MEMBERS: &str = "SELECT tp.team_id, tp.profile_id, \
        COALESCE(tp.is_owner, false) AS is_owner, \
        COALESCE(tp.is_admin, false) AS is_admin, \
        COALESCE(tp.can_edit, false) AS can_edit, \
        (extract(epoch FROM tp.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM tp.modified_at) * 1000)::bigint AS modified_at_ms, \
        p.id, p.email, p.fullname, p.photo_id, p.is_active \
   FROM team_profile_rel AS tp \
   JOIN profile AS p ON (p.id = tp.profile_id) \
  WHERE tp.team_id = $1 \
  ORDER BY tp.created_at ASC";

const SQL_TEAM_FONTS: &str = "SELECT id, team_id, profile_id, font_id, font_family, \
        font_weight, font_style, variant_name, \
        otf_file_id, ttf_file_id, woff1_file_id, woff2_file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms \
   FROM team_font_variant \
  WHERE team_id = $1 \
    AND deleted_at IS NULL \
  ORDER BY font_family, font_weight, font_style";

const SQL_SHARE_LINKS: &str = "SELECT id, file_id, owner_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        pages, who_comment, who_inspect \
   FROM share_link \
  WHERE file_id = $1 \
  ORDER BY created_at ASC";

const SQL_SHARE_LINK: &str = "SELECT id, file_id, owner_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        pages, who_comment, who_inspect \
   FROM share_link \
  WHERE id = $1 \
    AND file_id = $2";

const SQL_FILE_LIBRARIES: &str = "WITH RECURSIVE libs AS ( \
        SELECT fl.* \
          FROM file AS fl \
          JOIN file_library_rel AS flr \
            ON flr.library_file_id = fl.id \
         WHERE flr.file_id = $1::uuid \
        UNION \
        SELECT fl.* \
          FROM file AS fl \
          JOIN file_library_rel AS flr \
            ON flr.library_file_id = fl.id \
          JOIN libs AS l \
            ON flr.file_id = l.id \
    ) \
    SELECT l.id, l.features, l.project_id, p.team_id, \
           (extract(epoch FROM l.created_at) * 1000)::bigint AS created_at_ms, \
           (extract(epoch FROM l.modified_at) * 1000)::bigint AS modified_at_ms, \
           CASE WHEN l.deleted_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM l.deleted_at) * 1000)::bigint END AS deleted_at_ms, \
           l.name, l.revn, l.vern, l.is_shared, l.version, \
           CASE WHEN fls.synced_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM fls.synced_at) * 1000)::bigint END AS synced_at_ms, \
           NOT EXISTS ( \
             SELECT 1 FROM file_library_rel AS direct \
              WHERE direct.file_id = $1::uuid \
                AND direct.library_file_id = l.id \
           ) AS is_indirect \
      FROM libs AS l \
      JOIN project AS p ON p.id = l.project_id \
      LEFT JOIN file_library_sync AS fls \
             ON fls.file_id = $1::uuid \
            AND fls.library_file_id = l.id \
     WHERE l.deleted_at IS NULL";

#[async_trait]
impl ViewerStore for PgFileStore {
    async fn read_permissions(
        &self,
        profile_id: Option<Uuid>,
        file_id: Uuid,
        share_id: Option<Uuid>,
    ) -> Result<Option<ViewerPermissions>, Cause> {
        if let Some(profile_id) = profile_id {
            let row = sqlx::query(SQL_FILE_PERMISSIONS)
                .bind(file_id)
                .bind(profile_id)
                .fetch_one(self.database().pool())
                .await
                .map_err(db::map_sqlx)?;
            let count: i64 = row.try_get("row_count").map_err(db::map_sqlx)?;
            if count > 0 {
                return Ok(Some(ViewerPermissions {
                    grant: ViewerGrant::Membership(RoleFlags {
                        is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
                        is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
                        can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
                    }),
                    is_logged: true,
                }));
            }
        }

        let Some(share_id) = share_id else {
            return Ok(None);
        };
        let row = sqlx::query(SQL_SHARE_LINK)
            .bind(share_id)
            .bind(file_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(ViewerPermissions {
            grant: ViewerGrant::ShareLink {
                pages: row
                    .try_get::<Option<Vec<Uuid>>, _>("pages")
                    .map_err(db::map_sqlx)?
                    .unwrap_or_default(),
                who_comment: row.try_get("who_comment").map_err(db::map_sqlx)?,
                who_inspect: row.try_get("who_inspect").map_err(db::map_sqlx)?,
            },
            is_logged: profile_id.is_some(),
        }))
    }

    async fn viewer_file(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause> {
        <Self as FileStore>::file_bundle(self, file_id).await
    }

    async fn project(&self, project_id: Uuid) -> Result<Option<ViewerProjectRow>, Cause> {
        let row = sqlx::query(SQL_PROJECT)
            .bind(project_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row.map(|row| ViewerProjectRow {
            id: row.get("id"),
            name: row.get("name"),
            team_id: row.get("team_id"),
        }))
    }

    async fn team(&self, team_id: Uuid) -> Result<Option<ViewerTeamRow>, Cause> {
        let row = sqlx::query(SQL_TEAM)
            .bind(team_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(Some(ViewerTeamRow {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
            is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
            features: features.unwrap_or_default(),
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            deleted_at_ms: row.try_get("deleted_at_ms").map_err(db::map_sqlx)?,
        }))
    }

    async fn team_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_MEMBERS)
            .bind(team_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| TeamMemberRow {
                id: row.get("id"),
                team_id: row.get("team_id"),
                profile_id: row.get("profile_id"),
                email: row.get("email"),
                fullname: row.get("fullname"),
                photo_id: row.get("photo_id"),
                is_active: row.get("is_active"),
                is_owner: row.get("is_owner"),
                is_admin: row.get("is_admin"),
                can_edit: row.get("can_edit"),
                created_at_ms: row.get("created_at_ms"),
                modified_at_ms: row.get("modified_at_ms"),
            })
            .collect())
    }

    async fn team_fonts(&self, team_id: Uuid) -> Result<Vec<FontVariantRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_FONTS)
            .bind(team_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| FontVariantRow {
                id: row.get("id"),
                team_id: row.get("team_id"),
                profile_id: row.get("profile_id"),
                font_id: row.get("font_id"),
                font_family: row.get("font_family"),
                font_weight: row.get("font_weight"),
                font_style: row.get("font_style"),
                variant_name: row.get("variant_name"),
                otf_file_id: row.get("otf_file_id"),
                ttf_file_id: row.get("ttf_file_id"),
                woff1_file_id: row.get("woff1_file_id"),
                woff2_file_id: row.get("woff2_file_id"),
                created_at_ms: row.get("created_at_ms"),
                modified_at_ms: row.get("modified_at_ms"),
            })
            .collect())
    }

    async fn share_links(
        &self,
        file_id: Uuid,
        only: Option<Uuid>,
    ) -> Result<Vec<ShareLinkRow>, Cause> {
        let rows = if let Some(share_id) = only {
            sqlx::query(SQL_SHARE_LINK)
                .bind(share_id)
                .bind(file_id)
                .fetch_all(self.database().pool())
                .await
                .map_err(db::map_sqlx)?
        } else {
            sqlx::query(SQL_SHARE_LINKS)
                .bind(file_id)
                .fetch_all(self.database().pool())
                .await
                .map_err(db::map_sqlx)?
        };
        rows.into_iter().map(share_link_row).collect()
    }

    async fn file_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        let rows = sqlx::query(SQL_FILE_LIBRARIES)
            .bind(file_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| LibraryRow {
                id: row.get("id"),
                features: row
                    .get::<Option<Vec<String>>, _>("features")
                    .unwrap_or_default(),
                project_id: row.get("project_id"),
                team_id: row.get("team_id"),
                created_at_ms: row.get("created_at_ms"),
                modified_at_ms: row.get("modified_at_ms"),
                deleted_at_ms: row.get("deleted_at_ms"),
                name: row.get("name"),
                revn: row.get("revn"),
                vern: row.get("vern"),
                is_shared: row.get("is_shared"),
                version: row.get("version"),
                synced_at_ms: row.get("synced_at_ms"),
                is_indirect: row.get("is_indirect"),
            })
            .collect())
    }

    async fn fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause> {
        <Self as FileStore>::file_fragment(self, file_id, fragment_id).await
    }
}

fn share_link_row(row: sqlx::postgres::PgRow) -> Result<ShareLinkRow, Cause> {
    Ok(ShareLinkRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
        owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        pages: row
            .try_get::<Option<Vec<Uuid>>, _>("pages")
            .map_err(db::map_sqlx)?
            .unwrap_or_default(),
        who_comment: row.try_get("who_comment").map_err(db::map_sqlx)?,
        who_inspect: row.try_get("who_inspect").map_err(db::map_sqlx)?,
    })
}
