//! Pre-flight plan for a v3 import.
//!
//! Before any database write, `app.binfile.v3` reads the manifest, checks
//! that every listed file document exists, then decodes media, thumbnails
//! and the storage objects they point at. This module does the same checks
//! over an already read archive and returns the entries each later step
//! needs.

use std::collections::{BTreeMap, BTreeSet};

use blake2::{
    digest::{consts::U32, Digest},
    Blake2b,
};
use serde_json::Value as Json;
use uuid::Uuid;

use crate::document::DocumentError;
use crate::index::index_archive;
use crate::manifest::{Manifest, ManifestError};
use crate::media::mtype_extension;
use crate::{CategoryEntry, PageEntry, ShapeEntry};

/// A planned import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    pub manifest: Manifest,
    pub files: Vec<FilePlan>,
    /// Storage objects referenced by media and thumbnail documents.
    pub objects: Vec<StorageObjectPlan>,
}

/// One file and the documents that belong to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlan {
    pub id: Uuid,
    pub name: String,
    pub features: Vec<String>,
    /// `files/<id>.json`.
    pub document: String,
    /// `files/<id>/pages/<page>.json`.
    pub pages: Vec<PageEntry>,
    /// Shape documents per page.
    pub shapes: std::collections::BTreeMap<Uuid, Vec<ShapeEntry>>,
    /// `files/<id>/media/<id>.json`.
    pub media: Vec<MediaDocument>,
    /// `files/<id>/thumbnails/<tag>/<page>/<frame>.json`.
    pub thumbnails: Vec<ThumbnailDocument>,
    /// `files/<id>/colors/<id>.json`.
    pub colors: Vec<CategoryEntry>,
    /// `files/<id>/components/<id>.json`.
    pub components: Vec<CategoryEntry>,
    /// `files/<id>/typographies/<id>.json`.
    pub typographies: Vec<CategoryEntry>,
    /// `files/<id>/tokens.json`.
    pub tokens: Option<String>,
    /// `files/<id>/tokens-status.json`.
    pub tokens_status: Option<String>,
    /// `files/<id>/plugin-data.json`.
    pub plugin_data: Option<String>,
}

/// One media row plus the storage ids it references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaDocument {
    pub id: Uuid,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    /// `created-at` when the document carries one.
    pub created_at_ms: Option<i64>,
    pub path: String,
}

/// One tagged-object thumbnail document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailDocument {
    pub tag: String,
    pub page_id: Uuid,
    pub frame_id: Uuid,
    pub media_id: Uuid,
    pub path: String,
}

/// One `objects/<id>.json` plus its binary entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageObjectPlan {
    pub id: Uuid,
    pub metadata: String,
    pub binary: String,
    pub content_type: String,
    pub size: i64,
    pub bucket: String,
    /// `blake2b:<hex>` from the metadata document, when present.
    pub hash: Option<String>,
}

/// A gap that stops the import before it writes anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Manifest(ManifestError),
    /// A required entry is missing from the archive.
    MissingEntry(String),
    /// A document is not valid JSON.
    Json(String),
    /// A document field is missing or has the wrong type.
    InvalidDocument {
        path: String,
        field: &'static str,
    },
    /// A typed document failed to decode.
    Document {
        path: String,
        error: DocumentError,
    },
    /// The DTCG token document failed to decode.
    Dtcg {
        path: String,
        error: crate::dtcg::DtcgError,
    },
    /// The metadata size does not match the binary entry.
    ObjectSizeMismatch {
        id: Uuid,
        declared: i64,
        actual: u64,
    },
    /// The metadata hash does not match the binary entry.
    ObjectHashMismatch {
        id: Uuid,
        declared: String,
        actual: String,
    },
    /// A storage object referenced by the plan has no stored id.
    MissingStoredObject(Uuid),
    /// A file in the plan has no target id for the import.
    MissingFileId(Uuid),
}

impl From<ManifestError> for ImportError {
    fn from(error: ManifestError) -> Self {
        Self::Manifest(error)
    }
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Manifest(error) => write!(formatter, "{error}"),
            Self::MissingEntry(path) => write!(formatter, "missing archive entry: {path}"),
            Self::Json(path) => write!(formatter, "invalid json document: {path}"),
            Self::InvalidDocument { path, field } => {
                write!(formatter, "invalid field {field} in {path}")
            }
            Self::Document { path, error } => write!(formatter, "invalid document {path}: {error}"),
            Self::Dtcg { path, error } => {
                write!(formatter, "invalid token document {path}: {error}")
            }
            Self::ObjectSizeMismatch {
                id,
                declared,
                actual,
            } => write!(
                formatter,
                "storage object {id} declares {declared} bytes but has {actual}"
            ),
            Self::ObjectHashMismatch {
                id,
                declared,
                actual,
            } => write!(
                formatter,
                "storage object {id} declares hash {declared} but has {actual}"
            ),
            Self::MissingStoredObject(id) => {
                write!(formatter, "storage object {id} was not persisted")
            }
            Self::MissingFileId(id) => {
                write!(formatter, "file {id} has no target id")
            }
        }
    }
}

impl std::error::Error for ImportError {}

/// Build the import plan from a read archive.
///
/// # Errors
///
/// Returns [`ImportError`] when the manifest is invalid, a referenced entry
/// is missing, a document cannot be decoded, or a storage object size does
/// not match its metadata.
pub fn plan_import(entries: &BTreeMap<String, Vec<u8>>) -> Result<ImportPlan, ImportError> {
    let manifest_bytes = required(entries, "manifest.json")?;
    let manifest = Manifest::parse(manifest_bytes)?;
    manifest.validate_for_import()?;

    let index = index_archive(entries);
    let mut files = Vec::with_capacity(manifest.files.len());
    let mut objects = BTreeSet::new();

    for file in &manifest.files {
        let document = format!("files/{}.json", file.id);
        required(entries, &document)?;

        let media = read_media(
            entries,
            &index.media.get(&file.id).cloned().unwrap_or_default(),
        )?;
        let thumbnails = read_thumbnails(
            entries,
            &index.thumbnails.get(&file.id).cloned().unwrap_or_default(),
        )?;

        for item in &media {
            objects.insert(item.media_id);
            if let Some(thumbnail_id) = item.thumbnail_id {
                objects.insert(thumbnail_id);
            }
        }
        for item in &thumbnails {
            objects.insert(item.media_id);
        }

        files.push(FilePlan {
            id: file.id,
            name: file.name.clone(),
            features: file.features.clone(),
            document,
            pages: index.pages.get(&file.id).cloned().unwrap_or_default(),
            shapes: index.shapes.get(&file.id).cloned().unwrap_or_default(),
            media,
            thumbnails,
            colors: category_paths(&index.colors, file.id),
            components: category_paths(&index.components, file.id),
            typographies: category_paths(&index.typographies, file.id),
            tokens: first_path(&index.tokens, file.id),
            tokens_status: first_path(&index.tokens_status, file.id),
            plugin_data: optional_path(entries, &format!("files/{}/plugin-data.json", file.id)),
        });
    }

    let objects = objects
        .into_iter()
        .map(|id| read_object(entries, id))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ImportPlan {
        manifest,
        files,
        objects,
    })
}

fn read_media(
    entries: &BTreeMap<String, Vec<u8>>,
    indexed: &[crate::index::CategoryEntry],
) -> Result<Vec<MediaDocument>, ImportError> {
    let mut result = Vec::new();
    for entry in indexed {
        let object = document(entries, &entry.path)?;
        let id = doc_uuid(&object, &["id"], &entry.path)?;
        if id != entry.id {
            continue;
        }
        let media_id = doc_uuid(&object, &["mediaId", "media-id"], &entry.path)?;
        let thumbnail_id =
            optional_doc_uuid(&object, &["thumbnailId", "thumbnail-id"], &entry.path)?;
        let name = doc_string(&object, &["name"], &entry.path)?.to_owned();
        let width = doc_i64(&object, &["width"], &entry.path)?;
        let height = doc_i64(&object, &["height"], &entry.path)?;
        let mtype = doc_string(&object, &["mtype"], &entry.path)?.to_owned();
        let created_at_ms =
            optional_timestamp_value(&object, &["createdAt", "created-at"], &entry.path)?;
        result.push(MediaDocument {
            id,
            media_id,
            thumbnail_id,
            name,
            width,
            height,
            mtype,
            created_at_ms,
            path: entry.path.clone(),
        });
    }
    Ok(result)
}

fn read_thumbnails(
    entries: &BTreeMap<String, Vec<u8>>,
    indexed: &[crate::index::ThumbnailEntry],
) -> Result<Vec<ThumbnailDocument>, ImportError> {
    let mut result = Vec::new();
    for entry in indexed {
        let object = document(entries, &entry.path)?;
        let page_id = doc_uuid(&object, &["pageId", "page-id"], &entry.path)?;
        let frame_id = doc_uuid(&object, &["frameId", "frame-id"], &entry.path)?;
        let tag = doc_string(&object, &["tag"], &entry.path)?;
        let media_id = doc_uuid(&object, &["mediaId", "media-id"], &entry.path)?;
        if page_id != entry.page_id || frame_id != entry.frame_id || tag != entry.tag {
            continue;
        }
        result.push(ThumbnailDocument {
            tag: tag.to_owned(),
            page_id,
            frame_id,
            media_id,
            path: entry.path.clone(),
        });
    }
    Ok(result)
}

fn read_object(
    entries: &BTreeMap<String, Vec<u8>>,
    id: Uuid,
) -> Result<StorageObjectPlan, ImportError> {
    let metadata_path = format!("objects/{id}.json");
    let metadata_bytes = required(entries, &metadata_path)?;
    let object = parse(metadata_bytes, &metadata_path)?;
    let document_id = doc_uuid(&object, &["id"], &metadata_path)?;
    if document_id != id {
        return Err(ImportError::InvalidDocument {
            path: metadata_path,
            field: "id",
        });
    }
    let content_type = doc_string(&object, &["contentType", "content-type"], &metadata_path)?;
    let size = doc_i64(&object, &["size"], &metadata_path)?;
    let bucket = doc_string(&object, &["bucket"], &metadata_path)?;
    let hash = optional_doc_string(&object, &["hash"], &metadata_path)?;

    let extension = mtype_extension(content_type).unwrap_or("");
    let binary_path = format!("objects/{id}{extension}");
    let binary = required(entries, &binary_path)?;
    let actual = u64::try_from(binary.len()).unwrap_or(u64::MAX);
    if i64::try_from(actual).ok() != Some(size) {
        return Err(ImportError::ObjectSizeMismatch {
            id,
            declared: size,
            actual,
        });
    }
    if let Some(declared) = hash {
        let actual = object_hash(binary);
        if declared != actual {
            return Err(ImportError::ObjectHashMismatch {
                id,
                declared: declared.to_owned(),
                actual,
            });
        }
    }

    Ok(StorageObjectPlan {
        id,
        metadata: metadata_path,
        binary: binary_path,
        content_type: content_type.to_owned(),
        size,
        bucket: bucket.to_owned(),
        hash: hash.map(str::to_owned),
    })
}

/// `impl/calculate-hash`: `blake2b:` plus the hex BLAKE2b-256 digest.
#[must_use]
pub fn object_hash(bytes: &[u8]) -> String {
    let mut hasher = Blake2b::<U32>::new();
    hasher.update(bytes);
    format!("blake2b:{}", hex::encode(hasher.finalize()))
}

/// Map archive object ids to the ids the storage layer returned.
///
/// # Errors
///
/// Returns [`ImportError::MissingStoredObject`] when the plan lists an
/// object the uploader did not persist.
pub fn object_remap(
    plan: &ImportPlan,
    stored: &BTreeMap<Uuid, Uuid>,
) -> Result<BTreeMap<Uuid, Uuid>, ImportError> {
    let mut remap = BTreeMap::new();
    for object in &plan.objects {
        let Some(id) = stored.get(&object.id) else {
            return Err(ImportError::MissingStoredObject(object.id));
        };
        remap.insert(object.id, *id);
    }
    Ok(remap)
}

pub(crate) fn required<'a>(
    entries: &'a BTreeMap<String, Vec<u8>>,
    path: &str,
) -> Result<&'a Vec<u8>, ImportError> {
    entries
        .get(path)
        .ok_or_else(|| ImportError::MissingEntry(path.to_owned()))
}

fn optional_path(entries: &BTreeMap<String, Vec<u8>>, path: &str) -> Option<String> {
    entries.contains_key(path).then(|| path.to_owned())
}

fn first_path<K: Ord>(
    map: &BTreeMap<K, Vec<crate::index::IndexedEntry>>,
    key: K,
) -> Option<String> {
    map.get(&key)
        .and_then(|entries| entries.first())
        .map(|entry| entry.path.clone())
}

fn category_paths<K: Ord>(
    map: &BTreeMap<K, Vec<crate::index::CategoryEntry>>,
    key: K,
) -> Vec<CategoryEntry> {
    map.get(&key).cloned().unwrap_or_default()
}

fn document(
    entries: &BTreeMap<String, Vec<u8>>,
    path: &str,
) -> Result<serde_json::Map<String, Json>, ImportError> {
    parse(required(entries, path)?, path)
}

fn parse(bytes: &[u8], path: &str) -> Result<serde_json::Map<String, Json>, ImportError> {
    serde_json::from_slice::<serde_json::Map<String, Json>>(bytes)
        .map_err(|_| ImportError::Json(path.to_owned()))
}

fn doc_string<'a>(
    object: &'a serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<&'a str, ImportError> {
    for key in keys {
        if let Some(value) = object.get(*key) {
            return value.as_str().ok_or_else(|| ImportError::InvalidDocument {
                path: path.to_owned(),
                field: keys[0],
            });
        }
    }
    Err(ImportError::InvalidDocument {
        path: path.to_owned(),
        field: keys[0],
    })
}

fn doc_i64(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<i64, ImportError> {
    for key in keys {
        if let Some(value) = object.get(*key) {
            return value.as_i64().ok_or_else(|| ImportError::InvalidDocument {
                path: path.to_owned(),
                field: keys[0],
            });
        }
    }
    Err(ImportError::InvalidDocument {
        path: path.to_owned(),
        field: keys[0],
    })
}

fn doc_uuid(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<Uuid, ImportError> {
    let text = doc_string(object, keys, path)?;
    Uuid::parse_str(text).map_err(|_| ImportError::InvalidDocument {
        path: path.to_owned(),
        field: keys[0],
    })
}

fn optional_doc_uuid(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<Option<Uuid>, ImportError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(value) => {
                let text = value.as_str().ok_or_else(|| ImportError::InvalidDocument {
                    path: path.to_owned(),
                    field: keys[0],
                })?;
                let id = Uuid::parse_str(text).map_err(|_| ImportError::InvalidDocument {
                    path: path.to_owned(),
                    field: keys[0],
                })?;
                return Ok(Some(id));
            }
        }
    }
    Ok(None)
}

fn optional_doc_string<'a>(
    object: &'a serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<Option<&'a str>, ImportError> {
    for key in keys {
        match object.get(*key) {
            None | Some(Json::Null) => {}
            Some(value) => {
                let text = value.as_str().ok_or_else(|| ImportError::InvalidDocument {
                    path: path.to_owned(),
                    field: keys[0],
                })?;
                return Ok(Some(text));
            }
        }
    }
    Ok(None)
}

fn optional_timestamp_value(
    object: &serde_json::Map<String, Json>,
    keys: &[&'static str],
    path: &str,
) -> Result<Option<i64>, ImportError> {
    crate::document::optional_timestamp(object, keys).map_err(|error| ImportError::Document {
        path: path.to_owned(),
        error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const PAGE: &str = "22222222-2222-2222-2222-222222222222";
    const FRAME: &str = "33333333-3333-3333-3333-333333333333";
    const MEDIA: &str = "44444444-4444-4444-4444-444444444444";
    const THUMB: &str = "55555555-5555-5555-5555-555555555555";

    fn file_id() -> Uuid {
        Uuid::parse_str(FILE).expect("file")
    }

    fn media_id() -> Uuid {
        Uuid::parse_str(MEDIA).expect("media")
    }

    fn thumbnail_id() -> Uuid {
        Uuid::parse_str(THUMB).expect("thumb")
    }

    fn insert(entries: &mut BTreeMap<String, Vec<u8>>, path: String, value: Json) {
        entries.insert(path, serde_json::to_vec(&value).expect("json"));
    }

    fn sample() -> BTreeMap<String, Vec<u8>> {
        let mut entries = BTreeMap::new();
        insert(
            &mut entries,
            "manifest.json".to_owned(),
            serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "files": [{"id": FILE, "name": "File", "features": ["fdata/objects-map"]}],
                "relations": []
            }),
        );
        entries.insert(format!("files/{FILE}.json"), b"{}".to_vec());
        entries.insert(
            format!("files/{FILE}/pages/{PAGE}.json"),
            b"{\"id\":\"22222222-2222-2222-2222-222222222222\",\"index\":0}".to_vec(),
        );
        entries.insert(format!("files/{FILE}/tokens.json"), b"{}".to_vec());
        entries.insert(format!("files/{FILE}/plugin-data.json"), b"{}".to_vec());
        insert(
            &mut entries,
            format!("files/{FILE}/media/{MEDIA}.json"),
            serde_json::json!({
                "id": MEDIA,
                "mediaId": MEDIA,
                "thumbnailId": THUMB,
                "name": "a.png",
                "width": 10,
                "height": 20,
                "mtype": "image/png"
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/thumbnails/full/{PAGE}/{FRAME}.json"),
            serde_json::json!({
                "pageId": PAGE,
                "frameId": FRAME,
                "tag": "full",
                "mediaId": THUMB
            }),
        );
        insert(
            &mut entries,
            format!("objects/{MEDIA}.json"),
            serde_json::json!({
                "id": MEDIA,
                "size": 3,
                "contentType": "image/png",
                "bucket": "file-media-object"
            }),
        );
        entries.insert(format!("objects/{MEDIA}.png"), b"png".to_vec());
        insert(
            &mut entries,
            format!("objects/{THUMB}.json"),
            serde_json::json!({
                "id": THUMB,
                "size": 2,
                "contentType": "image/jpeg",
                "bucket": "file-media-object"
            }),
        );
        entries.insert(format!("objects/{THUMB}.jpg"), b"jp".to_vec());
        entries
    }

    #[test]
    fn plans_files_and_objects() {
        let plan = plan_import(&sample()).expect("plan");

        assert_eq!(plan.files.len(), 1);
        let file = &plan.files[0];
        assert_eq!(file.id, file_id());
        assert_eq!(file.document, format!("files/{FILE}.json"));
        assert_eq!(file.pages.len(), 1);
        assert_eq!(file.pages[0].id, Uuid::parse_str(PAGE).expect("page"));
        assert_eq!(
            file.pages[0].path,
            format!("files/{FILE}/pages/{PAGE}.json")
        );
        assert_eq!(file.media.len(), 1);
        assert_eq!(file.media[0].media_id, media_id());
        assert_eq!(file.media[0].thumbnail_id, Some(thumbnail_id()));
        assert_eq!(file.thumbnails[0].tag, "full");
        assert_eq!(
            file.tokens.as_deref(),
            Some(format!("files/{FILE}/tokens.json").as_str())
        );
        assert!(file.plugin_data.is_some());
        assert_eq!(plan.objects.len(), 2);
        assert_eq!(plan.objects[0].binary, format!("objects/{MEDIA}.png"));
        assert_eq!(plan.objects[1].binary, format!("objects/{THUMB}.jpg"));
    }

    #[test]
    fn deduplicates_object_ids() {
        let mut entries = sample();
        let mut media = serde_json::json!({
            "id": MEDIA,
            "mediaId": MEDIA,
            "name": "a.png",
            "width": 10,
            "height": 20,
            "mtype": "image/png"
        });
        media["thumbnailId"] = Json::String(MEDIA.to_owned());
        insert(
            &mut entries,
            format!("files/{FILE}/media/{MEDIA}.json"),
            media,
        );
        entries.remove(&format!("files/{FILE}/thumbnails/full/{PAGE}/{FRAME}.json"));
        entries.remove(&format!("objects/{THUMB}.json"));
        entries.remove(&format!("objects/{THUMB}.jpg"));

        let plan = plan_import(&entries).expect("plan");
        assert_eq!(plan.objects.len(), 1);
    }

    #[test]
    fn rejects_missing_manifest_and_file_document() {
        let mut entries = sample();
        entries.remove("manifest.json");
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::MissingEntry(String::from("manifest.json")))
        );

        let mut entries = sample();
        entries.remove(&format!("files/{FILE}.json"));
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::MissingEntry(format!("files/{FILE}.json")))
        );
    }

    #[test]
    fn rejects_missing_object_entries() {
        let mut entries = sample();
        entries.remove(&format!("objects/{MEDIA}.json"));
        assert!(matches!(
            plan_import(&entries),
            Err(ImportError::MissingEntry(_))
        ));

        let mut entries = sample();
        entries.remove(&format!("objects/{MEDIA}.png"));
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::MissingEntry(format!("objects/{MEDIA}.png")))
        );
    }

    #[test]
    fn rejects_object_size_mismatch() {
        let mut entries = sample();
        entries.insert(format!("objects/{MEDIA}.png"), b"longer".to_vec());
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::ObjectSizeMismatch {
                id: media_id(),
                declared: 3,
                actual: 6,
            })
        );
    }

    #[test]
    fn skips_documents_that_disagree_with_their_path() {
        let mut entries = sample();
        insert(
            &mut entries,
            format!("files/{FILE}/media/{MEDIA}.json"),
            serde_json::json!({"id": THUMB, "mediaId": MEDIA, "name": "a.png"}),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/thumbnails/full/{PAGE}/{FRAME}.json"),
            serde_json::json!({
                "pageId": PAGE,
                "frameId": PAGE,
                "tag": "full",
                "mediaId": THUMB
            }),
        );

        let plan = plan_import(&entries).expect("plan");
        assert!(plan.files[0].media.is_empty());
        assert!(plan.files[0].thumbnails.is_empty());
        assert!(plan.objects.is_empty());
    }

    #[test]
    fn rejects_broken_documents() {
        let mut entries = sample();
        entries.insert(format!("objects/{MEDIA}.json"), b"{".to_vec());
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::Json(format!("objects/{MEDIA}.json")))
        );
    }

    #[test]
    fn verifies_the_declared_object_hash() {
        let mut entries = sample();
        let hash = object_hash(b"png");
        insert(
            &mut entries,
            format!("objects/{MEDIA}.json"),
            serde_json::json!({
                "id": MEDIA,
                "size": 3,
                "contentType": "image/png",
                "bucket": "file-media-object",
                "hash": hash
            }),
        );
        let plan = plan_import(&entries).expect("plan");
        assert_eq!(plan.objects[0].hash.as_deref(), Some(hash.as_str()));

        let mut entries = sample();
        insert(
            &mut entries,
            format!("objects/{MEDIA}.json"),
            serde_json::json!({
                "id": MEDIA,
                "size": 3,
                "contentType": "image/png",
                "bucket": "file-media-object",
                "hash": "blake2b:00"
            }),
        );
        assert_eq!(
            plan_import(&entries),
            Err(ImportError::ObjectHashMismatch {
                id: media_id(),
                declared: String::from("blake2b:00"),
                actual: object_hash(b"png"),
            })
        );
    }

    #[test]
    fn remaps_every_stored_object() {
        let plan = plan_import(&sample()).expect("plan");
        let stored: BTreeMap<Uuid, Uuid> = plan
            .objects
            .iter()
            .map(|object| (object.id, object.id))
            .collect();
        let remap = object_remap(&plan, &stored).expect("remap");
        assert_eq!(remap.len(), 2);
        assert_eq!(remap[&media_id()], media_id());

        let missing = BTreeMap::new();
        assert_eq!(
            object_remap(&plan, &missing),
            Err(ImportError::MissingStoredObject(media_id()))
        );
    }
}
