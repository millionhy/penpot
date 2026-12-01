//! Enabled file features, mirroring
//! `common/src/app/common/features.cljc`.
//!
//! `get-enabled-features` starts from `default-features` and adds the feature
//! each `feature-*` flag names. The default team a new profile gets carries
//! this set, so the two tables have to agree with the CLJC source; the
//! `cljc_tables` test compares both.

use std::collections::BTreeSet;

use crate::FlagSet;

/// `default-features` (sorted).
pub const DEFAULT_FEATURES: &[&str] = &[
    "components/v2",
    "design-tokens/v1",
    "fdata/path-data",
    "fdata/shape-data-type",
    "layout/grid",
    "plugins/runtime",
    "styles/v2",
    "tokens/numeric-input",
    "variants/v1",
];

/// `frontend-only-features` (sorted).
pub const FRONTEND_ONLY_FEATURES: &[&str] = &[
    "plugins/runtime",
    "render-wasm/v1",
    "styles/v2",
    "text-editor-wasm/v1",
    "text-editor/v2",
    "text-editor/v2-html-paste",
    "tokens/numeric-input",
];

/// `supported-features` (sorted): every feature this backend understands.
pub const SUPPORTED_FEATURES: &[&str] = &[
    "components/v2",
    "design-tokens/v1",
    "fdata/objects-map",
    "fdata/path-data",
    "fdata/pointer-map",
    "fdata/shape-data-type",
    "layout/grid",
    "plugins/runtime",
    "render-wasm/v1",
    "styles/v2",
    "text-editor-wasm/v1",
    "text-editor/v2",
    "text-editor/v2-html-paste",
    "tokens/numeric-input",
    "variants/v1",
];

/// `backend-only-features` (sorted).
pub const BACKEND_ONLY_FEATURES: &[&str] = &["fdata/objects-map", "fdata/pointer-map"];

/// `no-migration-features` (sorted).
pub const NO_MIGRATION_FEATURES: &[&str] = &[
    "design-tokens/v1",
    "fdata/objects-map",
    "fdata/path-data",
    "fdata/pointer-map",
    "fdata/shape-data-type",
    "layout/grid",
    "plugins/runtime",
    "render-wasm/v1",
    "styles/v2",
    "text-editor-wasm/v1",
    "text-editor/v2",
    "text-editor/v2-html-paste",
    "tokens/numeric-input",
    "variants/v1",
];

/// `no-team-inheritable-features` (sorted): features a file may carry
/// without copying them into the team row.
pub const NO_TEAM_INHERITABLE_FEATURES: &[&str] = &["fdata/path-data", "fdata/shape-data-type"];

/// `flag->feature`: the feature a `feature-*` flag turns on.
#[must_use]
pub fn feature_for_flag(flag: &str) -> Option<&'static str> {
    match flag {
        "feature-styles-v2" => Some("styles/v2"),
        "feature-fdata-objects-map" => Some("fdata/objects-map"),
        "feature-fdata-pointer-map" => Some("fdata/pointer-map"),
        "feature-plugins" => Some("plugins/runtime"),
        "feature-design-tokens" => Some("design-tokens/v1"),
        "feature-text-editor-v2" => Some("text-editor/v2"),
        "feature-text-editor-v2-html-paste" => Some("text-editor/v2-html-paste"),
        "feature-text-editor-wasm" => Some("text-editor-wasm/v1"),
        "feature-render-wasm" => Some("render-wasm/v1"),
        "feature-variants" => Some("variants/v1"),
        "feature-token-input" => Some("tokens/numeric-input"),
        _ => None,
    }
}

/// `cfeat/get-enabled-features`.
#[must_use]
pub fn enabled_features(flags: &FlagSet) -> BTreeSet<String> {
    let mut features: BTreeSet<String> = DEFAULT_FEATURES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    for flag in flags.iter() {
        if let Some(feature) = feature_for_flag(flag) {
            features.insert(feature.to_owned());
        }
    }
    features
}

/// `cfeat/get-team-enabled-features`.
#[must_use]
pub fn team_enabled_features(flags: &FlagSet, team_features: &[String]) -> BTreeSet<String> {
    team_enabled_from(&enabled_features(flags), team_features)
}

/// `cfeat/get-team-enabled-features` from an already folded global set.
#[must_use]
pub fn team_enabled_from(
    enabled_features: &BTreeSet<String>,
    team_features: &[String],
) -> BTreeSet<String> {
    let mut features: BTreeSet<String> = enabled_features
        .iter()
        .filter(|feature| NO_MIGRATION_FEATURES.contains(&feature.as_str()))
        .cloned()
        .collect();
    features.extend(
        team_features
            .iter()
            .filter(|feature| !feature.starts_with("ephimeral/"))
            .cloned(),
    );
    features
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_add_features_on_top_of_the_defaults() {
        let mut flags = FlagSet::default();
        flags.apply_all([
            "enable-feature-fdata-pointer-map",
            "enable-feature-text-editor-v2",
        ]);
        let features = enabled_features(&flags);
        assert!(features.contains("fdata/path-data"));
        assert!(features.contains("fdata/pointer-map"));
        assert!(features.contains("text-editor/v2"));
    }

    #[test]
    fn unknown_flags_add_nothing() {
        let mut flags = FlagSet::default();
        flags.apply("enable-mcp");
        assert_eq!(
            enabled_features(&flags),
            DEFAULT_FEATURES
                .iter()
                .map(|name| (*name).to_owned())
                .collect()
        );
    }

    #[test]
    fn team_features_keep_migration_features_but_filter_ephemeral_ones() {
        let mut flags = FlagSet::default();
        flags.apply("enable-feature-text-editor-v2");
        let features = team_enabled_features(
            &flags,
            &[
                "migration/example".to_owned(),
                "ephimeral/migration".to_owned(),
            ],
        );
        assert!(features.contains("migration/example"));
        assert!(!features.contains("ephimeral/migration"));
        assert!(features.contains("text-editor/v2"));
        assert!(!features.contains("components/v2"));
    }

    #[test]
    fn feature_sets_match_the_cljc_partitions() {
        assert!(NO_MIGRATION_FEATURES.contains(&"fdata/pointer-map"));
        assert!(NO_MIGRATION_FEATURES.contains(&"text-editor/v2"));
        assert!(NO_MIGRATION_FEATURES.contains(&"layout/grid"));
        assert!(!NO_MIGRATION_FEATURES.contains(&"components/v2"));
        assert!(FRONTEND_ONLY_FEATURES.contains(&"render-wasm/v1"));
        assert!(BACKEND_ONLY_FEATURES.contains(&"fdata/objects-map"));
        assert!(NO_TEAM_INHERITABLE_FEATURES.contains(&"fdata/path-data"));
        assert!(NO_TEAM_INHERITABLE_FEATURES.contains(&"fdata/shape-data-type"));
        assert!(!NO_TEAM_INHERITABLE_FEATURES.contains(&"components/v2"));
    }
}
