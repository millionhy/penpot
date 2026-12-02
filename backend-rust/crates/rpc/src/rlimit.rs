//! `app.rpc.rlimit`: rate limits per RPC command.
//!
//! `backend/resources/rlimit.edn` maps one set of command names to a vector of
//! limits, plus a `:default` entry that catches everything else. Each limit is
//! `[:name :strategy "opts"]`:
//!
//! * `:window` uses `"<permits>/<unit>"`, with unit `w`, `d`, `h`, `m` or `s`;
//! * `:bucket` uses `"<capacity>/<rate>/<n><unit>"`, with unit `h`, `m` or `s`.
//!
//! This module ports the file format and the lookup. The counters live beside
//! [`LimitTable`] and run in the router stage.

use std::collections::BTreeMap;
use std::time::Duration;

/// One rate-limit strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// A fixed window: `permits` requests per `window`.
    Window,
    /// A token bucket: `capacity` burst, `rate` tokens per `interval`.
    Bucket,
}

/// One parsed limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitSpec {
    Window {
        name: String,
        permits: u64,
        window: Duration,
    },
    Bucket {
        name: String,
        capacity: u64,
        rate: u64,
        interval: Duration,
    },
}

impl LimitSpec {
    /// The `:name` keyword without the colon.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Window { name, .. } | Self::Bucket { name, .. } => name,
        }
    }

    /// The strategy of this limit.
    #[must_use]
    pub fn strategy(&self) -> Strategy {
        match self {
            Self::Window { .. } => Strategy::Window,
            Self::Bucket { .. } => Strategy::Bucket,
        }
    }
}

/// Parsed `rlimit.edn`.
///
/// Command names drop the `main/` namespace, so `:main/get-file` is looked up
/// as `get-file`, the name the registry uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitTable {
    default: Vec<LimitSpec>,
    by_command: BTreeMap<String, Vec<LimitSpec>>,
}

impl LimitTable {
    /// Parse the EDN subset used by `resources/rlimit.edn`.
    ///
    /// # Errors
    ///
    /// Returns a message when the map, a keyword, a string or a limit tuple is
    /// malformed, or when an entry has no limits.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text);
        parser.skip_trivia();
        parser.skip_metadata();
        parser.skip_trivia();
        parser.expect(b'{')?;
        let mut table = Self::default();
        loop {
            parser.skip_trivia();
            if parser.consume(b'}') {
                break;
            }
            let key = if parser.consume(b'#') {
                parser.expect(b'{')?;
                let mut names = Vec::new();
                loop {
                    parser.skip_trivia();
                    if parser.consume(b'}') {
                        break;
                    }
                    names.push(parser.keyword()?);
                }
                if names.is_empty() {
                    return Err("an empty command set has no meaning".to_owned());
                }
                Key::Set(names)
            } else {
                Key::Default(parser.keyword()?)
            };
            parser.skip_trivia();
            let limits = parser.limit_vector()?;
            if limits.is_empty() {
                return Err("an entry without limits has no meaning".to_owned());
            }
            match key {
                Key::Default(name) if name == "default" => table.default = limits,
                Key::Default(name) => return Err(format!("unknown entry :{name}")),
                Key::Set(names) => {
                    for name in names {
                        table
                            .by_command
                            .insert(normalize_command(&name), limits.clone());
                    }
                }
            }
        }
        parser.skip_trivia();
        if parser.pos != parser.text.len() {
            return Err("trailing data after the limit map".to_owned());
        }
        Ok(table)
    }

    /// Parse a file on disk.
    ///
    /// # Errors
    ///
    /// Returns the I/O or parse error.
    pub fn from_file(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
        Self::parse(&text)
    }

    /// The limits of `command`, or the `:default` entry.
    #[must_use]
    pub fn limits_for(&self, command: &str) -> &[LimitSpec] {
        self.by_command
            .get(command)
            .map_or(self.default.as_slice(), Vec::as_slice)
    }

    /// The `:default` limits.
    #[must_use]
    pub fn default_limits(&self) -> &[LimitSpec] {
        &self.default
    }

    /// Number of commands with their own entry.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_command.len()
    }

    /// Whether no command has its own entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_command.is_empty()
    }
}

enum Key {
    Default(String),
    Set(Vec<String>),
}

fn normalize_command(name: &str) -> String {
    name.strip_prefix("main/").unwrap_or(name).to_owned()
}

fn unit_duration(unit: u8) -> Option<Duration> {
    match unit {
        b'w' => Some(Duration::from_hours(7 * 24)),
        b'd' => Some(Duration::from_hours(24)),
        b'h' => Some(Duration::from_hours(1)),
        b'm' => Some(Duration::from_mins(1)),
        b's' => Some(Duration::from_secs(1)),
        _ => None,
    }
}

fn bucket_unit(unit: u8) -> Option<Duration> {
    match unit {
        b'h' => Some(Duration::from_hours(1)),
        b'm' => Some(Duration::from_mins(1)),
        b's' => Some(Duration::from_secs(1)),
        _ => None,
    }
}

/// `"1000/m"` -> 1000 permits per minute.
fn parse_window(name: &str, opts: &str) -> Result<LimitSpec, String> {
    let (count, unit) = opts
        .split_once('/')
        .ok_or_else(|| format!("window limit {name} is not <count>/<unit>"))?;
    let permits = count
        .parse::<u64>()
        .map_err(|_| format!("window limit {name} has a bad count"))?;
    if permits == 0 {
        return Err(format!("window limit {name} allows nothing"));
    }
    let window = unit
        .as_bytes()
        .first()
        .and_then(|unit| unit_duration(*unit))
        .filter(|_| unit.len() == 1)
        .ok_or_else(|| format!("window limit {name} has a bad unit"))?;
    Ok(LimitSpec::Window {
        name: name.to_owned(),
        permits,
        window,
    })
}

/// `"100/10/15s"` -> burst 100, 10 tokens per 15 seconds.
fn parse_bucket(name: &str, opts: &str) -> Result<LimitSpec, String> {
    let parts: Vec<&str> = opts.split('/').collect();
    let [capacity, rate, interval] = parts.as_slice() else {
        return Err(format!(
            "bucket limit {name} is not <capacity>/<rate>/<unit>"
        ));
    };
    let capacity = capacity
        .parse::<u64>()
        .map_err(|_| format!("bucket limit {name} has a bad capacity"))?;
    let rate = rate
        .parse::<u64>()
        .map_err(|_| format!("bucket limit {name} has a bad rate"))?;
    if capacity == 0 || rate == 0 {
        return Err(format!("bucket limit {name} allows nothing"));
    }
    let bytes = interval.as_bytes();
    let (unit, scale) = bytes
        .split_last()
        .ok_or_else(|| format!("bucket limit {name} has a bad interval"))?;
    let amount = std::str::from_utf8(scale)
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|amount| *amount > 0)
        .ok_or_else(|| format!("bucket limit {name} has a bad interval"))?;
    let base =
        bucket_unit(*unit).ok_or_else(|| format!("bucket limit {name} has a bad interval unit"))?;
    Ok(LimitSpec::Bucket {
        name: name.to_owned(),
        capacity,
        rate,
        interval: base * u32::try_from(amount).unwrap_or(u32::MAX),
    })
}

struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            while matches!(
                self.text.get(self.pos),
                Some(b' ' | b'\n' | b'\r' | b'\t' | b',')
            ) {
                self.pos += 1;
            }
            if self.text.get(self.pos) == Some(&b';') && self.text.get(self.pos + 1) == Some(&b';')
            {
                while self.text.get(self.pos).is_some_and(|byte| *byte != b'\n') {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.text.get(self.pos) == Some(&byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.consume(byte) {
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", byte as char, self.pos))
        }
    }

    /// Drop a `^{...}` metadata map in front of the value.
    fn skip_metadata(&mut self) {
        if self.text.get(self.pos) == Some(&b'^') {
            self.pos += 1;
            self.skip_trivia();
            self.skip_form();
        }
    }

    /// Skip one bracketed or atomic form.
    fn skip_form(&mut self) {
        self.skip_trivia();
        match self.text.get(self.pos) {
            Some(b'{') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.text.len() {
                    match self.text[self.pos] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'"' => {
                            self.pos += 1;
                            self.skip_string_body();
                            continue;
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            Some(b'[') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.text.len() {
                    match self.text[self.pos] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'"' => {
                            self.pos += 1;
                            self.skip_string_body();
                            continue;
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            _ => {
                while self
                    .text
                    .get(self.pos)
                    .is_some_and(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | b','))
                {
                    self.pos += 1;
                }
            }
        }
    }

    fn skip_string_body(&mut self) {
        while let Some(byte) = self.text.get(self.pos) {
            self.pos += 1;
            match byte {
                b'\\' => self.pos += 1,
                b'"' => break,
                _ => {}
            }
        }
    }

    fn keyword(&mut self) -> Result<String, String> {
        self.expect(b':')?;
        let start = self.pos;
        while self.text.get(self.pos).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'/' | b'_' | b'*' | b'?' | b'!')
        }) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("expected a keyword at byte {start}"));
        }
        std::str::from_utf8(&self.text[start..self.pos])
            .map(str::to_owned)
            .map_err(|_| "keyword is not UTF-8".to_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let start = self.pos;
        while let Some(byte) = self.text.get(self.pos) {
            match byte {
                b'"' => {
                    let value = std::str::from_utf8(&self.text[start..self.pos])
                        .map_err(|_| "string is not UTF-8".to_owned())?
                        .to_owned();
                    self.pos += 1;
                    return Ok(value);
                }
                b'\\' => return Err("escapes are not used by rlimit.edn".to_owned()),
                _ => self.pos += 1,
            }
        }
        Err("unterminated string".to_owned())
    }

    fn limit_vector(&mut self) -> Result<Vec<LimitSpec>, String> {
        self.expect(b'[')?;
        let mut limits = Vec::new();
        loop {
            self.skip_trivia();
            if self.consume(b']') {
                break;
            }
            limits.push(self.limit_tuple()?);
        }
        Ok(limits)
    }

    fn limit_tuple(&mut self) -> Result<LimitSpec, String> {
        self.expect(b'[')?;
        self.skip_trivia();
        let name = self.keyword()?;
        self.skip_trivia();
        let strategy = self.keyword()?;
        self.skip_trivia();
        let opts = self.string()?;
        self.skip_trivia();
        self.expect(b']')?;
        match strategy.as_str() {
            "window" => parse_window(&name, &opts),
            "bucket" => parse_bucket(&name, &opts),
            other => Err(format!("limit {name} has unknown strategy :{other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> LimitTable {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("backend")
            .join("resources")
            .join("rlimit.edn");
        LimitTable::from_file(&path.to_string_lossy()).expect("rlimit.edn parses")
    }

    #[test]
    fn parses_the_shipped_config() {
        let table = shipped();
        assert!(table.len() > 60, "only {} commands", table.len());

        assert_eq!(
            table.limits_for("login-with-password"),
            &[LimitSpec::Bucket {
                name: "auth-password".to_owned(),
                capacity: 100,
                rate: 50,
                interval: Duration::from_mins(1),
            }]
        );
        assert_eq!(
            table.limits_for("get-file"),
            &[LimitSpec::Bucket {
                name: "get-file".to_owned(),
                capacity: 180,
                rate: 90,
                interval: Duration::from_mins(1),
            }]
        );
        assert_eq!(
            table.limits_for("get-teams"),
            &[LimitSpec::Bucket {
                name: "get-teams".to_owned(),
                capacity: 5000,
                rate: 2500,
                interval: Duration::from_secs(30),
            }]
        );
        assert_eq!(
            table.default_limits(),
            &[LimitSpec::Window {
                name: "default".to_owned(),
                permits: 200_000,
                window: Duration::from_hours(1),
            }]
        );
        assert_eq!(
            table.limits_for("a-command-without-an-entry"),
            table.default_limits()
        );
    }

    #[test]
    fn window_units_cover_weeks_and_seconds() {
        let table = LimitTable::parse(
            "{:default [[:default :window \"200000/h\"]]\n \
              #{:main/slow} [[:slow :window \"7/w\"]]\n \
              #{:main/fast} [[:fast :window \"5/s\"]]}",
        )
        .expect("table parses");
        assert_eq!(
            table.limits_for("slow"),
            &[LimitSpec::Window {
                name: "slow".to_owned(),
                permits: 7,
                window: Duration::from_hours(168),
            }]
        );
        assert_eq!(
            table.limits_for("fast"),
            &[LimitSpec::Window {
                name: "fast".to_owned(),
                permits: 5,
                window: Duration::from_secs(1),
            }]
        );
    }

    #[test]
    fn comments_and_metadata_are_ignored() {
        let table = LimitTable::parse(
            "^{:refresh \"30s\"}\n\
             {;; a comment\n\
              :default [[:default :window \"10/m\"]]}",
        )
        .expect("table parses");
        assert_eq!(table.len(), 0);
        assert_eq!(table.default_limits().len(), 1);
    }

    #[test]
    fn malformed_limits_are_rejected() {
        assert!(LimitTable::parse("[:default]").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"0/m\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"10/y\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :bucket \"10/5/1w\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :spiral \"10/5/1m\"]]}").is_err());
        assert!(LimitTable::parse("{:default []}").is_err());
        assert!(LimitTable::parse("{#{} [[:x :window \"10/m\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"10/m\"]]} extra").is_err());
    }
}
