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
}
