//! PostgreSQL reads and writes for file comments (M34).
//!
//! Mirrors `app.rpc.commands.comments`. Thread creation locks the file row to
//! take the next `comment_thread_seqn`; comment creation locks the thread row
//! while it merges participants, mentions and the modified timestamp.

use std::collections::BTreeSet;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::comments::{
    CommentRef, CommentRow, CommentStore, CommentThreadRow, CommentUserRow, FileScope, NewComment,
    NewThread, ThreadRef,
};
use rpc::commands::projects::RoleFlags;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::files::SQL_FILE_PERMISSIONS;

/// The team and project of a live file.
const SQL_FILE_SCOPE: &str = "SELECT p.team_id, f.project_id \
   FROM file AS f \
  INNER JOIN project AS p ON (p.id = f.project_id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL \
    AND p.deleted_at IS NULL";

/// `get-comment-threads-sql` for one file, with the `page_name`/`frame_id`
/// columns the comment module returns.
const SQL_THREADS: &str = "SELECT DISTINCT ON (ct.id) \
        ct.id, ct.file_id, ct.owner_id, ct.page_id, ct.page_name, ct.frame_id, \
        ct.seqn, ct.is_resolved, ct.participants::text AS participants, \
        COALESCE(ct.mentions, '{}') AS mentions, \
        (ct.position)[0] AS position_x, (ct.position)[1] AS position_y, \
        pf.fullname AS owner_fullname, pf.email AS owner_email, \
        pf.photo_id AS owner_photo_id, \
        p.team_id, f.name AS file_name, f.project_id, \
        first_value(c.content) OVER w AS content, \
        (SELECT count(1) FROM comment AS c2 WHERE c2.thread_id = ct.id) \
            AS count_comments, \
        (SELECT count(1) FROM comment AS c2 \
          WHERE c2.thread_id = ct.id \
            AND c2.created_at >= coalesce(cts.modified_at, ct.created_at)) \
            AS count_unread_comments, \
        (extract(epoch FROM ct.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM ct.modified_at) * 1000)::bigint AS modified_at_ms \
   FROM comment_thread AS ct \
  INNER JOIN comment AS c ON (c.thread_id = ct.id) \
  INNER JOIN file AS f ON (f.id = ct.file_id) \
  INNER JOIN project AS p ON (p.id = f.project_id) \
   LEFT JOIN comment_thread_status AS cts \
          ON (cts.thread_id = ct.id AND cts.profile_id = $1) \
   LEFT JOIN profile AS pf ON (pf.id = ct.owner_id) \
  WHERE f.deleted_at IS NULL \
    AND p.deleted_at IS NULL \
    AND ct.file_id = $2 \
  WINDOW w AS (PARTITION BY c.thread_id ORDER BY c.created_at ASC)";

/// [`SQL_THREADS`] narrowed to one thread.
const SQL_THREAD: &str = "SELECT DISTINCT ON (ct.id) \
        ct.id, ct.file_id, ct.owner_id, ct.page_id, ct.page_name, ct.frame_id, \
        ct.seqn, ct.is_resolved, ct.participants::text AS participants, \
        COALESCE(ct.mentions, '{}') AS mentions, \
        (ct.position)[0] AS position_x, (ct.position)[1] AS position_y, \
        pf.fullname AS owner_fullname, pf.email AS owner_email, \
        pf.photo_id AS owner_photo_id, \
        p.team_id, f.name AS file_name, f.project_id, \
        first_value(c.content) OVER w AS content, \
        (SELECT count(1) FROM comment AS c2 WHERE c2.thread_id = ct.id) \
            AS count_comments, \
        (SELECT count(1) FROM comment AS c2 \
          WHERE c2.thread_id = ct.id \
            AND c2.created_at >= coalesce(cts.modified_at, ct.created_at)) \
            AS count_unread_comments, \
        (extract(epoch FROM ct.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM ct.modified_at) * 1000)::bigint AS modified_at_ms \
   FROM comment_thread AS ct \
  INNER JOIN comment AS c ON (c.thread_id = ct.id) \
  INNER JOIN file AS f ON (f.id = ct.file_id) \
  INNER JOIN project AS p ON (p.id = f.project_id) \
   LEFT JOIN comment_thread_status AS cts \
          ON (cts.thread_id = ct.id AND cts.profile_id = $1) \
   LEFT JOIN profile AS pf ON (pf.id = ct.owner_id) \
  WHERE f.deleted_at IS NULL \
    AND p.deleted_at IS NULL \
    AND ct.file_id = $2 \
    AND ct.id = $3 \
  WINDOW w AS (PARTITION BY c.thread_id ORDER BY c.created_at ASC)";

/// `sql:get-comments`.
const SQL_COMMENTS: &str = "SELECT c.id, c.thread_id, c.owner_id, c.content, \
        COALESCE(c.mentions, '{}') AS mentions, ct.file_id, \
        pf.fullname AS owner_fullname, pf.email AS owner_email, \
        pf.photo_id AS owner_photo_id, \
        (extract(epoch FROM c.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM c.modified_at) * 1000)::bigint AS modified_at_ms \
   FROM comment AS c \
  INNER JOIN comment_thread AS ct ON (ct.id = c.thread_id) \
   LEFT JOIN profile AS pf ON (pf.id = c.owner_id) \
  WHERE c.thread_id = $1 \
  ORDER BY c.created_at ASC";

/// `sql:file-comment-users`.
const SQL_COMMENT_USERS: &str = "WITH available_profiles AS ( \
        SELECT DISTINCT c.owner_id AS id \
          FROM comment AS c \
          JOIN comment_thread AS ct ON (ct.id = c.thread_id) \
         WHERE ct.file_id = $1 \
    ), profile_ids AS ( \
        SELECT id FROM available_profiles \
        UNION SELECT $2 \
    ) \
    SELECT p.id, p.email, p.fullname AS name, p.fullname, p.photo_id, p.is_active \
      FROM profile AS p \
      JOIN profile_ids AS x ON (x.id = p.id)";

/// `sql:get-next-seqn`, plus the file/team fields `create_thread` returns.
const SQL_NEXT_SEQN: &str = "SELECT f.comment_thread_seqn + 1 AS next_seqn, \
        f.name AS file_name, f.project_id, p.team_id \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
  WHERE f.id = $1 AND f.deleted_at IS NULL \
    FOR UPDATE OF f";

const SQL_THREAD_REF: &str = "SELECT id, file_id, owner_id, page_id \
   FROM comment_thread WHERE id = $1";

const SQL_COMMENT_REF: &str = "SELECT c.id, c.thread_id, c.owner_id, ct.file_id \
   FROM comment AS c \
   JOIN comment_thread AS ct ON (ct.id = c.thread_id) \
  WHERE c.id = $1";

const SQL_PROFILE_CONTACT: &str = "SELECT fullname, email, photo_id FROM profile WHERE id = $1";

const SQL_LOCK_THREAD_FOR_COMMENT: &str = "SELECT file_id, page_id, \
        participants::text AS participants, COALESCE(mentions, '{}') AS mentions \
   FROM comment_thread WHERE id = $1 \
    FOR UPDATE";

const SQL_LOCK_COMMENT: &str = "SELECT thread_id, owner_id \
   FROM comment WHERE id = $1 \
    FOR UPDATE";

const SQL_UPSERT_STATUS: &str = "INSERT INTO comment_thread_status \
        (thread_id, profile_id, created_at, modified_at) \
   VALUES ($1, $2, to_timestamp($3::double precision / 1000.0), \
           to_timestamp($3::double precision / 1000.0)) \
   ON CONFLICT (thread_id, profile_id) \
   DO UPDATE SET modified_at = to_timestamp($3::double precision / 1000.0)";

/// PostgreSQL comment store.
#[derive(Debug, Clone)]
pub struct PgCommentStore {
    database: Database,
}

impl PgCommentStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }
}

#[async_trait]
impl CommentStore for PgCommentStore {
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        let row = sqlx::query(SQL_FILE_PERMISSIONS)
            .bind(file_id)
            .bind(profile_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let count: i64 = row.try_get("row_count").map_err(db::map_sqlx)?;
        if count == 0 {
            return Ok(None);
        }
        Ok(Some(RoleFlags {
            is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
            is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
            can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
        }))
    }

    async fn threads(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Vec<CommentThreadRow>, Cause> {
        let rows = sqlx::query(SQL_THREADS)
            .bind(profile_id)
            .bind(file_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter().map(thread_from_row).collect()
    }

    async fn thread(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        thread_id: Uuid,
    ) -> Result<Option<CommentThreadRow>, Cause> {
        let row = sqlx::query(SQL_THREAD)
            .bind(profile_id)
            .bind(file_id)
            .bind(thread_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(thread_from_row).transpose()
    }

    async fn thread_ref(&self, thread_id: Uuid) -> Result<Option<ThreadRef>, Cause> {
        let row = sqlx::query(SQL_THREAD_REF)
            .bind(thread_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(ThreadRef {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
                owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
                page_id: row.try_get("page_id").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn comments(&self, thread_id: Uuid) -> Result<Vec<CommentRow>, Cause> {
        let rows = sqlx::query(SQL_COMMENTS)
            .bind(thread_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter().map(comment_from_row).collect()
    }

    async fn comment_ref(&self, comment_id: Uuid) -> Result<Option<CommentRef>, Cause> {
        let row = sqlx::query(SQL_COMMENT_REF)
            .bind(comment_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(CommentRef {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                thread_id: row.try_get("thread_id").map_err(db::map_sqlx)?,
                owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
                file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn file_scope(&self, file_id: Uuid) -> Result<Option<FileScope>, Cause> {
        let row = sqlx::query(SQL_FILE_SCOPE)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(FileScope {
                team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
                project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn comment_users(
        &self,
        file_id: Uuid,
        profile_id: Uuid,
    ) -> Result<Vec<CommentUserRow>, Cause> {
        let rows = sqlx::query(SQL_COMMENT_USERS)
            .bind(file_id)
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(CommentUserRow {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
                    photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
                    is_active: row.try_get("is_active").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn create_thread(&self, input: NewThread<'_>) -> Result<CommentThreadRow, Cause> {
        let mut tx = self.database.begin().await?;

        let file = sqlx::query(SQL_NEXT_SEQN)
            .bind(input.file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
            .ok_or_else(not_found)?;
        let seqn: i32 = file.try_get("next_seqn").map_err(db::map_sqlx)?;
        let file_name: String = file.try_get("file_name").map_err(db::map_sqlx)?;
        let project_id: Uuid = file.try_get("project_id").map_err(db::map_sqlx)?;
        let team_id: Uuid = file.try_get("team_id").map_err(db::map_sqlx)?;

        let participants = Value::Set([Value::Uuid(input.owner_id)].into_iter().collect());
        sqlx::query(
            "INSERT INTO comment_thread \
                (id, file_id, page_name, page_id, owner_id, participants, \
                 created_at, modified_at, seqn, frame_id, position, mentions, is_resolved) \
             VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, \
                     to_timestamp($7::double precision / 1000.0), \
                     to_timestamp($7::double precision / 1000.0), \
                     $8, $9, point($10, $11), $12, false)",
        )
        .bind(input.id)
        .bind(input.file_id)
        .bind(input.page_name)
        .bind(input.page_id)
        .bind(input.owner_id)
        .bind(transit::encode(&participants))
        .bind(input.now_ms)
        .bind(seqn)
        .bind(input.frame_id)
        .bind(input.position.0)
        .bind(input.position.1)
        .bind(input.mentions.to_vec())
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_COMMENT)
            .bind(input.comment_id)
            .bind(input.id)
            .bind(input.owner_id)
            .bind(input.mentions.to_vec())
            .bind(input.content)
            .bind(input.now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_UPSERT_STATUS)
            .bind(input.id)
            .bind(input.owner_id)
            .bind(input.now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query("UPDATE file SET comment_thread_seqn = $2 WHERE id = $1")
            .bind(input.file_id)
            .bind(seqn)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let contact = contact(&mut tx, input.owner_id).await?;
        tx.commit().await.map_err(db::map_sqlx)?;

        Ok(CommentThreadRow {
            id: input.id,
            file_id: input.file_id,
            owner_id: input.owner_id,
            page_id: input.page_id,
            page_name: input.page_name.map(str::to_owned),
            frame_id: Some(input.frame_id),
            seqn,
            is_resolved: false,
            participants,
            mentions: sorted(input.mentions),
            position_x: input.position.0,
            position_y: input.position.1,
            owner_fullname: contact.fullname,
            owner_email: contact.email,
            owner_photo_id: contact.photo_id,
            team_id,
            file_name,
            project_id,
            content: input.content.to_owned(),
            count_comments: 1,
            count_unread_comments: 1,
            created_at_ms: input.now_ms,
            modified_at_ms: input.now_ms,
            comment_id: Some(input.comment_id),
        })
    }

    async fn create_comment(&self, input: NewComment<'_>) -> Result<CommentRow, Cause> {
        let mut tx = self.database.begin().await?;

        let thread = sqlx::query(SQL_LOCK_THREAD_FOR_COMMENT)
            .bind(input.thread_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
            .ok_or_else(not_found)?;
        let file_id: Uuid = thread.try_get("file_id").map_err(db::map_sqlx)?;
        let participants = merge_participants(
            thread.try_get("participants").map_err(db::map_sqlx)?,
            input.owner_id,
        );
        let thread_mentions: Vec<Uuid> = thread.try_get("mentions").map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_COMMENT)
            .bind(input.id)
            .bind(input.thread_id)
            .bind(input.owner_id)
            .bind(sorted(input.mentions))
            .bind(input.content)
            .bind(input.now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let mentions = union(&thread_mentions, input.mentions);
        sqlx::query(
            "UPDATE comment_thread \
                SET modified_at = to_timestamp($2::double precision / 1000.0), \
                    participants = $3::text::jsonb, \
                    mentions = $4, \
                    page_name = $5 \
              WHERE id = $1",
        )
        .bind(input.thread_id)
        .bind(input.now_ms)
        .bind(transit::encode(&participants))
        .bind(&mentions)
        .bind(input.page_name)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        sqlx::query(SQL_UPSERT_STATUS)
            .bind(input.thread_id)
            .bind(input.owner_id)
            .bind(input.now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let contact = contact(&mut tx, input.owner_id).await?;
        tx.commit().await.map_err(db::map_sqlx)?;

        Ok(CommentRow {
            id: input.id,
            thread_id: input.thread_id,
            file_id: Some(file_id),
            owner_id: input.owner_id,
            owner_fullname: contact.fullname,
            owner_email: contact.email,
            owner_photo_id: contact.photo_id,
            content: input.content.to_owned(),
            mentions: sorted(input.mentions),
            created_at_ms: input.now_ms,
            modified_at_ms: input.now_ms,
        })
    }

    async fn touch_thread_status(
        &self,
        profile_id: Uuid,
        thread_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        sqlx::query(SQL_UPSERT_STATUS)
            .bind(thread_id)
            .bind(profile_id)
            .bind(now_ms)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn set_thread_resolved(&self, thread_id: Uuid, resolved: bool) -> Result<(), Cause> {
        sqlx::query("UPDATE comment_thread SET is_resolved = $2 WHERE id = $1")
            .bind(thread_id)
            .bind(resolved)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn update_thread_position(
        &self,
        thread_id: Uuid,
        position: (f64, f64),
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        sqlx::query(
            "UPDATE comment_thread \
                SET modified_at = to_timestamp($2::double precision / 1000.0), \
                    position = point($3, $4), \
                    frame_id = $5 \
              WHERE id = $1",
        )
        .bind(thread_id)
        .bind(now_ms)
        .bind(position.0)
        .bind(position.1)
        .bind(frame_id)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn update_thread_frame(
        &self,
        thread_id: Uuid,
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        sqlx::query(
            "UPDATE comment_thread \
                SET modified_at = to_timestamp($2::double precision / 1000.0), \
                    frame_id = $3 \
              WHERE id = $1",
        )
        .bind(thread_id)
        .bind(now_ms)
        .bind(frame_id)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn update_comment(
        &self,
        comment_id: Uuid,
        profile_id: Uuid,
        content: &str,
        mentions: &[Uuid],
        page_name: Option<&str>,
        now_ms: i64,
    ) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(SQL_LOCK_COMMENT)
            .bind(comment_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(false);
        };
        let thread_id: Uuid = row.try_get("thread_id").map_err(db::map_sqlx)?;
        let owner_id: Uuid = row.try_get("owner_id").map_err(db::map_sqlx)?;
        if owner_id != profile_id {
            return Ok(false);
        }

        sqlx::query(
            "UPDATE comment \
                SET content = $2, \
                    modified_at = to_timestamp($3::double precision / 1000.0), \
                    mentions = $4 \
              WHERE id = $1",
        )
        .bind(comment_id)
        .bind(content)
        .bind(now_ms)
        .bind(sorted(mentions))
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        sqlx::query(
            "UPDATE comment_thread \
                SET modified_at = to_timestamp($2::double precision / 1000.0), \
                    page_name = $4, \
                    mentions = ARRAY(SELECT DISTINCT unnest(\
                        COALESCE(mentions, '{}') || $3::uuid[])) \
              WHERE id = $1",
        )
        .bind(thread_id)
        .bind(now_ms)
        .bind(sorted(mentions))
        .bind(page_name)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }

    async fn delete_comment(&self, comment_id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        let result = sqlx::query("DELETE FROM comment WHERE id = $1 AND owner_id = $2")
            .bind(comment_id)
            .bind(profile_id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(result.rows_affected() > 0)
    }

    async fn delete_thread(&self, thread_id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        let result = sqlx::query("DELETE FROM comment_thread WHERE id = $1 AND owner_id = $2")
            .bind(thread_id)
            .bind(profile_id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(result.rows_affected() > 0)
    }

    async fn mark_threads_read(
        &self,
        profile_id: Uuid,
        thread_ids: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        for thread_id in thread_ids {
            sqlx::query(SQL_UPSERT_STATUS)
                .bind(thread_id)
                .bind(profile_id)
                .bind(now_ms)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

const SQL_INSERT_COMMENT: &str = "INSERT INTO comment \
        (id, thread_id, owner_id, created_at, modified_at, mentions, content) \
   VALUES ($1, $2, $3, \
           to_timestamp($6::double precision / 1000.0), \
           to_timestamp($6::double precision / 1000.0), $4, $5)";

struct Contact {
    fullname: Option<String>,
    email: Option<String>,
    photo_id: Option<Uuid>,
}

async fn contact(executor: &mut sqlx::PgConnection, profile_id: Uuid) -> Result<Contact, Cause> {
    let row = sqlx::query(SQL_PROFILE_CONTACT)
        .bind(profile_id)
        .fetch_optional(&mut *executor)
        .await
        .map_err(db::map_sqlx)?;
    let Some(row) = row else {
        return Ok(Contact {
            fullname: None,
            email: None,
            photo_id: None,
        });
    };
    Ok(Contact {
        fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
        email: row.try_get("email").map_err(db::map_sqlx)?,
        photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
    })
}

fn thread_from_row(row: sqlx::postgres::PgRow) -> Result<CommentThreadRow, Cause> {
    Ok(CommentThreadRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
        owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
        page_id: row.try_get("page_id").map_err(db::map_sqlx)?,
        page_name: row.try_get("page_name").map_err(db::map_sqlx)?,
        frame_id: row.try_get("frame_id").map_err(db::map_sqlx)?,
        seqn: row.try_get("seqn").map_err(db::map_sqlx)?,
        is_resolved: row.try_get("is_resolved").map_err(db::map_sqlx)?,
        participants: decode_participants(row.try_get("participants").map_err(db::map_sqlx)?),
        mentions: row.try_get("mentions").map_err(db::map_sqlx)?,
        position_x: row.try_get("position_x").map_err(db::map_sqlx)?,
        position_y: row.try_get("position_y").map_err(db::map_sqlx)?,
        owner_fullname: row.try_get("owner_fullname").map_err(db::map_sqlx)?,
        owner_email: row.try_get("owner_email").map_err(db::map_sqlx)?,
        owner_photo_id: row.try_get("owner_photo_id").map_err(db::map_sqlx)?,
        team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
        file_name: row.try_get("file_name").map_err(db::map_sqlx)?,
        project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
        content: row.try_get("content").map_err(db::map_sqlx)?,
        count_comments: row.try_get("count_comments").map_err(db::map_sqlx)?,
        count_unread_comments: row.try_get("count_unread_comments").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
        comment_id: None,
    })
}

fn comment_from_row(row: sqlx::postgres::PgRow) -> Result<CommentRow, Cause> {
    Ok(CommentRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        thread_id: row.try_get("thread_id").map_err(db::map_sqlx)?,
        file_id: Some(row.try_get("file_id").map_err(db::map_sqlx)?),
        owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
        owner_fullname: row.try_get("owner_fullname").map_err(db::map_sqlx)?,
        owner_email: row.try_get("owner_email").map_err(db::map_sqlx)?,
        owner_photo_id: row.try_get("owner_photo_id").map_err(db::map_sqlx)?,
        content: row.try_get("content").map_err(db::map_sqlx)?,
        mentions: row.try_get("mentions").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
    })
}

fn decode_participants(text: String) -> Value {
    match transit::decode(&text) {
        Ok(value @ (Value::Set(_) | Value::List(_) | Value::Array(_))) => value,
        Ok(_) => Value::Set(transit::Set::new()),
        Err(error) => {
            tracing::warn!(error = %error, "comment participants are not readable transit");
            Value::Set(transit::Set::new())
        }
    }
}

fn merge_participants(text: String, profile_id: Uuid) -> Value {
    let mut set = match decode_participants(text) {
        Value::Set(set) => set,
        Value::List(items) | Value::Array(items) => items.into_iter().collect(),
        _ => transit::Set::new(),
    };
    set.insert(Value::Uuid(profile_id));
    Value::Set(set)
}

fn sorted(ids: &[Uuid]) -> Vec<Uuid> {
    ids.iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn union(existing: &[Uuid], extra: &[Uuid]) -> Vec<Uuid> {
    existing
        .iter()
        .chain(extra.iter())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn not_found() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}
