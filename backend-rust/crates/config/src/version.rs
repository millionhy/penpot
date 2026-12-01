//! `app.common.version/parse`, the version string the backend reports.
//!
//! Clojure reads `version.txt` from the classpath and falls back to
//! `"%version%"`, which parses to the develop shape. The Rust port reads
//! `PENPOT_VERSION` first, then `version.txt` in the working directory, then
//! uses `develop`. The parse rules match the Clojure regex
//! `^(([A-Za-z]+)\-?)?((\d+)\.(\d+)\.(\d+))(\-?((RC|DEV)(\d+)?))?(\-?(\d+))?(\-?g(\w+))?$`.

/// One parsed version, with the same nil-able fields as `app.common.version`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Version {
    pub full: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub main: Option<String>,
    pub major: Option<String>,
    pub minor: Option<String>,
    pub patch: Option<String>,
    pub modifier: Option<String>,
    pub commit: Option<String>,
    pub commit_hash: Option<String>,
}

impl Version {
    /// The shape `%version%` and `develop` both parse to.
    #[must_use]
    pub fn develop() -> Self {
        Self {
            full: Some("develop".to_owned()),
            branch: Some("develop".to_owned()),
            base: Some("0.0.0".to_owned()),
            main: Some("0.0".to_owned()),
            major: Some("0".to_owned()),
            minor: Some("0".to_owned()),
            patch: Some("0".to_owned()),
            modifier: None,
            commit: None,
            commit_hash: None,
        }
    }

    /// Parse one version string; `None` when it does not match, like the
    /// Clojure `cond` falling through.
    #[must_use]
    pub fn parse(data: &str) -> Option<Self> {
        if data.starts_with('%') || data == "develop" {
            return Some(Self::develop());
        }

        let mut cursor = Cursor::new(data);
        let branch = cursor.alpha();
        if branch.is_some() {
            let _ = cursor.take('-');
        }
        let major = cursor.digits()?;
        cursor.expect('.')?;
        let minor = cursor.digits()?;
        cursor.expect('.')?;
        let patch = cursor.digits()?;

        let modifier = if cursor.eat_before_word(&["RC", "DEV"]) {
            let name = cursor.alpha()?;
            let suffix = cursor.digits().unwrap_or_default();
            Some(format!("{name}{suffix}"))
        } else {
            None
        };

        let commit = cursor.eat_before_digits();

        let commit_hash = if cursor.eat_before('g') {
            Some(cursor.word()?)
        } else {
            None
        };

        cursor.finish()?;

        let base = format!("{major}.{minor}.{patch}");
        let main = format!("{major}.{minor}");
        Some(Self {
            full: Some(data.to_owned()),
            branch,
            base: Some(base),
            main: Some(main),
            major: Some(major),
            minor: Some(minor),
            patch: Some(patch),
            modifier,
            commit,
            commit_hash,
        })
    }
}

/// The version the running process reports.
#[must_use]
pub fn release_version() -> Version {
    if let Ok(text) = std::env::var("PENPOT_VERSION") {
        let text = text.trim();
        if !text.is_empty() {
            return Version::parse(text).unwrap_or_else(Version::develop);
        }
    }
    if let Ok(text) = std::fs::read_to_string("version.txt") {
        let text = text.trim();
        if !text.is_empty() {
            return Version::parse(text).unwrap_or_else(Version::develop);
        }
    }
    Version::develop()
}

/// A tiny scanner standing in for the Clojure regex groups.
struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str) -> Self {
        Self { rest: text }
    }

    fn alpha(&mut self) -> Option<String> {
        let end = self
            .rest
            .char_indices()
            .take_while(|(_, ch)| ch.is_ascii_alphabetic())
            .map(|(index, ch)| index + ch.len_utf8())
            .last()?;
        let word = self.rest.get(..end)?.to_owned();
        self.rest = self.rest.get(end..)?;
        Some(word)
    }

    fn digits(&mut self) -> Option<String> {
        let end = self
            .rest
            .char_indices()
            .take_while(|(_, ch)| ch.is_ascii_digit())
            .map(|(index, ch)| index + ch.len_utf8())
            .last()?;
        let word = self.rest.get(..end)?.to_owned();
        self.rest = self.rest.get(end..)?;
        Some(word)
    }

    fn word(&mut self) -> Option<String> {
        let end = self
            .rest
            .char_indices()
            .take_while(|(_, ch)| ch.is_ascii_alphanumeric() || *ch == '_')
            .map(|(index, ch)| index + ch.len_utf8())
            .last()?;
        let word = self.rest.get(..end)?.to_owned();
        self.rest = self.rest.get(end..)?;
        Some(word)
    }

    fn take(&mut self, ch: char) -> bool {
        match self.rest.strip_prefix(ch) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, ch: char) -> Option<()> {
        self.take(ch).then_some(())
    }

    /// Consume an optional `-` plus one of `names`.
    fn eat_before_word(&mut self, names: &[&str]) -> bool {
        let trimmed = self.rest.strip_prefix('-').unwrap_or(self.rest);
        if names.iter().any(|name| trimmed.starts_with(name)) {
            self.rest = trimmed;
            true
        } else {
            false
        }
    }

    /// Consume an optional `-` plus digits.
    fn eat_before_digits(&mut self) -> Option<String> {
        let trimmed = self.rest.strip_prefix('-').unwrap_or(self.rest);
        if trimmed.starts_with(|ch: char| ch.is_ascii_digit()) {
            self.rest = trimmed;
            self.digits()
        } else {
            None
        }
    }

    /// Consume an optional `-` plus `ch`.
    fn eat_before(&mut self, ch: char) -> bool {
        let trimmed = self.rest.strip_prefix('-').unwrap_or(self.rest);
        match trimmed.strip_prefix(ch) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn finish(&self) -> Option<()> {
        self.rest.is_empty().then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    #[test]
    fn parses_a_plain_release() {
        let version = Version::parse("2.9.3").expect("parse");
        assert_eq!(version.full.as_deref(), Some("2.9.3"));
        assert_eq!(version.base.as_deref(), Some("2.9.3"));
        assert_eq!(version.main.as_deref(), Some("2.9"));
        assert_eq!(version.major.as_deref(), Some("2"));
        assert_eq!(version.minor.as_deref(), Some("9"));
        assert_eq!(version.patch.as_deref(), Some("3"));
        assert_eq!(version.branch, None);
        assert_eq!(version.modifier, None);
    }

    #[test]
    fn parses_branch_and_modifier() {
        let version = Version::parse("v2.9.0-RC1").expect("parse");
        assert_eq!(version.branch.as_deref(), Some("v"));
        assert_eq!(version.modifier.as_deref(), Some("RC1"));
    }

    #[test]
    fn parses_commit_and_hash() {
        let version = Version::parse("2.9.0-12-gabc123").expect("parse");
        assert_eq!(version.commit.as_deref(), Some("12"));
        assert_eq!(version.commit_hash.as_deref(), Some("abc123"));
    }

    #[test]
    fn placeholder_and_develop_share_the_develop_shape() {
        let placeholder = Version::parse("%version%").expect("parse");
        let develop = Version::parse("develop").expect("parse");
        assert_eq!(placeholder, develop);
        assert_eq!(develop.full.as_deref(), Some("develop"));
    }

    #[test]
    fn rejects_text_outside_the_shape() {
        assert_eq!(Version::parse("nonsense"), None);
        assert_eq!(Version::parse("2.9"), None);
        assert_eq!(Version::parse("2.9.0-"), None);
    }
}
