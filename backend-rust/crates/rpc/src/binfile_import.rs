//! Interfaces `import-binfile` needs from its adapters.
//!
//! The traits live outside `commands::binfile` so `pg` can implement the
//! write contract without depending on the command module's other imports.

use async_trait::async_trait;
use binfile::{ImportWritePlan, SharedLibraryFile};
use errors::Cause;
use uuid::Uuid;

use crate::commands::files::{FileStore, UploadSessionChunks};

/// The rows `import-binfile` writes after every blob is stored.
///
/// The adapter owns one transaction: a missing project, a duplicate file id
/// or any child-row failure rolls the whole archive back. The storage uploads
/// happen before this call, so a failed transaction leaves only unreferenced
/// blobs for the GC.
#[async_trait]
pub trait BinfileImportStore: Send + Sync {
    /// The live team's `features` column; a missing team is a not-found.
    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause>;

    /// `bfc/find-shared-files-by-slug`: live shared files in the team whose
    /// slugified name equals `slug`. The project name is part of every row.
    async fn shared_files_by_slug(
        &self,
        team_id: Uuid,
        slug: &str,
    ) -> Result<Vec<SharedLibraryFile>, Cause>;

    /// `get-file-permissions`'s `:can-edit`; a missing row is `false`.
    async fn file_can_edit(&self, profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause>;

    /// Insert the files, their main `file_data` blobs, media rows, tagged
    /// thumbnails and library relations in one transaction, then touch the
    /// project.
    async fn write_import(
        &self,
        plan: &ImportWritePlan,
        profile_id: Uuid,
        project_id: Uuid,
        timestamp_ms: i64,
    ) -> Result<(), Cause>;
}

/// Upload-session reads for the `upload-id` branch of the command.
///
/// `FileStore` already exposes the read; this narrow trait keeps the command
/// independent of the rest of the file store and easy to fake in tests.
#[async_trait]
pub trait BinfileImportSessions: Send + Sync {
    async fn session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause>;

    /// Mark a live session consumed after its chunks were assembled.
    async fn consume_session(&self, session_id: Uuid, profile_id: Uuid) -> Result<bool, Cause>;
}

#[async_trait]
impl<T: FileStore + ?Sized> BinfileImportSessions for T {
    async fn session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        FileStore::upload_session_chunks(self, session_id, profile_id).await
    }

    async fn consume_session(&self, session_id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        FileStore::consume_upload_session(self, session_id, profile_id).await
    }
}
