//! Media, thumbnail and storage-object documents of the v3 archive.
//!
//! `app.binfile.v3` writes the media rows under `files/<id>/media/`, one
//! thumbnail document per tagged frame, and one metadata plus one binary
//! entry per storage object. The shapes here mirror the malli schemas the
//! Clojure exporter encodes.

use serde_json::Value as Json;
use transit::Value;
use uuid::Uuid;

use crate::json::{to_json, JsonError};

/// One `files/<id>/media/<media-id>.json` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaEntry {
    pub id: Uuid,
    pub created_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
    pub is_local: bool,
}

impl MediaEntry {
    /// Encode the row; the archive drops `file-id`.
    ///
    /// # Errors
    ///
    /// Fails only on values the JSON encoder rejects.
    pub fn to_json(&self) -> Result<Json, JsonError> {
        let mut entries = vec![
            (Value::kw("id"), Value::Uuid(self.id)),
            (Value::kw("created-at"), Value::Instant(self.created_at_ms)),
            (Value::kw("name"), Value::str(self.name.clone())),
            (Value::kw("width"), Value::Integer(self.width)),
            (Value::kw("height"), Value::Integer(self.height)),
            (Value::kw("mtype"), Value::str(self.mtype.clone())),
            (Value::kw("media-id"), Value::Uuid(self.media_id)),
        ];
        if let Some(deleted_at_ms) = self.deleted_at_ms {
            entries.push((Value::kw("deleted-at"), Value::Instant(deleted_at_ms)));
        }
        if let Some(thumbnail_id) = self.thumbnail_id {
            entries.push((Value::kw("thumbnail-id"), Value::Uuid(thumbnail_id)));
        }
        entries.push((Value::kw("is-local"), Value::Bool(self.is_local)));
        to_json(&Value::map(entries))
    }
}

/// One `files/<id>/thumbnails/<tag>/<page>/<frame>.json` document.
///
/// # Errors
///
/// Fails only on values the JSON encoder rejects.
pub fn thumbnail_json(
    file_id: Uuid,
    page_id: Uuid,
    frame_id: Uuid,
    tag: &str,
    media_id: Uuid,
) -> Result<Json, JsonError> {
    to_json(&Value::map([
        (Value::kw("file-id"), Value::Uuid(file_id)),
        (Value::kw("page-id"), Value::Uuid(page_id)),
        (Value::kw("frame-id"), Value::Uuid(frame_id)),
        (Value::kw("tag"), Value::str(tag)),
        (Value::kw("media-id"), Value::Uuid(media_id)),
    ]))
}

/// One `objects/<id>.json` metadata document.
///
/// # Errors
///
/// Fails only on values the JSON encoder rejects.
pub fn storage_object_json(
    id: Uuid,
    size: i64,
    content_type: &str,
    bucket: &str,
    hash: Option<&str>,
) -> Result<Json, JsonError> {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(id)),
        (Value::kw("size"), Value::Integer(size)),
        (
            Value::kw("content-type"),
            Value::str(content_type.to_owned()),
        ),
        (Value::kw("bucket"), Value::str(bucket.to_owned())),
    ];
    if let Some(hash) = hash {
        entries.push((Value::kw("hash"), Value::str(hash.to_owned())));
    }
    to_json(&Value::map(entries))
}

/// The file extension `cmedia/mtype->extension` gives a MIME type.
#[must_use]
pub fn mtype_extension(mtype: &str) -> Option<&'static str> {
    Some(match mtype {
        "image/apng" => ".apng",
        "image/avif" => ".avif",
        "image/gif" => ".gif",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/svg+xml" => ".svg",
        "image/webp" => ".webp",
        "application/zip" => ".zip",
        "application/penpot" => ".penpot",
        "application/pdf" => ".pdf",
        "text/plain" => ".txt",
        "font/woff" => ".woff",
        "font/woff2" => ".woff2",
        "font/ttf" => ".ttf",
        "font/otf" => ".otf",
        "application/octet-stream" => ".bin",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: Uuid = Uuid::from_u128(1);
    const MEDIA: Uuid = Uuid::from_u128(2);
    const THUMB: Uuid = Uuid::from_u128(3);
    const PAGE: Uuid = Uuid::from_u128(4);
    const FRAME: Uuid = Uuid::from_u128(5);
    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn media_rows_drop_the_file_id_and_keep_camel_keys() {
        let entry = MediaEntry {
            id: ID,
            created_at_ms: NOW,
            deleted_at_ms: None,
            name: "photo.png".to_owned(),
            width: 640,
            height: 480,
            mtype: "image/png".to_owned(),
            media_id: MEDIA,
            thumbnail_id: Some(THUMB),
            is_local: true,
        };
        let value = entry.to_json().expect("json");
        assert_eq!(
            value,
            json!({
                "id": ID.to_string(),
                "createdAt": "2023-11-14T22:13:20Z",
                "name": "photo.png",
                "width": 640,
                "height": 480,
                "mtype": "image/png",
                "mediaId": MEDIA.to_string(),
                "thumbnailId": THUMB.to_string(),
                "isLocal": true,
            })
        );
        assert!(value.get("fileId").is_none());
    }

    #[test]
    fn media_rows_keep_the_deleted_instant_when_present() {
        let entry = MediaEntry {
            id: ID,
            created_at_ms: NOW,
            deleted_at_ms: Some(NOW + 1),
            name: "photo.png".to_owned(),
            width: 1,
            height: 1,
            mtype: "image/png".to_owned(),
            media_id: MEDIA,
            thumbnail_id: None,
            is_local: false,
        };
        let value = entry.to_json().expect("json");
        assert_eq!(
            value.get("deletedAt"),
            Some(&json!("2023-11-14T22:13:20.001Z"))
        );
        assert!(value.get("thumbnailId").is_none());
    }

    #[test]
    fn thumbnail_rows_carry_the_parsed_object_parts() {
        let value = thumbnail_json(ID, PAGE, FRAME, "frame", MEDIA).expect("json");
        assert_eq!(
            value,
            json!({
                "fileId": ID.to_string(),
                "pageId": PAGE.to_string(),
                "frameId": FRAME.to_string(),
                "tag": "frame",
                "mediaId": MEDIA.to_string(),
            })
        );
    }

    #[test]
    fn storage_object_rows_carry_the_optional_hash() {
        let value = storage_object_json(ID, 12, "image/png", "file-media-object", Some("abc"))
            .expect("json");
        assert_eq!(
            value,
            json!({
                "id": ID.to_string(),
                "size": 12,
                "contentType": "image/png",
                "bucket": "file-media-object",
                "hash": "abc",
            })
        );
        let value =
            storage_object_json(ID, 12, "image/png", "file-media-object", None).expect("json");
        assert!(value.get("hash").is_none());
    }

    #[test]
    fn mime_types_map_to_the_clojure_extensions() {
        assert_eq!(mtype_extension("image/png"), Some(".png"));
        assert_eq!(mtype_extension("application/pdf"), Some(".pdf"));
        assert_eq!(mtype_extension("font/woff2"), Some(".woff2"));
        assert_eq!(mtype_extension("image/tiff"), None);
    }
}
