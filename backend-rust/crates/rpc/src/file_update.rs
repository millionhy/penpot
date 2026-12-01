//! Interfaces `update-file` needs from its PostgreSQL adapter.
//!
//! The adapter owns the transaction: it locks the file row, decodes the
//! latest main blob, applies the changes, bumps `revn`, writes `file_data`,
//! `file`, `file_change` and the project timestamp, then returns the stored
//! revision and every change row the caller lagged behind.

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

/// One `update-file` write.
#[derive(Debug, Clone, PartialEq)]
pub struct FileUpdateInput {
    pub file_id: Uuid,
    pub profile_id: Uuid,
    pub session_id: Uuid,
    /// The revision the client applied its changes to.
    pub incoming_revn: i64,
    /// `file.vern` the client loaded.
    pub expected_vern: i32,
    /// The final `file.features` set.
    pub features: Vec<String>,
    /// When set, `team.features` is replaced in the same transaction.
    pub team_features: Option<Vec<String>>,
    pub changes: Vec<Value>,
    pub timestamp_ms: i64,
}

/// One `file_change` row newer than the caller's revision.
#[derive(Debug, Clone, PartialEq)]
pub struct LaggedChange {
    pub id: Uuid,
    pub revn: i64,
    pub file_id: Uuid,
    pub session_id: Uuid,
    pub changes: Value,
}

/// What `update-file` answers.
#[derive(Debug, Clone, PartialEq)]
pub struct FileUpdateResult {
    /// The stored revision before this commit, which is what the Clojure
    /// command returns to the client.
    pub revn: i64,
    pub lagged: Vec<LaggedChange>,
}

#[async_trait]
pub trait FileUpdateStore: Send + Sync {
    async fn write_update(&self, input: FileUpdateInput) -> Result<FileUpdateResult, Cause>;
}
