//! Typed decoding of the v3 file document.
//!
//! `files/<id>.json` carries the file row fields plus `options` and
//! `tokens-source`. `app.binfile.v3/read-file` fills `revn`, `created-at`
//! and `modified-at` with defaults before validation. This module mirrors
//! those defaults; the remaining document kinds stay JSON until the
//! schema-driven shape decoder lands.

use chrono::DateTime;
use serde_json::Value as Json;
use uuid::Uuid;

/// Default `revn` for a file imported without one.
pub const DEFAULT_REVN: i64 = 1;

/// The decoded `files/<id>.json` document.
#[derive(Debug, Clone, PartialEq)]
pub struct FileDoc {
    pub id: Uuid,
    pub name: String,
    pub revn: i64,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub vern: Option<i32>,
    pub version: Option<i64>,
    pub features: Vec<String>,
    pub is_shared: Option<bool>,
    pub has_media_trimmed: Option<bool>,
    pub migrations: Vec<String>,
    pub options: Option<Json>,
    pub tokens_source: Option<Uuid>,
}

/// The decoded `files/<id>/pages/<page>.json` document.
///
/// `objects` lives in separate shape documents and is assembled by the
/// importer. `index` orders pages; the remaining fields stay JSON until the
/// schema-driven page decoder lands.
#[derive(Debug, Clone, PartialEq)]
pub struct PageDoc {
    pub id: Uuid,
    pub name: String,
    pub index: i64,
    pub fields: serde_json::Map<String, Json>,
}

/// A document that does not match the expected shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentError {
    /// The bytes are not a JSON object.
    Json,
    /// A required field is missing.
    Missing(&'static str),
    /// A field has the wrong JSON type.
    InvalidType(&'static str),
    /// A field is not a UUID.
    InvalidUuid(&'static str),
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json => write!(formatter, "document is not a json object"),
            Self::Missing(field) => write!(formatter, "document is missing {field}"),
            Self::InvalidType(field) => write!(formatter, "document {field} has the wrong type"),
            Self::InvalidUuid(field) => write!(formatter, "document {field} is not a uuid"),
        }
    }
}

impl std::error::Error for DocumentError {}

impl FileDoc {
    /// Decode `files/<id>.json`.
    ///
    /// `timestamp_ms` replaces a missing `created-at` or `modified-at`, as
    /// `read-file` does with the import timestamp.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when the document is not an object or a
    /// required field is missing or malformed.
    pub fn parse(bytes: &[u8], timestamp_ms: i64) -> Result<Self, DocumentError> {
        let value: Json = serde_json::from_slice(bytes).map_err(|_| DocumentError::Json)?;
        Self::from_json(&value, timestamp_ms)
    }

    /// Decode an already parsed document.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when a required field is missing or
    /// malformed.
    pub fn from_json(value: &Json, timestamp_ms: i64) -> Result<Self, DocumentError> {
        let object = value.as_object().ok_or(DocumentError::Json)?;
        let id = uuid_field(object, &["id"])?;
        let name = string_field(object, &["name"])?.to_owned();
        let revn = optional_i64(object, &["revn"])?.unwrap_or(DEFAULT_REVN);
        let created_at_ms =
            optional_timestamp(object, &["createdAt", "created-at"])?.unwrap_or(timestamp_ms);
        let modified_at_ms =
            optional_timestamp(object, &["modifiedAt", "modified-at"])?.unwrap_or(timestamp_ms);
        let vern =
            optional_i64(object, &["vern"])?.map(|value| i32::try_from(value).unwrap_or(i32::MAX));
        let version = optional_i64(object, &["version"])?;
        let features = string_array(object, &["features"])?;
        let is_shared = optional_bool(object, &["isShared", "is-shared"])?;
        let has_media_trimmed = optional_bool(object, &["hasMediaTrimmed", "has-media-trimmed"])?;
        let migrations = optional_string_array(object, &["migrations"])?;
        let options = object
            .get("options")
            .cloned()
            .filter(|value| !value.is_null());
        let tokens_source = optional_uuid(object, &["tokensSource", "tokens-source"])?;

        Ok(Self {
            id,
            name,
            revn,
            created_at_ms,
            modified_at_ms,
            vern,
            version,
            features,
            is_shared,
            has_media_trimmed,
            migrations,
            options,
            tokens_source,
        })
    }
}

impl PageDoc {
    /// Decode a page document.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when the document is not an object or its
    /// id/name/index fields are malformed.
    pub fn parse(bytes: &[u8]) -> Result<Self, DocumentError> {
        let value: Json = serde_json::from_slice(bytes).map_err(|_| DocumentError::Json)?;
        Self::from_json(&value)
    }

    /// Decode an already parsed page document.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when a required field is missing or
    /// malformed.
    pub fn from_json(value: &Json) -> Result<Self, DocumentError> {
        let object = value.as_object().ok_or(DocumentError::Json)?;
        let id = uuid_field(object, &["id"])?;
        let name = string_field(object, &["name"])?.to_owned();
        let index = optional_i64(object, &["index"])?.unwrap_or(0);

        let mut fields = object.clone();
        fields.remove("id");
        fields.remove("name");
        fields.remove("index");
        fields.remove("objects");
        fields.remove("options");

        Ok(Self {
            id,
            name,
            index,
            fields,
        })
    }
}

pub(crate) fn string_field<'a>(
    object: &'a serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<&'a str, DocumentError> {
    for key in keys {
        if let Some(value) = object.get(*key) {
            return value.as_str().ok_or(DocumentError::InvalidType(keys[0]));
        }
    }
    Err(DocumentError::Missing(keys[0]))
}

pub(crate) fn optional_i64(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Option<i64>, DocumentError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(value) => {
                return value
                    .as_i64()
                    .map(Some)
                    .ok_or(DocumentError::InvalidType(keys[0]));
            }
        }
    }
    Ok(None)
}

pub(crate) fn optional_bool(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Option<bool>, DocumentError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(Json::Bool(value)) => return Ok(Some(*value)),
            Some(_) => return Err(DocumentError::InvalidType(keys[0])),
        }
    }
    Ok(None)
}

/// Instants arrive as RFC 3339 strings; whole millisecond numbers are also
/// accepted for documents written by older tools.
pub(crate) fn optional_timestamp(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Option<i64>, DocumentError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(Json::Number(number)) => {
                return number
                    .as_i64()
                    .map(Some)
                    .ok_or(DocumentError::InvalidType(keys[0]));
            }
            Some(Json::String(text)) => {
                let instant = DateTime::parse_from_rfc3339(text)
                    .map_err(|_| DocumentError::InvalidType(keys[0]))?;
                return Ok(Some(instant.timestamp_millis()));
            }
            Some(_) => return Err(DocumentError::InvalidType(keys[0])),
        }
    }
    Ok(None)
}

pub(crate) fn string_array(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Vec<String>, DocumentError> {
    let Some(value) = object.get(keys[0]) else {
        return Err(DocumentError::Missing(keys[0]));
    };
    value
        .as_array()
        .ok_or(DocumentError::InvalidType(keys[0]))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or(DocumentError::InvalidType(keys[0]))
        })
        .collect()
}

pub(crate) fn optional_string_array(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Vec<String>, DocumentError> {
    match object.get(keys[0]) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or(DocumentError::InvalidType(keys[0]))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or(DocumentError::InvalidType(keys[0]))
            })
            .collect(),
    }
}

pub(crate) fn uuid_field(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Uuid, DocumentError> {
    let text = string_field(object, keys)?;
    Uuid::parse_str(text).map_err(|_| DocumentError::InvalidUuid(keys[0]))
}

pub(crate) fn optional_uuid(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Option<Uuid>, DocumentError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(value) => {
                let text = value.as_str().ok_or(DocumentError::InvalidType(keys[0]))?;
                let id = Uuid::parse_str(text).map_err(|_| DocumentError::InvalidUuid(keys[0]))?;
                return Ok(Some(id));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const TOKENS: &str = "22222222-2222-2222-2222-222222222222";

    fn sample() -> Json {
        serde_json::json!({
            "id": FILE,
            "name": "File",
            "revn": 7,
            "created-at": "2026-01-01T00:00:00Z",
            "modified-at": "2026-01-02T00:00:00Z",
            "vern": 3,
            "version": 62,
            "features": ["fdata/objects-map"],
            "isShared": false,
            "hasMediaTrimmed": true,
            "migrations": ["0001", "0002"],
            "options": {"components-v2": true},
            "tokens-source": TOKENS
        })
    }

    #[test]
    fn decodes_the_export_shape() {
        let document = FileDoc::from_json(&sample(), 0).expect("file");

        assert_eq!(document.id, Uuid::parse_str(FILE).expect("file"));
        assert_eq!(document.name, "File");
        assert_eq!(document.revn, 7);
        assert_eq!(
            document.created_at_ms,
            DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                .expect("instant")
                .timestamp_millis()
        );
        assert_eq!(document.vern, Some(3));
        assert_eq!(document.version, Some(62));
        assert_eq!(document.features, ["fdata/objects-map"]);
        assert_eq!(document.is_shared, Some(false));
        assert_eq!(document.has_media_trimmed, Some(true));
        assert_eq!(document.migrations, ["0001", "0002"]);
        assert!(document.options.is_some());
        assert_eq!(
            document.tokens_source,
            Some(Uuid::parse_str(TOKENS).expect("tokens"))
        );
    }

    #[test]
    fn fills_defaults_from_the_import_timestamp() {
        let value = serde_json::json!({
            "id": FILE,
            "name": "File",
            "features": []
        });
        let document = FileDoc::from_json(&value, 1234).expect("file");

        assert_eq!(document.revn, DEFAULT_REVN);
        assert_eq!(document.created_at_ms, 1234);
        assert_eq!(document.modified_at_ms, 1234);
        assert_eq!(document.vern, None);
        assert_eq!(document.version, None);
        assert_eq!(document.is_shared, None);
        assert_eq!(document.has_media_trimmed, None);
        assert!(document.migrations.is_empty());
    }

    #[test]
    fn accepts_camel_case_and_null_optionals() {
        let value = serde_json::json!({
            "id": FILE,
            "name": "File",
            "createdAt": 5,
            "modifiedAt": 6,
            "version": null,
            "features": [],
            "tokensSource": null
        });
        let document = FileDoc::from_json(&value, 0).expect("file");

        assert_eq!(document.created_at_ms, 5);
        assert_eq!(document.modified_at_ms, 6);
        assert_eq!(document.version, None);
        assert_eq!(document.tokens_source, None);
    }

    #[test]
    fn rejects_missing_and_wrong_typed_fields() {
        let missing = serde_json::json!({"name": "File", "features": []});
        assert_eq!(
            FileDoc::from_json(&missing, 0),
            Err(DocumentError::Missing("id"))
        );

        let wrong = serde_json::json!({"id": FILE, "name": "File", "features": [1]});
        assert_eq!(
            FileDoc::from_json(&wrong, 0),
            Err(DocumentError::InvalidType("features"))
        );
    }

    #[test]
    fn rejects_bad_uuid_and_broken_json() {
        let value = serde_json::json!({"id": "nope", "name": "File", "features": []});
        assert_eq!(
            FileDoc::from_json(&value, 0),
            Err(DocumentError::InvalidUuid("id"))
        );
        assert_eq!(FileDoc::parse(b"[", 0), Err(DocumentError::Json));
    }

    #[test]
    fn decodes_page_fields() {
        let value = serde_json::json!({
            "id": FILE,
            "name": "Page 1",
            "index": 2,
            "background": "#ffffff",
            "options": {"background": "canvas"},
            "objects": {"ignored": true}
        });
        let page = PageDoc::from_json(&value).expect("page");

        assert_eq!(page.id, Uuid::parse_str(FILE).expect("page"));
        assert_eq!(page.name, "Page 1");
        assert_eq!(page.index, 2);
        assert_eq!(
            page.fields["background"],
            Json::String(String::from("#ffffff"))
        );
        assert!(!page.fields.contains_key("options"));
        assert!(!page.fields.contains_key("objects"));
        assert!(!page.fields.contains_key("id"));
    }

    #[test]
    fn page_index_defaults_to_zero() {
        let value = serde_json::json!({"id": FILE, "name": "Page 1"});
        let page = PageDoc::from_json(&value).expect("page");
        assert_eq!(page.index, 0);
    }
}
