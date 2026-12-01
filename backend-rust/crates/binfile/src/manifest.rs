//! `manifest.json` decoding for v3 import.
//!
//! `app.binfile.v3` validates the manifest against `schema:manifest` before
//! it reads any other entry, then checks `type` and `version` in
//! `import-files`. This module mirrors that shape check and keeps unknown
//! keys, because the Clojure schema is not closed.

use serde_json::Value as Json;
use uuid::Uuid;

/// `manifest.json` `type` value written by the exporter.
pub const MANIFEST_KIND: &str = "penpot/export-files";
/// The only archive version this importer reads.
pub const IMPORT_VERSION: i64 = 1;

/// One `files` entry of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub id: Uuid,
    pub name: String,
    pub features: Vec<String>,
}

/// One `externalLibraries` entry of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestLibrary {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub used_by: Vec<Uuid>,
}

/// The decoded `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: i64,
    pub kind: String,
    pub referer: Option<String>,
    pub generated_by: Option<String>,
    pub files: Vec<ManifestFile>,
    pub relations: Vec<(Uuid, Uuid)>,
    pub external_libraries: Vec<ManifestLibrary>,
}

/// A manifest that does not match the v3 schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// `serde_json` could not parse the bytes.
    Json,
    /// The document is not a JSON object.
    NotAnObject,
    /// A required key is missing.
    Missing(&'static str),
    /// A key carries the wrong JSON type.
    InvalidType(&'static str),
    /// An id or relation member is not a UUID.
    InvalidUuid(&'static str),
    /// A relation is not a two-element array.
    InvalidRelation,
    /// `type` is not `penpot/export-files`.
    UnexpectedKind(String),
    /// `version` is not 1.
    UnsupportedVersion(i64),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json => write!(formatter, "manifest is not valid json"),
            Self::NotAnObject => write!(formatter, "manifest is not a json object"),
            Self::Missing(key) => write!(formatter, "manifest is missing {key}"),
            Self::InvalidType(key) => write!(formatter, "manifest {key} has the wrong type"),
            Self::InvalidUuid(key) => write!(formatter, "manifest {key} is not a uuid"),
            Self::InvalidRelation => write!(formatter, "manifest relation is not a pair"),
            Self::UnexpectedKind(kind) => write!(formatter, "unexpected manifest type: {kind}"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported manifest version: {version}")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

impl Manifest {
    /// Parse `manifest.json` bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ManifestError`] when the bytes are not JSON or do not match
    /// the remote manifest shape.
    pub fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        let value: Json = serde_json::from_slice(bytes).map_err(|_| ManifestError::Json)?;
        Self::from_json(&value)
    }

    /// Decode an already parsed JSON document.
    ///
    /// Both camelCase and kebab-case keys are accepted: the exporter writes
    /// camelCase, while `json/read-kebab-key` turns it back on import.
    ///
    /// # Errors
    ///
    /// Returns [`ManifestError`] when a required field is missing or has the
    /// wrong type.
    pub fn from_json(value: &Json) -> Result<Self, ManifestError> {
        let object = value.as_object().ok_or(ManifestError::NotAnObject)?;
        let version = object
            .get("version")
            .ok_or(ManifestError::Missing("version"))?
            .as_i64()
            .ok_or(ManifestError::InvalidType("version"))?;
        let kind = string_field(object, &["type"])?.to_owned();
        let referer = optional_string(object, &["referer"])?;
        let generated_by = optional_string(object, &["generatedBy", "generated-by"])?;

        let files = object
            .get("files")
            .ok_or(ManifestError::Missing("files"))?
            .as_array()
            .ok_or(ManifestError::InvalidType("files"))?
            .iter()
            .map(decode_file)
            .collect::<Result<Vec<_>, _>>()?;

        let relations = match object.get("relations") {
            None | Some(Json::Null) => Vec::new(),
            Some(value) => value
                .as_array()
                .ok_or(ManifestError::InvalidType("relations"))?
                .iter()
                .map(decode_relation)
                .collect::<Result<Vec<_>, _>>()?,
        };

        let external_libraries = match object
            .get("externalLibraries")
            .or_else(|| object.get("external-libraries"))
        {
            None | Some(Json::Null) => Vec::new(),
            Some(value) => value
                .as_array()
                .ok_or(ManifestError::InvalidType("externalLibraries"))?
                .iter()
                .map(decode_library)
                .collect::<Result<Vec<_>, _>>()?,
        };

        Ok(Self {
            version,
            kind,
            referer,
            generated_by,
            files,
            relations,
            external_libraries,
        })
    }

    /// Check the two values `import-files` requires before reading entries.
    ///
    /// # Errors
    ///
    /// Returns [`ManifestError::UnexpectedKind`] or
    /// [`ManifestError::UnsupportedVersion`].
    pub fn validate_for_import(&self) -> Result<(), ManifestError> {
        if self.kind != MANIFEST_KIND {
            return Err(ManifestError::UnexpectedKind(self.kind.clone()));
        }
        if self.version != IMPORT_VERSION {
            return Err(ManifestError::UnsupportedVersion(self.version));
        }
        Ok(())
    }
}

fn decode_file(value: &Json) -> Result<ManifestFile, ManifestError> {
    let object = value
        .as_object()
        .ok_or(ManifestError::InvalidType("files"))?;
    let id = uuid_field(object, "id")?;
    let name = string_field(object, &["name"])?.to_owned();
    let features = object
        .get("features")
        .ok_or(ManifestError::Missing("features"))?
        .as_array()
        .ok_or(ManifestError::InvalidType("features"))?
        .iter()
        .map(|feature| {
            feature
                .as_str()
                .map(str::to_owned)
                .ok_or(ManifestError::InvalidType("features"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ManifestFile { id, name, features })
}

fn decode_relation(value: &Json) -> Result<(Uuid, Uuid), ManifestError> {
    let pair = value.as_array().ok_or(ManifestError::InvalidRelation)?;
    if pair.len() != 2 {
        return Err(ManifestError::InvalidRelation);
    }
    let from = uuid_value(&pair[0], "relations")?;
    let to = uuid_value(&pair[1], "relations")?;
    Ok((from, to))
}

fn decode_library(value: &Json) -> Result<ManifestLibrary, ManifestError> {
    let object = value
        .as_object()
        .ok_or(ManifestError::InvalidType("externalLibraries"))?;
    let id = uuid_field(object, "id")?;
    let name = string_field(object, &["name"])?.to_owned();
    let slug = string_field(object, &["slug"])?.to_owned();
    let used_by = match object.get("usedBy").or_else(|| object.get("used-by")) {
        None | Some(Json::Null) => Vec::new(),
        Some(value) => value
            .as_array()
            .ok_or(ManifestError::InvalidType("usedBy"))?
            .iter()
            .map(|item| uuid_value(item, "usedBy"))
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(ManifestLibrary {
        id,
        name,
        slug,
        used_by,
    })
}

fn string_field<'a>(
    object: &'a serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<&'a str, ManifestError> {
    for key in keys {
        if let Some(value) = object.get(*key) {
            return value.as_str().ok_or(ManifestError::InvalidType(keys[0]));
        }
    }
    Err(ManifestError::Missing(keys[0]))
}

fn optional_string(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
) -> Result<Option<String>, ManifestError> {
    for key in keys {
        if let Some(value) = object.get(*key) {
            return match value {
                Json::Null => Ok(None),
                Json::String(text) => Ok(Some(text.clone())),
                _ => Err(ManifestError::InvalidType(keys[0])),
            };
        }
    }
    Ok(None)
}

fn uuid_field(
    object: &serde_json::Map<String, Json>,
    key: &'static str,
) -> Result<Uuid, ManifestError> {
    let value = object.get(key).ok_or(ManifestError::Missing(key))?;
    uuid_value(value, key)
}

fn uuid_value(value: &Json, key: &'static str) -> Result<Uuid, ManifestError> {
    let text = value.as_str().ok_or(ManifestError::InvalidUuid(key))?;
    Uuid::parse_str(text).map_err(|_| ManifestError::InvalidUuid(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const OTHER: &str = "22222222-2222-2222-2222-222222222222";

    fn sample() -> Json {
        serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "referer": "penpot",
            "generatedBy": "penpot/2.0",
            "files": [
                {"id": FILE, "name": "File", "features": ["fdata/objects-map"]}
            ],
            "relations": [[FILE, OTHER]],
            "externalLibraries": [
                {"id": OTHER, "name": "Lib", "slug": "lib", "usedBy": [FILE]}
            ],
            "unknown": true
        })
    }

    #[test]
    fn decodes_the_export_shape() {
        let manifest = Manifest::from_json(&sample()).expect("manifest");

        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.kind, MANIFEST_KIND);
        assert_eq!(manifest.referer.as_deref(), Some("penpot"));
        assert_eq!(manifest.generated_by.as_deref(), Some("penpot/2.0"));
        assert_eq!(manifest.files[0].id, Uuid::parse_str(FILE).expect("file"));
        assert_eq!(manifest.files[0].features, ["fdata/objects-map"]);
        assert_eq!(
            manifest.relations,
            [(
                Uuid::parse_str(FILE).expect("a"),
                Uuid::parse_str(OTHER).expect("b")
            )]
        );
        assert_eq!(manifest.external_libraries[0].used_by.len(), 1);
    }

    #[test]
    fn accepts_kebab_case_keys() {
        let value = serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "generated-by": "penpot/2.0",
            "files": [],
            "external-libraries": [
                {"id": OTHER, "name": "Lib", "slug": "lib", "used-by": [FILE]}
            ]
        });
        let manifest = Manifest::from_json(&value).expect("manifest");

        assert_eq!(manifest.generated_by.as_deref(), Some("penpot/2.0"));
        assert_eq!(manifest.external_libraries[0].used_by.len(), 1);
    }

    #[test]
    fn rejects_missing_files() {
        let value = serde_json::json!({"version": 1, "type": "penpot/export-files"});
        assert_eq!(
            Manifest::from_json(&value),
            Err(ManifestError::Missing("files"))
        );
    }

    #[test]
    fn rejects_wrong_feature_type() {
        let value = serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "files": [{"id": FILE, "name": "File", "features": [1]}]
        });
        assert_eq!(
            Manifest::from_json(&value),
            Err(ManifestError::InvalidType("features"))
        );
    }

    #[test]
    fn rejects_bad_ids_and_relations() {
        let bad_id = serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "files": [{"id": "nope", "name": "File", "features": []}]
        });
        assert_eq!(
            Manifest::from_json(&bad_id),
            Err(ManifestError::InvalidUuid("id"))
        );

        let bad_relation = serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "files": [],
            "relations": [[FILE]]
        });
        assert_eq!(
            Manifest::from_json(&bad_relation),
            Err(ManifestError::InvalidRelation)
        );
    }

    #[test]
    fn validates_kind_and_version() {
        let manifest = Manifest::from_json(&sample()).expect("manifest");
        assert!(manifest.validate_for_import().is_ok());

        let mut wrong_kind = manifest.clone();
        wrong_kind.kind = String::from("other");
        assert_eq!(
            wrong_kind.validate_for_import(),
            Err(ManifestError::UnexpectedKind(String::from("other")))
        );

        let mut wrong_version = manifest;
        wrong_version.version = 2;
        assert_eq!(
            wrong_version.validate_for_import(),
            Err(ManifestError::UnsupportedVersion(2))
        );
    }

    #[test]
    fn parse_rejects_broken_json() {
        assert_eq!(Manifest::parse(b"{"), Err(ManifestError::Json));
    }
}
