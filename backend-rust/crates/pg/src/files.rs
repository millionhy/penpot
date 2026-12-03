//! File metadata writes, the public file probe and the team trash
//! (M22/M23).
//!
//! The permission query restates `sql:file-permissions` from
//! `app.binfile.common`: the file, team and project relations are folded into
//! one `is-owner` / `is-admin` / `can-edit` triple. The writes restate
//! `rename-file` and `delete-file` from `app.rpc.commands.files` and
//! `move-files` from `app.rpc.commands.management`.
//!
//! `delete-file` and `move-files` own one transaction each, because Clojure
//! marks `::db/transaction true` and touches several rows. A soft-deleted file
//! is not renamed and not reported by `get-file-info`; Clojure reaches the
//! same result for the probe and, unlike its bare `db/update!`, this adapter
//! refuses to rename a dead row.
//!
//! The trash queries restate `sql:team-deleted-files` and the bulk restore /
//! permanent-delete transactions. Restoring clears the same six child tables
//! as Clojure and brings their projects back as well.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::files::{
    ChunkReservation, DeletedFileAudit, DeletedFileRow, FileBlobStore, FileBundleRow, FileCopy,
    FileDataBackend, FileEtagRow, FileFragmentRow, FileInfoRow, FileLibraryCounts,
    FileLibraryRelation, FileMediaObjectRow, FileProjectRow, FileSharedRow, FileStore,
    ObjectThumbnailRow, RenamedFile, SetFileSharedOutcome, UploadSessionChunks,
};
use rpc::commands::projects::RoleFlags;
use rpc::commands::shares::ShareStore;
use rpc::commands::viewer::ShareLinkRow;
use rpc::file_update::FileDataWriter;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::library::{self, AbsorbSource};
use crate::task;

/// Lock the live file and its main data row for a read-time migration write.
const SQL_LOCK_READ_MIGRATION: &str = "SELECT f.version, \
        COALESCE((SELECT array_agg(fm.name ORDER BY fm.created_at) \
                    FROM file_migration AS fm \
                   WHERE fm.file_id = f.id), '{}'::text[]) AS migrations, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        COALESCE(fd.metadata::text, '{}') AS metadata, \
        (extract(epoch FROM f.modified_at) * 1000)::bigint AS modified_at_ms \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL \
  FOR UPDATE OF f";

/// `fmg/migrate-file` only bumps `version` and the feature set on the file
/// row; the rest of the record is untouched.
const SQL_UPDATE_READ_MIGRATION: &str = "UPDATE file SET version = $2, features = $3 WHERE id = $1";

/// `fmigr/upsert-migrations!` used by read migrations and file copies.
const SQL_INSERT_FILE_MIGRATIONS: &str = "INSERT INTO file_migration (file_id, name) \
 SELECT $1, unnest($2::text[]) \
 ON CONFLICT DO NOTHING";

/// `sql:file-permissions`, folded like `get-file-permissions`.
/// `teams/get-team`'s owner-derived `:subscription` for a file's team.
pub(crate) const SQL_FILE_SUBSCRIPTION: &str = "SELECT jsonb_build_object( \
                'type', COALESCE(op.props->'~:subscription'->>'~:type', 'professional'), \
                'status', CASE COALESCE(op.props->'~:subscription'->>'~:type', 'professional') \
                            WHEN 'professional' THEN 'active' \
                            ELSE COALESCE(op.props->'~:subscription'->>'~:status', 'incomplete') \
                          END)::text AS subscription \
          FROM file AS f \
          JOIN project AS p ON (p.id = f.project_id) \
          JOIN team_profile_rel AS tpr \
            ON (tpr.team_id = p.team_id AND tpr.is_owner IS true) \
          JOIN profile AS op ON (op.id = tpr.profile_id) \
         WHERE f.id = $1 \
           AND f.deleted_at IS NULL \
         LIMIT 1";

pub(crate) const SQL_FILE_PERMISSIONS: &str = "WITH perms AS ( \
        SELECT COALESCE(fpr.is_owner, false) AS is_owner, \
               COALESCE(fpr.is_admin, false) AS is_admin, \
               COALESCE(fpr.can_edit, false) AS can_edit \
          FROM file_profile_rel AS fpr \
         WHERE fpr.file_id = $1 \
           AND fpr.profile_id = $2 \
        UNION ALL \
        SELECT COALESCE(tpr.is_owner, false), \
               COALESCE(tpr.is_admin, false), \
               COALESCE(tpr.can_edit, false) \
          FROM team_profile_rel AS tpr \
          JOIN project AS p ON (p.team_id = tpr.team_id) \
          JOIN file AS f ON (p.id = f.project_id) \
         WHERE f.id = $1 \
           AND tpr.profile_id = $2 \
        UNION ALL \
        SELECT COALESCE(ppr.is_owner, false), \
               COALESCE(ppr.is_admin, false), \
               COALESCE(ppr.can_edit, false) \
          FROM project_profile_rel AS ppr \
          JOIN file AS f ON (f.project_id = ppr.project_id) \
         WHERE f.id = $1 \
           AND ppr.profile_id = $2 \
    ) \
    SELECT count(*) AS row_count, \
           COALESCE(bool_or(is_owner), false) AS is_owner, \
           COALESCE(bool_or(is_admin), false) AS is_admin, \
           COALESCE(bool_or(can_edit), false) AS can_edit \
      FROM perms";

/// One `share_link` row without the deprecated `flags` column.
const SQL_SHARE_LINK: &str = "SELECT id, file_id, owner_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        pages, who_comment, who_inspect \
   FROM share_link \
  WHERE id = $1";

/// `create-share-link` insert.
const SQL_INSERT_SHARE_LINK: &str = "INSERT INTO share_link \
        (id, file_id, owner_id, who_comment, who_inspect, pages) \
   VALUES ($1, $2, $3, $4, $5, $6) \
  RETURNING id, file_id, owner_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        pages, who_comment, who_inspect";

/// `sql:get-files` of `move-files`.
const SQL_FILE_PROJECTS: &str = "SELECT id, project_id FROM file WHERE id = ANY($1)";

/// `sql:files-with-data` of `app.binfile.common`, folded to one live file.
const SQL_FILE_BUNDLE: &str = "SELECT f.id, \
        f.project_id, \
        p.team_id, \
        (extract(epoch FROM f.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM f.modified_at) * 1000)::bigint AS modified_at_ms, \
        CASE WHEN f.deleted_at IS NULL THEN NULL \
             ELSE (extract(epoch FROM f.deleted_at) * 1000)::bigint END AS deleted_at_ms, \
        f.name, \
        COALESCE(f.is_shared, false) AS is_shared, \
        COALESCE(f.has_media_trimmed, false) AS has_media_trimmed, \
        COALESCE(f.revn, 0)::bigint AS revn, \
        COALESCE(f.vern, 0) AS vern, \
        f.version, \
        CASE WHEN f.ignore_sync_until IS NULL THEN NULL \
             ELSE (extract(epoch FROM f.ignore_sync_until) * 1000)::bigint END \
             AS ignore_sync_until_ms, \
        COALESCE(f.comment_thread_seqn, 0)::bigint AS comment_thread_seqn, \
        f.features, \
        COALESCE((SELECT array_agg(fm.name ORDER BY fm.created_at) \
                    FROM file_migration AS fm \
                   WHERE fm.file_id = f.id), '{}'::text[]) AS migrations, \
        t.features AS team_features, \
        COALESCE(fd.backend, 'legacy-db') AS backend, \
        COALESCE(fd.metadata::text, '{}') AS metadata, \
        fd.metadata->>'storage-ref-id' AS storage_ref_id, \
        CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
             THEN f.data ELSE fd.data END AS data \
   FROM file AS f \
   LEFT JOIN file_data AS fd ON (fd.file_id = f.id AND fd.id = f.id) \
   JOIN project AS p ON (p.id = f.project_id) \
   JOIN team AS t ON (t.id = p.team_id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL";

/// The minimal live row used by the `get-file` conditional `ETag`.
const SQL_FILE_ETAG: &str = "SELECT \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms, \
        COALESCE(revn, 0)::bigint AS revn, \
        COALESCE(vern, 0) AS vern \
   FROM file \
  WHERE id = $1 \
    AND deleted_at IS NULL";

/// `get-object-thumbnails` filtered by the frame object ids (M56).
const SQL_FILE_OBJECT_THUMBNAILS: &str = "SELECT object_id, media_id \
   FROM file_tagged_object_thumbnail \
  WHERE file_id = $1 \
    AND object_id = ANY($2) \
    AND deleted_at IS NULL";

/// `get-object-thumbnails`, with an optional tag filter (M57).
const SQL_FILE_OBJECT_THUMBNAILS_BY_TAG: &str = "SELECT object_id, media_id \
   FROM file_tagged_object_thumbnail \
  WHERE file_id = $1 \
    AND ($2::text IS NULL OR tag = $2::text) \
    AND deleted_at IS NULL";

/// `sql:get-file-object-thumbnail`, minus the tag (M58).
const SQL_OBJECT_THUMBNAIL_FOR_DELETE: &str = "SELECT tag, media_id \
   FROM file_tagged_object_thumbnail \
  WHERE file_id = $1 \
    AND object_id = $2 \
  ORDER BY tag \
  LIMIT 1 \
    FOR UPDATE";

/// `delete-file-object-thumbnails!`, one statement with RETURNING (M58).
const SQL_DELETE_OBJECT_THUMBNAILS: &str = "UPDATE file_tagged_object_thumbnail \
      SET deleted_at = now() \
    WHERE object_id = ANY($1::text[]) \
      AND deleted_at IS NULL \
RETURNING media_id";

/// `sto/touch-object!`; the storage GC re-checks touched rows.
const SQL_TOUCH_STORAGE_OBJECTS: &str =
    "UPDATE storage_object SET touched_at = now() WHERE id = ANY($1::uuid[])";

/// `create-file-thumbnail` includes soft-deleted files, like
/// `get-file :include-deleted? true`.
const SQL_FILE_EXISTS: &str = "SELECT 1 FROM file WHERE id = $1";

/// `db/get* :file-thumbnail` with `::db/remove-deleted false` and
/// `::sql/for-update true` (M60).
const SQL_FILE_THUMBNAIL_FOR_UPDATE: &str =
    "SELECT media_id FROM file_thumbnail WHERE file_id = $1 AND revn = $2 FOR UPDATE";

/// `create-file-thumbnail` insert-or-update. `deleted_at` follows the file.
const SQL_UPSERT_FILE_THUMBNAIL: &str = "INSERT INTO file_thumbnail \
        (file_id, revn, created_at, updated_at, deleted_at, props, media_id) \
 SELECT f.id, $2, \
        to_timestamp($3::bigint::double precision / 1000.0), \
        to_timestamp($3::bigint::double precision / 1000.0), \
        f.deleted_at, $5::text::jsonb, $4 \
   FROM file AS f \
  WHERE f.id = $1 \
 ON CONFLICT (file_id, revn) DO UPDATE \
    SET media_id = EXCLUDED.media_id, \
        updated_at = EXCLUDED.updated_at, \
        deleted_at = EXCLUDED.deleted_at, \
        props = EXCLUDED.props \
 RETURNING file_id";

/// `sql:get-file-object-thumbnail`, the write path's row lock (M61).
const SQL_OBJECT_THUMBNAIL_FOR_UPDATE: &str = "SELECT media_id \
   FROM file_tagged_object_thumbnail \
  WHERE file_id = $1 AND object_id = $2 AND tag = $3 \
    FOR UPDATE";

/// `sql:create-file-object-thumbnail`: insert, or update the existing
/// `(file-id, tag, object-id)` row and return it.
const SQL_UPSERT_OBJECT_THUMBNAIL: &str = "INSERT INTO file_tagged_object_thumbnail \
        (file_id, object_id, tag, media_id, deleted_at) \
 SELECT f.id, $2, $3, $4, f.deleted_at \
   FROM file AS f \
  WHERE f.id = $1 \
 ON CONFLICT (file_id, tag, object_id) DO UPDATE \
    SET updated_at = to_timestamp($5::bigint::double precision / 1000.0), \
        media_id = EXCLUDED.media_id, \
        deleted_at = EXCLUDED.deleted_at \
 RETURNING file_id, object_id, tag, media_id, \
           (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
           CASE WHEN updated_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM updated_at) * 1000)::bigint END \
                AS updated_at_ms, \
           CASE WHEN deleted_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END \
                AS deleted_at_ms";

/// `db/get-by-id :file-media-object` (M62).
const SQL_FILE_MEDIA_OBJECT: &str = "SELECT id, file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        CASE WHEN deleted_at IS NULL THEN NULL \
             ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END \
             AS deleted_at_ms, \
        name, width, height, mtype, is_local, media_id, thumbnail_id \
   FROM file_media_object \
  WHERE id = $1 \
    AND deleted_at IS NULL";

/// `db/insert! :file-media-object` of `clone-file-media-object` (M62).
const SQL_CLONE_FILE_MEDIA_OBJECT: &str = "INSERT INTO file_media_object \
        (id, file_id, is_local, name, media_id, thumbnail_id, width, height, mtype) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
 RETURNING id, file_id, \
           (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
           CASE WHEN deleted_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END \
                AS deleted_at_ms, \
           name, width, height, mtype, is_local, media_id, thumbnail_id";

/// `sql:create-file-media-object` of `upload-file-media-object` (M64): the
/// `DO UPDATE` keeps `created_at` and makes PostgreSQL return the row.
const SQL_INSERT_FILE_MEDIA_OBJECT: &str = "INSERT INTO file_media_object \
        (id, file_id, is_local, name, media_id, thumbnail_id, width, height, mtype) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
    ON CONFLICT (id) DO UPDATE SET created_at = file_media_object.created_at \
 RETURNING id, file_id, \
           (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
           CASE WHEN deleted_at IS NULL THEN NULL \
                ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END \
                AS deleted_at_ms, \
           name, width, height, mtype, is_local, media_id, thumbnail_id";

/// `sql:get-file-media` of `duplicate-file` (M94).
const SQL_FILE_MEDIA_OBJECTS: &str = "SELECT id, file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        CASE WHEN deleted_at IS NULL THEN NULL \
             ELSE (extract(epoch FROM deleted_at) * 1000)::bigint END \
             AS deleted_at_ms, \
        name, width, height, mtype, is_local, media_id, thumbnail_id \
   FROM file_media_object \
  WHERE id = ANY($1) \
    AND deleted_at IS NULL";

/// `bfc/insert-file!` for `duplicate-file` (M94).
const SQL_INSERT_DUPLICATED_FILE: &str = "INSERT INTO file \
        (id, project_id, name, revn, vern, version, is_shared, features, \
         has_media_trimmed, comment_thread_seqn, created_at, modified_at) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, \
         to_timestamp($11::bigint::double precision / 1000.0), \
         to_timestamp($11::bigint::double precision / 1000.0))";

const SQL_INSERT_DUPLICATED_DATA: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'db', $2::jsonb, $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0))";

const SQL_INSERT_DUPLICATED_STORAGE: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'storage', $2::jsonb, NULL, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0))";

const SQL_INSERT_DUPLICATED_FRAGMENT: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $2, 'fragment', 'db', $3::jsonb, $4, \
         to_timestamp($5::bigint::double precision / 1000.0), \
         to_timestamp($5::bigint::double precision / 1000.0))";

const SQL_INSERT_DUPLICATED_FRAGMENT_STORAGE: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, metadata, data, created_at, modified_at) \
 VALUES ($1, $2, 'fragment', 'storage', $3::jsonb, NULL, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0))";

const SQL_FILE_LIBRARY_RELATIONS: &str = "SELECT flr.library_file_id, \
        (extract(epoch FROM fls.synced_at) * 1000)::bigint AS synced_at_ms \
   FROM file_library_rel flr \
   LEFT JOIN file_library_sync fls \
     ON fls.file_id = flr.file_id \
    AND fls.library_file_id = flr.library_file_id \
  WHERE flr.file_id = $1 \
  ORDER BY flr.library_file_id";

const SQL_INSERT_DUPLICATED_LIBRARY: &str = "INSERT INTO file_library_rel \
        (file_id, library_file_id) VALUES ($1, $2)";

const SQL_INSERT_DUPLICATED_LIBRARY_SYNC: &str = "INSERT INTO file_library_sync \
        (file_id, library_file_id, synced_at) VALUES ($1, $2, \
        to_timestamp($3::bigint::double precision / 1000.0)) \
 ON CONFLICT (file_id, library_file_id) \
 DO UPDATE SET synced_at = EXCLUDED.synced_at";

const SQL_INSERT_DUPLICATED_MEDIA: &str = "INSERT INTO file_media_object \
        (id, file_id, is_local, name, media_id, thumbnail_id, width, height, \
         mtype, created_at) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
         to_timestamp($10::bigint::double precision / 1000.0))";

/// `create-file-role!` with the `:owner` flags.
const SQL_INSERT_OWNER: &str = "INSERT INTO file_profile_rel \
        (file_id, profile_id, is_owner, is_admin, can_edit, \
         created_at, modified_at) \
 VALUES ($1, $2, true, true, true, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0))";

/// `files/get-minimal-file` excludes soft-deleted rows (M64).
const SQL_LIVE_FILE_EXISTS: &str = "SELECT 1 FROM file WHERE id = $1 AND deleted_at IS NULL";

/// `db/update! :file` right after the media insert (M64).
const SQL_TOUCH_FILE_METADATA: &str = "UPDATE file \
        SET modified_at = to_timestamp($2::bigint::double precision / 1000.0), \
            has_media_trimmed = false \
      WHERE id = $1";

/// `db/insert! :upload-session` of `create-upload-session` (M66).
const SQL_INSERT_UPLOAD_SESSION: &str =
    "INSERT INTO upload_session (id, profile_id, total_chunks) VALUES ($1, $2, $3)";

const SQL_COUNT_UPLOAD_SESSIONS: &str =
    "SELECT count(*) FROM upload_session WHERE profile_id = $1 AND deleted_at IS NULL";

/// `db/get ... :for-update true` of `check-upload-chunk-slot`.
const SQL_LOCK_UPLOAD_SESSION: &str = "SELECT total_chunks, \
            (deleted_at IS NOT NULL) AS consumed \
       FROM upload_session \
      WHERE id = $1 AND profile_id = $2 \
        FOR UPDATE";

const SQL_UPLOAD_CHUNK_SLOT: &str =
    "SELECT 1 FROM upload_session_chunk WHERE session_id = $1 AND chunk_index = $2";

const SQL_INSERT_UPLOAD_CHUNK_SLOT: &str =
    "INSERT INTO upload_session_chunk (session_id, object_id, chunk_index) VALUES ($1, NULL, $2)";

/// `sql:link-upload-session-chunk`.
const SQL_LINK_UPLOAD_CHUNK: &str = "UPDATE upload_session_chunk \
        SET object_id = $1 \
      WHERE session_id = $2 \
        AND chunk_index = $3 \
        AND object_id IS NULL";

/// Drop one reservation after a failed chunk write.
const SQL_DELETE_UPLOAD_CHUNK: &str =
    "DELETE FROM upload_session_chunk WHERE session_id = $1 AND chunk_index = $2";

/// Session ownership and state for `assemble-file-media-object`.
const SQL_UPLOAD_SESSION_STATE: &str = "SELECT total_chunks, \
            (deleted_at IS NOT NULL) AS consumed \
       FROM upload_session \
      WHERE id = $1 AND profile_id = $2";

/// Stored, valid chunk objects in assembly order.
const SQL_UPLOAD_SESSION_CHUNKS: &str = "SELECT so.id, so.size \
   FROM upload_session_chunk AS usc \
   JOIN storage_object AS so ON (so.id = usc.object_id) \
  WHERE usc.session_id = $1 \
    AND so.deleted_at IS NULL \
    AND so.status = 'valid' \
  ORDER BY usc.chunk_index ASC";

/// Consume one live session owned by the caller.
const SQL_CONSUME_UPLOAD_SESSION: &str = "UPDATE upload_session \
       SET deleted_at = now() \
     WHERE id = $1 AND profile_id = $2 AND deleted_at IS NULL \
 RETURNING id";

/// One `file_data` pointer fragment.
const SQL_FILE_FRAGMENT: &str = "SELECT id, file_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        COALESCE(backend, 'db') AS backend, \
        metadata->>'storage-ref-id' AS storage_ref_id, \
        data \
   FROM file_data \
  WHERE file_id = $1 \
    AND id = $2 \
    AND type = 'fragment' \
    AND deleted_at IS NULL";

/// `sql:file-stats-library-counts`.
const SQL_FILE_STATS_LIBRARY_COUNTS: &str = "SELECT \
        (SELECT COUNT(*) \
           FROM file_library_rel AS flr \
           JOIN file AS fl ON (fl.id = flr.library_file_id) \
          WHERE flr.file_id = $1 \
            AND (fl.deleted_at IS NULL OR fl.deleted_at > now())) \
            AS library_count, \
        (SELECT COUNT(*) \
           FROM file_library_rel AS flr \
           JOIN file AS fl ON (fl.id = flr.file_id) \
          WHERE flr.library_file_id = $1 \
            AND (fl.deleted_at IS NULL OR fl.deleted_at > now())) \
            AS referenced_by_count";

/// `sql:move-files`.
const SQL_MOVE_FILES: &str = "UPDATE file SET project_id = $1 WHERE id = ANY($2)";

/// Row lock used by `set-file-shared`.
const SQL_FILE_SHARED_STATE: &str = "SELECT id, project_id, name, is_shared \
   FROM file \
  WHERE id = $1 \
    AND deleted_at IS NULL \
    FOR UPDATE";

const SQL_FILE_MARK_SHARED: &str = "UPDATE file \
        SET is_shared = $2, \
            modified_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 \
        AND deleted_at IS NULL";

const SQL_FILE_DROP_LIBRARY_LINKS: &str = "DELETE FROM file_library_rel \
  WHERE library_file_id = $1";

/// `mark-file-deleted` first locks the row, then optionally absorbs the
/// library before touching any relation.
const SQL_LOCK_FILE_FOR_DELETE: &str = "SELECT id, COALESCE(is_shared, false) AS is_shared \
   FROM file \
  WHERE id = $1 \
    AND deleted_at IS NULL \
    FOR UPDATE";

/// `sql:delete-broken-relations`.
pub(crate) const SQL_DELETE_BROKEN_RELATIONS: &str = "WITH broken AS ( \
        SELECT flr.file_id, flr.library_file_id \
          FROM file_library_rel AS flr \
          JOIN file AS f ON (flr.file_id = f.id) \
          JOIN project AS p ON (f.project_id = p.id) \
          JOIN file AS lf ON (flr.library_file_id = lf.id) \
          JOIN project AS lp ON (lf.project_id = lp.id) \
         WHERE p.id = ANY($1) \
           AND lp.team_id != p.team_id \
    ) \
    DELETE FROM file_library_rel AS rel \
     USING broken AS br \
     WHERE rel.file_id = br.file_id \
       AND rel.library_file_id = br.library_file_id";

/// `sql:team-deleted-files`.
const SQL_TEAM_DELETED_FILES: &str = "WITH deleted_files AS ( \
        SELECT f.id, f.revn, f.vern, f.project_id, f.created_at, \
               f.modified_at, f.name, \
               f.deleted_at AS will_be_deleted_at, \
               ft.media_id AS thumbnail_id, \
               row_number() OVER (PARTITION BY f.project_id \
                                  ORDER BY f.modified_at DESC) AS row_num, \
               p.team_id \
          FROM file AS f \
          JOIN project AS p ON (p.id = f.project_id) \
          LEFT JOIN file_thumbnail AS ft ON (ft.file_id = f.id \
                                             AND ft.revn = f.revn) \
         WHERE p.team_id = $1 \
           AND (p.deleted_at > to_timestamp($2::bigint::double precision / 1000.0) \
                OR f.deleted_at > to_timestamp($2::bigint::double precision / 1000.0)) \
    ) \
    SELECT id, revn, vern, project_id, \
           (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
           (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms, \
           name, \
           (extract(epoch FROM will_be_deleted_at) * 1000)::bigint \
               AS will_be_deleted_at_ms, \
           thumbnail_id, row_num, team_id \
      FROM deleted_files \
     ORDER BY modified_at DESC";

/// `sql:get-delete-team-files-candidates`.
const SQL_DELETE_TEAM_FILES_CANDIDATES: &str = "SELECT f.id \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
   JOIN team AS t ON (t.id = p.team_id) \
  WHERE t.deleted_at IS NULL \
    AND t.id = $1 \
    AND f.id = ANY($2)";

/// `sql:resolve-editable-files`.
const SQL_RESTORE_FILES_CANDIDATES: &str = "SELECT f.id, f.project_id \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
   JOIN team AS t ON (t.id = p.team_id) \
  WHERE t.deleted_at IS NULL \
    AND t.id = $1 \
    AND f.id = ANY($2)";

/// PostgreSQL file store.
#[derive(Clone)]
pub struct PgFileStore {
    database: Database,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    file_data_writer: Option<Arc<dyn FileDataWriter>>,
    file_data_backend: FileDataBackend,
}

impl PgFileStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self {
            database,
            blob_store: None,
            file_data_writer: None,
            file_data_backend: FileDataBackend::Db,
        }
    }

    /// Attach the blob reader, writer and target backend used when
    /// `absorb-library` rewrites consumer files.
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

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }
}

/// Insert one prepared `FileCopy` on a caller-owned transaction. Shared by
/// `duplicate-file` and `duplicate-project`, so a project copy commits its
/// project row and every file row together.
pub(crate) async fn insert_file_copy(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    copy: &FileCopy,
    backend: FileDataBackend,
    writer: Option<&dyn FileDataWriter>,
) -> Result<(), Cause> {
    sqlx::query(SQL_INSERT_DUPLICATED_FILE)
        .bind(copy.id)
        .bind(copy.project_id)
        .bind(&copy.name)
        .bind(copy.revn)
        .bind(copy.vern)
        .bind(copy.version)
        .bind(copy.is_shared)
        .bind(&copy.features)
        .bind(copy.has_media_trimmed)
        .bind(copy.comment_thread_seqn)
        .bind(copy.now_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    if !copy.migrations.is_empty() {
        sqlx::query(SQL_INSERT_FILE_MIGRATIONS)
            .bind(copy.id)
            .bind(&copy.migrations)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
    }
    match backend {
        FileDataBackend::Storage => {
            let Some(writer) = writer else {
                return Err(Cause::other(
                    "storage-backed file data has no configured writer",
                ));
            };
            let object_id = writer
                .put_file_data(copy.id, copy.data.clone())
                .await
                .map_err(Cause::other)?;
            sqlx::query(SQL_INSERT_DUPLICATED_STORAGE)
                .bind(copy.id)
                .bind(crate::file_update::metadata_with_storage_ref(
                    &copy.metadata,
                    object_id,
                ))
                .bind(copy.now_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        FileDataBackend::Db | FileDataBackend::LegacyDb => {
            sqlx::query(SQL_INSERT_DUPLICATED_DATA)
                .bind(copy.id)
                .bind(&copy.metadata)
                .bind(&copy.data)
                .bind(copy.now_ms)
                .execute(&mut **tx)
                .await
                .map_err(db::map_sqlx)?;
        }
    }
    insert_file_fragments(tx, copy, backend, writer).await?;
    if let Some(profile_id) = copy.profile_id {
        sqlx::query(SQL_INSERT_OWNER)
            .bind(copy.id)
            .bind(profile_id)
            .bind(copy.now_ms)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
    }
    for library in &copy.libraries {
        sqlx::query(SQL_INSERT_DUPLICATED_LIBRARY)
            .bind(copy.id)
            .bind(library.library_file_id)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_INSERT_DUPLICATED_LIBRARY_SYNC)
            .bind(copy.id)
            .bind(library.library_file_id)
            .bind(library.synced_at_ms.unwrap_or(copy.now_ms))
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
    }
    for media in &copy.media {
        sqlx::query(SQL_INSERT_DUPLICATED_MEDIA)
            .bind(media.id)
            .bind(copy.id)
            .bind(media.is_local)
            .bind(&media.name)
            .bind(media.media_id)
            .bind(media.thumbnail_id)
            .bind(media.width)
            .bind(media.height)
            .bind(&media.mtype)
            .bind(copy.now_ms)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;
    }
    Ok(())
}

async fn insert_file_fragments(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    copy: &FileCopy,
    backend: FileDataBackend,
    writer: Option<&dyn FileDataWriter>,
) -> Result<(), Cause> {
    for fragment in &copy.fragments {
        match backend {
            FileDataBackend::Storage => {
                let Some(writer) = writer else {
                    return Err(Cause::other(
                        "storage-backed file data has no configured writer",
                    ));
                };
                let object_id = writer
                    .put_file_data(fragment.id, fragment.data.clone())
                    .await
                    .map_err(Cause::other)?;
                sqlx::query(SQL_INSERT_DUPLICATED_FRAGMENT_STORAGE)
                    .bind(fragment.id)
                    .bind(copy.id)
                    .bind(crate::file_update::metadata_with_storage_ref(
                        "{}", object_id,
                    ))
                    .bind(copy.now_ms)
                    .execute(&mut **tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
            FileDataBackend::Db | FileDataBackend::LegacyDb => {
                sqlx::query(SQL_INSERT_DUPLICATED_FRAGMENT)
                    .bind(fragment.id)
                    .bind(copy.id)
                    .bind("{}")
                    .bind(&fragment.data)
                    .bind(copy.now_ms)
                    .execute(&mut **tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
        }
    }
    Ok(())
}

#[async_trait]
impl FileStore for PgFileStore {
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

    async fn team_subscription(
        &self,
        file_id: Uuid,
    ) -> Result<Option<rpc::logical_deletion::TeamSubscription>, Cause> {
        let row = sqlx::query(SQL_FILE_SUBSCRIPTION)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row
            .and_then(|row| {
                row.try_get::<Option<String>, _>("subscription")
                    .ok()
                    .flatten()
            })
            .and_then(|raw| rpc::logical_deletion::TeamSubscription::parse(&raw)))
    }

    async fn file_projects(&self, ids: &[Uuid]) -> Result<Vec<FileProjectRow>, Cause> {
        let rows = sqlx::query(SQL_FILE_PROJECTS)
            .bind(ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| FileProjectRow {
                id: row.get("id"),
                project_id: row.get("project_id"),
            })
            .collect())
    }

    async fn file_features(&self, ids: &[Uuid]) -> Result<Vec<Vec<String>>, Cause> {
        let rows = sqlx::query("SELECT features FROM file WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.iter()
            .map(|row| {
                let features: Option<Vec<String>> =
                    row.try_get("features").map_err(db::map_sqlx)?;
                Ok(features.unwrap_or_default())
            })
            .collect()
    }

    async fn rename_file(
        &self,
        file_id: Uuid,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<RenamedFile>, Cause> {
        let row = sqlx::query(
            "UPDATE file \
                SET name = $2, \
                    modified_at = to_timestamp($3::bigint::double precision / 1000.0) \
              WHERE id = $1 \
                AND deleted_at IS NULL \
          RETURNING id, project_id, name, \
                    (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
                    (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms",
        )
        .bind(file_id)
        .bind(name)
        .bind(now_ms)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(RenamedFile {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
                name: row.try_get("name").map_err(db::map_sqlx)?,
                created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
                modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn set_file_shared(
        &self,
        file_id: Uuid,
        is_shared: bool,
        now_ms: i64,
    ) -> Result<Option<SetFileSharedOutcome>, Cause> {
        let mut tx = self.database.begin().await?;
        let Some(row) = sqlx::query(SQL_FILE_SHARED_STATE)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
        else {
            return Ok(None);
        };
        let id: Uuid = row.try_get("id").map_err(db::map_sqlx)?;
        let project_id: Uuid = row.try_get("project_id").map_err(db::map_sqlx)?;
        let name: String = row.try_get("name").map_err(db::map_sqlx)?;
        let current: bool = row.try_get("is_shared").map_err(db::map_sqlx)?;

        if current == is_shared {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(Some(SetFileSharedOutcome::Unchanged(FileSharedRow {
                id,
                project_id,
                name,
                is_shared: current,
            })));
        }

        if current {
            if library::has_consumers(&mut tx, file_id).await? {
                library::absorb_library(
                    &mut tx,
                    AbsorbSource {
                        blobs: self.blob_store.as_deref(),
                        writer: self.file_data_writer.as_deref(),
                        backend: self.file_data_backend,
                    },
                    file_id,
                    now_ms,
                )
                .await?;
            }
            sqlx::query(SQL_FILE_DROP_LIBRARY_LINKS)
                .bind(file_id)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }

        sqlx::query(SQL_FILE_MARK_SHARED)
            .bind(file_id)
            .bind(is_shared)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(Some(SetFileSharedOutcome::Updated(FileSharedRow {
            id,
            project_id,
            name,
            is_shared,
        })))
    }

    async fn delete_file(
        &self,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<Option<DeletedFileAudit>, Cause> {
        let mut tx = self.database.begin().await?;
        let Some(row) = sqlx::query(SQL_LOCK_FILE_FOR_DELETE)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
        else {
            return Ok(None);
        };
        let is_shared: bool = row.try_get("is_shared").map_err(db::map_sqlx)?;
        if is_shared && library::has_consumers(&mut tx, file_id).await? {
            library::absorb_library(
                &mut tx,
                AbsorbSource {
                    blobs: self.blob_store.as_deref(),
                    writer: self.file_data_writer.as_deref(),
                    backend: self.file_data_backend,
                },
                file_id,
                now_ms,
            )
            .await?;
        }
        let row = sqlx::query(
            "UPDATE file \
                SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
              WHERE id = $1 \
          RETURNING project_id, name, \
                    (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
                    (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms",
        )
        .bind(file_id)
        .bind(deleted_at_ms)
        .fetch_one(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        sqlx::query("DELETE FROM file_library_rel WHERE library_file_id = $1")
            .bind(file_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        task::enqueue_delete_object(&mut tx, "file", file_id, deleted_at_ms, now_ms, queue)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(Some(DeletedFileAudit {
            project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
        }))
    }

    async fn move_files(
        &self,
        file_ids: &[Uuid],
        project_id: Uuid,
        source_projects: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;

        sqlx::query(SQL_MOVE_FILES)
            .bind(project_id)
            .bind(file_ids)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let mut affected = source_projects.to_vec();
        affected.push(project_id);
        sqlx::query(SQL_DELETE_BROKEN_RELATIONS)
            .bind(&affected)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        // The destination is the most recent project; each source follows ten
        // milliseconds later, matching the `ct/plus` loop.
        let mut modified_at_ms = now_ms;
        for id in std::iter::once(project_id).chain(source_projects.iter().copied()) {
            sqlx::query(
                "UPDATE project \
                    SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
                  WHERE id = $1",
            )
            .bind(id)
            .bind(modified_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
            modified_at_ms = modified_at_ms.saturating_add(10);
        }

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn file_info(&self, file_id: Uuid) -> Result<Option<FileInfoRow>, Cause> {
        let row = sqlx::query(
            "SELECT id FROM file \
              WHERE id = $1 \
                AND deleted_at IS NULL",
        )
        .bind(file_id)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(row.map(|row| FileInfoRow { id: row.get("id") }))
    }

    async fn file_exists(&self, file_id: Uuid) -> Result<bool, Cause> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM file WHERE id = $1)")
            .bind(file_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)
    }

    async fn file_team_id(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        sqlx::query_scalar(
            "SELECT p.team_id \
               FROM file AS f \
              INNER JOIN project AS p ON (p.id = f.project_id) \
              WHERE f.id = $1 \
                AND f.deleted_at IS NULL \
                AND p.deleted_at IS NULL",
        )
        .bind(file_id)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)
    }

    async fn file_etag(&self, file_id: Uuid) -> Result<Option<FileEtagRow>, Cause> {
        let row = sqlx::query(SQL_FILE_ETAG)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(FileEtagRow {
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            revn: row.try_get("revn").map_err(db::map_sqlx)?,
            vern: row.try_get("vern").map_err(db::map_sqlx)?,
        }))
    }

    async fn file_bundle(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause> {
        let row = sqlx::query(SQL_FILE_BUNDLE)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        let migrations: Option<Vec<String>> = row.try_get("migrations").map_err(db::map_sqlx)?;
        let team_features: Option<Vec<String>> =
            row.try_get("team_features").map_err(db::map_sqlx)?;
        Ok(Some(FileBundleRow {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            project_id: row.try_get("project_id").map_err(db::map_sqlx)?,
            team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            deleted_at_ms: row.try_get("deleted_at_ms").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            is_shared: row.try_get("is_shared").map_err(db::map_sqlx)?,
            has_media_trimmed: row.try_get("has_media_trimmed").map_err(db::map_sqlx)?,
            revn: row.try_get("revn").map_err(db::map_sqlx)?,
            vern: row.try_get("vern").map_err(db::map_sqlx)?,
            version: row.try_get("version").map_err(db::map_sqlx)?,
            ignore_sync_until_ms: row.try_get("ignore_sync_until_ms").map_err(db::map_sqlx)?,
            comment_thread_seqn: row.try_get("comment_thread_seqn").map_err(db::map_sqlx)?,
            features: features.unwrap_or_default(),
            migrations: migrations.unwrap_or_default(),
            team_features: team_features.unwrap_or_default(),
            backend: FileDataBackend::parse(&backend)?,
            metadata: row.try_get("metadata").map_err(db::map_sqlx)?,
            data: row.try_get("data").map_err(db::map_sqlx)?,
            storage_ref_id: row.try_get("storage_ref_id").map_err(db::map_sqlx)?,
        }))
    }

    /// `bfc/get-file-libraries`: the recursive relation walk used by the
    /// read-migration pass.
    async fn file_library_ids(&self, file_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        rpc::commands::libraries::LibraryStore::library_dependencies(self, &[file_id]).await
    }

    /// Direct library edges with their sync timestamps, used by the file
    /// copy so a duplicated project links its own copies.
    async fn file_library_relations(
        &self,
        file_id: Uuid,
    ) -> Result<Vec<FileLibraryRelation>, Cause> {
        let rows = sqlx::query(SQL_FILE_LIBRARY_RELATIONS)
            .bind(file_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(FileLibraryRelation {
                    library_file_id: row.try_get("library_file_id").map_err(db::map_sqlx)?,
                    synced_at_ms: row.try_get("synced_at_ms").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    /// `bfc/get-file` mutates the file when it applies migrations. Clojure
    /// calls `update-file!` inside the same connection; here the file row,
    /// its migration rows and the main blob move in one transaction.
    async fn persist_read_migration(
        &self,
        file_id: Uuid,
        data: &Value,
        version: i32,
        migrations: &[String],
        features: &[String],
    ) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(SQL_LOCK_READ_MIGRATION)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(false);
        };
        let stored_version: Option<i32> = row.try_get("version").map_err(db::map_sqlx)?;
        let stored_migrations: Vec<String> = row.try_get("migrations").map_err(db::map_sqlx)?;
        if !rpc::file_migrations::need_migration(stored_version.map(i64::from), &stored_migrations)
        {
            // A concurrent request already migrated the file.
            return Ok(false);
        }
        let metadata: String = row.try_get("metadata").map_err(db::map_sqlx)?;
        let modified_at_ms: i64 = row.try_get("modified_at_ms").map_err(db::map_sqlx)?;
        let blob = fdata::encode(data, &fdata::Limits::default()).map_err(|error| {
            Cause::other(format!(
                "the migrated file data could not be encoded: {error}"
            ))
        })?;
        sqlx::query(SQL_UPDATE_READ_MIGRATION)
            .bind(file_id)
            .bind(version)
            .bind(features)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if !migrations.is_empty() {
            sqlx::query(SQL_INSERT_FILE_MIGRATIONS)
                .bind(file_id)
                .bind(migrations)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        match self.file_data_backend {
            FileDataBackend::Storage => {
                let Some(writer) = self.file_data_writer.as_ref() else {
                    return Err(Cause::other(
                        "storage-backed file data has no configured writer",
                    ));
                };
                let object_id = writer
                    .put_file_data(file_id, blob)
                    .await
                    .map_err(Cause::other)?;
                sqlx::query(crate::file_update::SQL_UPSERT_STORAGE_FILE_DATA)
                    .bind(file_id)
                    .bind(crate::file_update::metadata_with_storage_ref(
                        &metadata, object_id,
                    ))
                    .bind(modified_at_ms)
                    .execute(&mut *tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
            FileDataBackend::Db | FileDataBackend::LegacyDb => {
                sqlx::query(crate::file_update::SQL_UPSERT_FILE_DATA)
                    .bind(file_id)
                    .bind(crate::file_update::metadata_without_storage_ref(&metadata))
                    .bind(blob)
                    .bind(modified_at_ms)
                    .execute(&mut *tx)
                    .await
                    .map_err(db::map_sqlx)?;
            }
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }

    async fn file_object_thumbnails(
        &self,
        file_id: Uuid,
        object_ids: &[String],
    ) -> Result<BTreeMap<String, Uuid>, Cause> {
        if object_ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let rows = sqlx::query(SQL_FILE_OBJECT_THUMBNAILS)
            .bind(file_id)
            .bind(object_ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut thumbnails = BTreeMap::new();
        for row in rows {
            let object_id: String = row.try_get("object_id").map_err(db::map_sqlx)?;
            let media_id: Option<Uuid> = row.try_get("media_id").map_err(db::map_sqlx)?;
            if let Some(media_id) = media_id {
                thumbnails.insert(object_id, media_id);
            }
        }
        Ok(thumbnails)
    }

    async fn file_object_thumbnails_by_tag(
        &self,
        file_id: Uuid,
        tag: Option<&str>,
    ) -> Result<BTreeMap<String, Uuid>, Cause> {
        let rows = sqlx::query(SQL_FILE_OBJECT_THUMBNAILS_BY_TAG)
            .bind(file_id)
            .bind(tag)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut thumbnails = BTreeMap::new();
        for row in rows {
            let object_id: String = row.try_get("object_id").map_err(db::map_sqlx)?;
            let media_id: Option<Uuid> = row.try_get("media_id").map_err(db::map_sqlx)?;
            if let Some(media_id) = media_id {
                thumbnails.insert(object_id, media_id);
            }
        }
        Ok(thumbnails)
    }

    async fn delete_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
    ) -> Result<Option<Uuid>, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(SQL_OBJECT_THUMBNAIL_FOR_DELETE)
            .bind(file_id)
            .bind(object_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        };
        let tag: String = row.try_get("tag").map_err(db::map_sqlx)?;
        let media_id: Option<Uuid> = row.try_get("media_id").map_err(db::map_sqlx)?;
        if let Some(media_id) = media_id {
            sqlx::query(SQL_TOUCH_STORAGE_OBJECTS)
                .bind(vec![media_id])
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        sqlx::query(
            "UPDATE file_tagged_object_thumbnail \
                SET deleted_at = now() \
              WHERE file_id = $1 \
                AND object_id = $2 \
                AND tag = $3",
        )
        .bind(file_id)
        .bind(object_id)
        .bind(tag)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(media_id)
    }

    async fn delete_object_thumbnails(&self, object_ids: &[String]) -> Result<Vec<Uuid>, Cause> {
        if object_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self.database.begin().await?;
        let rows = sqlx::query(SQL_DELETE_OBJECT_THUMBNAILS)
            .bind(object_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let mut media_ids = Vec::with_capacity(rows.len());
        for row in rows {
            let media_id: Option<Uuid> = row.try_get("media_id").map_err(db::map_sqlx)?;
            if let Some(media_id) = media_id {
                media_ids.push(media_id);
            }
        }
        if !media_ids.is_empty() {
            sqlx::query(SQL_TOUCH_STORAGE_OBJECTS)
                .bind(&media_ids)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(media_ids)
    }

    async fn upsert_file_thumbnail(
        &self,
        file_id: Uuid,
        revn: i64,
        media_id: Uuid,
        props: &Value,
        now_ms: i64,
    ) -> Result<Option<()>, Cause> {
        let mut tx = self.database.begin().await?;
        let file = sqlx::query(SQL_FILE_EXISTS)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if file.is_none() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        }

        let existing = sqlx::query(SQL_FILE_THUMBNAIL_FOR_UPDATE)
            .bind(file_id)
            .bind(revn)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if let Some(row) = existing {
            let previous: Option<Uuid> = row.try_get("media_id").map_err(db::map_sqlx)?;
            match previous {
                Some(previous) if previous != media_id => {
                    sqlx::query(SQL_TOUCH_STORAGE_OBJECTS)
                        .bind(vec![previous])
                        .execute(&mut *tx)
                        .await
                        .map_err(db::map_sqlx)?;
                }
                Some(_) | None => {}
            }
        }

        sqlx::query(SQL_UPSERT_FILE_THUMBNAIL)
            .bind(file_id)
            .bind(revn)
            .bind(now_ms)
            .bind(media_id)
            .bind(transit::encode_verbose(props))
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(Some(()))
    }

    async fn upsert_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
        tag: &str,
        media_id: Uuid,
        now_ms: i64,
    ) -> Result<Option<ObjectThumbnailRow>, Cause> {
        let mut tx = self.database.begin().await?;
        let file = sqlx::query(SQL_FILE_EXISTS)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if file.is_none() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        }

        let existing = sqlx::query(SQL_OBJECT_THUMBNAIL_FOR_UPDATE)
            .bind(file_id)
            .bind(object_id)
            .bind(tag)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let previous: Option<Uuid> = match existing {
            Some(row) => row.try_get("media_id").map_err(db::map_sqlx)?,
            None => None,
        };

        let row = sqlx::query(SQL_UPSERT_OBJECT_THUMBNAIL)
            .bind(file_id)
            .bind(object_id)
            .bind(tag)
            .bind(media_id)
            .bind(now_ms)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let row = ObjectThumbnailRow {
            file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
            object_id: row.try_get("object_id").map_err(db::map_sqlx)?,
            tag: row.try_get("tag").map_err(db::map_sqlx)?,
            media_id: row.try_get("media_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            updated_at_ms: row.try_get("updated_at_ms").map_err(db::map_sqlx)?,
            deleted_at_ms: row.try_get("deleted_at_ms").map_err(db::map_sqlx)?,
        };
        tx.commit().await.map_err(db::map_sqlx)?;

        match previous {
            Some(previous) if previous != media_id => {
                sqlx::query(SQL_TOUCH_STORAGE_OBJECTS)
                    .bind(vec![previous])
                    .execute(self.database.pool())
                    .await
                    .map_err(db::map_sqlx)?;
            }
            Some(_) | None => {}
        }
        Ok(Some(row))
    }

    async fn file_media_object(&self, id: Uuid) -> Result<Option<FileMediaObjectRow>, Cause> {
        let row = sqlx::query(SQL_FILE_MEDIA_OBJECT)
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(media_object_from_row).transpose()
    }

    async fn file_media_objects(&self, ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(SQL_FILE_MEDIA_OBJECTS)
            .bind(ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter().map(media_object_from_row).collect()
    }

    async fn duplicate_file(&self, copy: FileCopy) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        insert_file_copy(
            &mut tx,
            &copy,
            self.file_data_backend,
            self.file_data_writer.as_deref(),
        )
        .await?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn clone_file_media_object(
        &self,
        source: &FileMediaObjectRow,
        target_file_id: Uuid,
        is_local: bool,
    ) -> Result<FileMediaObjectRow, Cause> {
        let row = sqlx::query(SQL_CLONE_FILE_MEDIA_OBJECT)
            .bind(Uuid::new_v4())
            .bind(target_file_id)
            .bind(is_local)
            .bind(&source.name)
            .bind(source.media_id)
            .bind(source.thumbnail_id)
            .bind(source.width)
            .bind(source.height)
            .bind(&source.mtype)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        media_object_from_row(row)
    }

    #[allow(clippy::too_many_arguments, reason = "one row, one call")]
    async fn insert_file_media_object(
        &self,
        file_id: Uuid,
        is_local: bool,
        name: &str,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: &str,
        now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause> {
        let mut tx = self.database.begin().await?;
        let file = sqlx::query(SQL_LIVE_FILE_EXISTS)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if file.is_none() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        }
        let row = sqlx::query(SQL_INSERT_FILE_MEDIA_OBJECT)
            .bind(Uuid::new_v4())
            .bind(file_id)
            .bind(is_local)
            .bind(name)
            .bind(media_id)
            .bind(thumbnail_id)
            .bind(width)
            .bind(height)
            .bind(mtype)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_TOUCH_FILE_METADATA)
            .bind(file_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        media_object_from_row(row).map(Some)
    }

    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        let Some(row) = sqlx::query(SQL_UPLOAD_SESSION_STATE)
            .bind(session_id)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?
        else {
            return Ok(UploadSessionChunks::NotFound);
        };
        let total_chunks: i32 = row.try_get("total_chunks").map_err(db::map_sqlx)?;
        let consumed: bool = row.try_get("consumed").map_err(db::map_sqlx)?;
        if consumed {
            return Ok(UploadSessionChunks::Consumed);
        }
        let chunks = sqlx::query(SQL_UPLOAD_SESSION_CHUNKS)
            .bind(session_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?
            .into_iter()
            .map(|row| {
                Ok((
                    row.try_get("id").map_err(db::map_sqlx)?,
                    row.try_get("size").map_err(db::map_sqlx)?,
                ))
            })
            .collect::<Result<Vec<(Uuid, i64)>, Cause>>()?;
        let found = i32::try_from(chunks.len()).unwrap_or(i32::MAX);
        if found != total_chunks {
            return Ok(UploadSessionChunks::MissingChunks {
                expected: total_chunks,
                found,
            });
        }
        Ok(UploadSessionChunks::Ready {
            total_chunks,
            chunks,
        })
    }

    async fn consume_upload_session(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_CONSUME_UPLOAD_SESSION)
            .bind(session_id)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row.is_some())
    }

    #[allow(clippy::too_many_arguments, reason = "one row, one call")]
    async fn insert_file_media_object_from_session(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
        file_id: Uuid,
        is_local: bool,
        name: &str,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: &str,
        now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause> {
        let mut tx = self.database.begin().await?;
        let file = sqlx::query(SQL_LIVE_FILE_EXISTS)
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if file.is_none() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        }
        let consumed = sqlx::query(SQL_CONSUME_UPLOAD_SESSION)
            .bind(session_id)
            .bind(profile_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if consumed.is_none() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(None);
        }
        let row = sqlx::query(SQL_INSERT_FILE_MEDIA_OBJECT)
            .bind(Uuid::new_v4())
            .bind(file_id)
            .bind(is_local)
            .bind(name)
            .bind(media_id)
            .bind(thumbnail_id)
            .bind(width)
            .bind(height)
            .bind(mtype)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_TOUCH_FILE_METADATA)
            .bind(file_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        media_object_from_row(row).map(Some)
    }

    async fn create_upload_session(
        &self,
        id: Uuid,
        profile_id: Uuid,
        total_chunks: i32,
    ) -> Result<(), Cause> {
        sqlx::query(SQL_INSERT_UPLOAD_SESSION)
            .bind(id)
            .bind(profile_id)
            .bind(total_chunks)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn count_upload_sessions(&self, profile_id: Uuid) -> Result<i64, Cause> {
        sqlx::query_scalar(SQL_COUNT_UPLOAD_SESSIONS)
            .bind(profile_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)
    }

    async fn reserve_upload_chunk(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
        index: i64,
        size: i64,
        max_chunk_size: usize,
    ) -> Result<ChunkReservation, Cause> {
        let mut tx = self.database.begin().await?;
        let Some(row) = sqlx::query(SQL_LOCK_UPLOAD_SESSION)
            .bind(session_id)
            .bind(profile_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
        else {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(ChunkReservation::SessionNotFound);
        };
        let total_chunks: i32 = row.try_get("total_chunks").map_err(db::map_sqlx)?;
        let consumed: bool = row.try_get("consumed").map_err(db::map_sqlx)?;
        if consumed {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(ChunkReservation::Consumed);
        }
        let Some(index) = i32::try_from(index)
            .ok()
            .filter(|index| (0..total_chunks).contains(index))
        else {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(ChunkReservation::IndexOutOfRange { total_chunks });
        };
        let max_size = i64::try_from(max_chunk_size).unwrap_or(i64::MAX);
        if size > max_size {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(ChunkReservation::TooLarge);
        }
        let occupied = sqlx::query(SQL_UPLOAD_CHUNK_SLOT)
            .bind(session_id)
            .bind(index)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if occupied.is_some() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(ChunkReservation::AlreadyExists);
        }
        sqlx::query(SQL_INSERT_UPLOAD_CHUNK_SLOT)
            .bind(session_id)
            .bind(index)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(ChunkReservation::Reserved {
            total_chunks,
            index,
        })
    }

    async fn link_upload_chunk(
        &self,
        session_id: Uuid,
        index: i32,
        object_id: Uuid,
    ) -> Result<bool, Cause> {
        let result = sqlx::query(SQL_LINK_UPLOAD_CHUNK)
            .bind(object_id)
            .bind(session_id)
            .bind(index)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(result.rows_affected() > 0)
    }

    async fn delete_upload_chunk(&self, session_id: Uuid, index: i32) -> Result<(), Cause> {
        sqlx::query(SQL_DELETE_UPLOAD_CHUNK)
            .bind(session_id)
            .bind(index)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn file_fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause> {
        let row = sqlx::query(SQL_FILE_FRAGMENT)
            .bind(file_id)
            .bind(fragment_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
        Ok(Some(FileFragmentRow {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            backend: FileDataBackend::parse(&backend)?,
            data: row.try_get("data").map_err(db::map_sqlx)?,
            storage_ref_id: row.try_get("storage_ref_id").map_err(db::map_sqlx)?,
        }))
    }

    async fn share_link_scope(
        &self,
        share_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, Cause> {
        let row = sqlx::query("SELECT pages FROM share_link WHERE id = $1 AND file_id = $2")
            .bind(share_id)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let pages: Option<Vec<Uuid>> = row.try_get("pages").map_err(db::map_sqlx)?;
        Ok(Some(pages.unwrap_or_default()))
    }

    async fn file_library_counts(&self, file_id: Uuid) -> Result<FileLibraryCounts, Cause> {
        let row = sqlx::query(SQL_FILE_STATS_LIBRARY_COUNTS)
            .bind(file_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(FileLibraryCounts {
            library_count: row.try_get("library_count").map_err(db::map_sqlx)?,
            referenced_by_count: row.try_get("referenced_by_count").map_err(db::map_sqlx)?,
        })
    }

    async fn team_deleted_files(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<DeletedFileRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_DELETED_FILES)
            .bind(team_id)
            .bind(now_ms)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| DeletedFileRow {
                id: row.get("id"),
                revn: row.get("revn"),
                vern: row.get("vern"),
                project_id: row.get("project_id"),
                created_at_ms: row.get("created_at_ms"),
                modified_at_ms: row.get("modified_at_ms"),
                name: row.get("name"),
                will_be_deleted_at_ms: row.get("will_be_deleted_at_ms"),
                thumbnail_id: row.get("thumbnail_id"),
                row_num: row.get("row_num"),
                team_id: row.get("team_id"),
            })
            .collect())
    }

    async fn permanently_delete_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
        request_at_ms: i64,
        queue: &str,
    ) -> Result<Vec<Uuid>, Cause> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self.database.begin().await?;
        let rows = sqlx::query(SQL_DELETE_TEAM_FILES_CANDIDATES)
            .bind(team_id)
            .bind(ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let candidates: Vec<Uuid> = rows.into_iter().map(|row| row.get("id")).collect();

        for file_id in &candidates {
            sqlx::query(
                "UPDATE file \
                    SET deleted_at = \
                        to_timestamp($2::bigint::double precision / 1000.0) \
                  WHERE id = $1",
            )
            .bind(file_id)
            .bind(request_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
            task::enqueue_delete_object(
                &mut tx,
                "file",
                *file_id,
                request_at_ms,
                request_at_ms,
                queue,
            )
            .await
            .map_err(db::map_sqlx)?;
        }

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(candidates)
    }

    async fn restore_deleted_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, Cause> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self.database.begin().await?;
        let rows = sqlx::query(SQL_RESTORE_FILES_CANDIDATES)
            .bind(team_id)
            .bind(ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let files: Vec<Uuid> = rows.iter().map(|row| row.get("id")).collect();
        if files.is_empty() {
            tx.commit().await.map_err(db::map_sqlx)?;
            return Ok(files);
        }
        let mut projects: Vec<Uuid> = rows.iter().map(|row| row.get("project_id")).collect();
        projects.sort_unstable();
        projects.dedup();

        sqlx::query(
            "UPDATE file SET deleted_at = NULL, has_media_trimmed = false \
              WHERE id = ANY($1)",
        )
        .bind(&files)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        for sql in [
            "UPDATE file_media_object SET deleted_at = NULL WHERE file_id = ANY($1)",
            "UPDATE file_change SET deleted_at = NULL WHERE file_id = ANY($1)",
            "UPDATE file_data SET deleted_at = NULL WHERE file_id = ANY($1)",
            "UPDATE file_thumbnail SET deleted_at = NULL WHERE file_id = ANY($1)",
            "UPDATE file_tagged_object_thumbnail SET deleted_at = NULL \
              WHERE file_id = ANY($1)",
        ] {
            sqlx::query(sql)
                .bind(&files)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        sqlx::query("UPDATE project SET deleted_at = NULL WHERE id = ANY($1)")
            .bind(&projects)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(files)
    }
}

#[async_trait]
impl ShareStore for PgFileStore {
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        <Self as FileStore>::file_permissions(self, profile_id, file_id).await
    }

    async fn share_link(&self, id: Uuid) -> Result<Option<ShareLinkRow>, Cause> {
        let row = sqlx::query(SQL_SHARE_LINK)
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.as_ref().map(share_link_row).transpose()
    }

    async fn create_share_link(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        who_comment: &str,
        who_inspect: &str,
        pages: &[Uuid],
    ) -> Result<ShareLinkRow, Cause> {
        let row = sqlx::query(SQL_INSERT_SHARE_LINK)
            .bind(Uuid::new_v4())
            .bind(file_id)
            .bind(profile_id)
            .bind(who_comment)
            .bind(who_inspect)
            .bind(pages)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        share_link_row(&row)
    }

    async fn delete_share_link(&self, id: Uuid) -> Result<(), Cause> {
        sqlx::query("DELETE FROM share_link WHERE id = $1")
            .bind(id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn share_link_row(row: &sqlx::postgres::PgRow) -> Result<ShareLinkRow, Cause> {
    let pages: Option<Vec<Uuid>> = row.try_get("pages").map_err(db::map_sqlx)?;
    Ok(ShareLinkRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
        owner_id: row.try_get("owner_id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        pages: pages.unwrap_or_default(),
        who_comment: row.try_get("who_comment").map_err(db::map_sqlx)?,
        who_inspect: row.try_get("who_inspect").map_err(db::map_sqlx)?,
    })
}

fn media_object_from_row(row: sqlx::postgres::PgRow) -> Result<FileMediaObjectRow, Cause> {
    Ok(FileMediaObjectRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        deleted_at_ms: row.try_get("deleted_at_ms").map_err(db::map_sqlx)?,
        name: row.try_get("name").map_err(db::map_sqlx)?,
        width: row.try_get("width").map_err(db::map_sqlx)?,
        height: row.try_get("height").map_err(db::map_sqlx)?,
        mtype: row.try_get("mtype").map_err(db::map_sqlx)?,
        is_local: row.try_get("is_local").map_err(db::map_sqlx)?,
        media_id: row.try_get("media_id").map_err(db::map_sqlx)?,
        thumbnail_id: row.try_get("thumbnail_id").map_err(db::map_sqlx)?,
    })
}
