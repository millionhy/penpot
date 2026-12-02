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

/// `take-snapshot?` of `app.rpc.commands.files-update`.
///
/// The check runs against the stored row before the new revision lands:
/// the first update with frequency 1, every `every`-th `revn`, or any
/// update older than `timeout_ms` gets a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoSnapshotPolicy {
    pub enabled: bool,
    pub every: i64,
    pub timeout_ms: i64,
}

impl AutoSnapshotPolicy {
    /// Decide from the pre-change row and the transaction clock.
    #[must_use]
    pub fn should_snapshot(&self, revn: i64, modified_at_ms: Option<i64>, now_ms: i64) -> bool {
        if !self.enabled {
            return false;
        }
        // The reference divides by `freq`; clamp so a broken config cannot
        // panic, and treat non-positive values as "every revision".
        let every = self.every.max(1);
        every == 1
            || revn.rem_euclid(every) == 0
            || now_ms.saturating_sub(modified_at_ms.unwrap_or(0)) > self.timeout_ms
    }
}

/// `(str "internal/snapshot/" revn)`.
#[must_use]
pub fn auto_snapshot_label(revn: i64) -> String {
    format!("internal/snapshot/{revn}")
}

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
    /// `file-validation` / `soft-file-validation` flags after
    /// `skip-validate` has been applied to the strict pass.
    pub validation: ValidationMode,
}

/// What to do with the referential integrity pass of `update-file`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one bool per reference flag, kept separate for clarity"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidationMode {
    /// `file-validation`: reject the update on errors.
    pub strict: bool,
    /// `soft-file-validation`: log errors and keep the update.
    pub soft: bool,
    /// `file-schema-validation`: reject on schema errors.
    pub schema_strict: bool,
    /// `soft-file-schema-validation`: log schema errors and keep the update.
    pub schema_soft: bool,
    /// `skip-validate`: bypass the change schema check for repair flows.
    pub skip_changes: bool,
}

/// Whether `update-file` must decode the linked library files.
///
/// `update-file-data!` resolves `get-resolved-file-libraries` before the
/// migration pass, so a pending migration needs the library map even when
/// both validation flags are off. The referential check reuses that same map.
#[must_use]
pub fn libraries_required(validation: ValidationMode, migration: bool) -> bool {
    migration || validation.strict || validation.soft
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

/// Object storage sink for `file-data-backend = "storage"`.
#[async_trait]
pub trait FileDataWriter: Send + Sync {
    /// `sto/put-object!` into the `file-data` bucket.
    async fn put_file_data(&self, file_id: Uuid, data: Vec<u8>) -> Result<Uuid, String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000_000;
    const HOUR: i64 = 60 * 60 * 1000;

    fn policy() -> AutoSnapshotPolicy {
        AutoSnapshotPolicy {
            enabled: true,
            every: 5,
            timeout_ms: 3 * HOUR,
        }
    }

    #[test]
    fn disabled_flag_never_snapshots() {
        let policy = AutoSnapshotPolicy {
            enabled: false,
            every: 1,
            timeout_ms: 0,
        };
        assert!(!policy.should_snapshot(5, Some(NOW), NOW));
    }

    #[test]
    fn libraries_load_for_a_pending_migration_without_validation() {
        assert!(libraries_required(ValidationMode::default(), true));
    }

    #[test]
    fn libraries_load_for_either_validation_flag() {
        let strict = ValidationMode {
            strict: true,
            ..ValidationMode::default()
        };
        let soft = ValidationMode {
            soft: true,
            ..ValidationMode::default()
        };
        assert!(libraries_required(strict, false));
        assert!(libraries_required(soft, false));
    }

    #[test]
    fn libraries_are_skipped_when_current_and_unvalidated() {
        assert!(!libraries_required(ValidationMode::default(), false));
    }

    #[test]
    fn frequency_one_snapshots_every_revision() {
        let policy = AutoSnapshotPolicy {
            every: 1,
            ..policy()
        };
        assert!(policy.should_snapshot(1, Some(NOW), NOW));
        assert!(policy.should_snapshot(7, Some(NOW), NOW));
    }

    #[test]
    fn frequency_hits_multiples_of_revn() {
        let policy = policy();
        assert!(policy.should_snapshot(10, Some(NOW), NOW));
        assert!(policy.should_snapshot(0, Some(NOW), NOW));
        assert!(!policy.should_snapshot(11, Some(NOW), NOW));
    }

    #[test]
    fn timeout_snapshots_stale_files_only() {
        let policy = policy();
        assert!(policy.should_snapshot(3, Some(NOW - 3 * HOUR - 1), NOW));
        // The reference uses a strict `>`; the boundary stays false.
        assert!(!policy.should_snapshot(3, Some(NOW - 3 * HOUR), NOW));
    }

    #[test]
    fn missing_modified_at_counts_as_stale() {
        assert!(policy().should_snapshot(3, None, NOW));
    }

    #[test]
    fn zero_or_negative_frequency_snapshots_every_revision() {
        for every in [0, -5] {
            let policy = AutoSnapshotPolicy { every, ..policy() };
            assert!(policy.should_snapshot(7, Some(NOW), NOW));
        }
    }

    #[test]
    fn label_uses_the_pre_change_revision() {
        assert_eq!(auto_snapshot_label(0), "internal/snapshot/0");
        assert_eq!(auto_snapshot_label(42), "internal/snapshot/42");
    }
}
