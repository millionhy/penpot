//! Row plans for the tables an import fills after the objects are stored.
//!
//! `v3.clj/import-file` writes one `file_media_object` row per media
//! document and one `file_tagged_object_thumbnail` row per thumbnail
//! document, with every storage id replaced by the id the uploader
//! returned. The plans here keep that mapping in one place so the adapter
//! only has to run the inserts.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::import::{FilePlan, ImportError};

/// One `file_media_object` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRowPlan {
    pub id: Uuid,
    pub file_id: Uuid,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
    /// `import-file` forces this to true; the document value is ignored.
    pub is_local: bool,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    pub created_at_ms: i64,
}

/// One `file_tagged_object_thumbnail` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailRowPlan {
    pub file_id: Uuid,
    /// `<file>/<page>/<frame>/<tag>`, as `thumbnails/fmt-object-id` builds it.
    pub object_id: String,
    pub tag: String,
    pub media_id: Uuid,
}

/// Build the media rows with remapped storage ids.
///
/// A document without `created-at` takes the import timestamp, matching
/// `import-file`'s `default-now`.
///
/// # Errors
///
/// Returns [`ImportError::MissingStoredObject`] when a document references
/// an object the uploader did not persist.
pub fn media_rows(
    file: &FilePlan,
    file_id: Uuid,
    remap: &BTreeMap<Uuid, Uuid>,
    timestamp_ms: i64,
) -> Result<Vec<MediaRowPlan>, ImportError> {
    let mut rows = Vec::with_capacity(file.media.len());
    for media in &file.media {
        rows.push(MediaRowPlan {
            id: remap_id(remap, media.id)?,
            file_id,
            media_id: remap_id(remap, media.media_id)?,
            thumbnail_id: media
                .thumbnail_id
                .map(|id| remap_id(remap, id))
                .transpose()?,
            is_local: true,
            name: media.name.clone(),
            width: media.width,
            height: media.height,
            mtype: media.mtype.clone(),
            created_at_ms: media.created_at_ms.unwrap_or(timestamp_ms),
        });
    }
    Ok(rows)
}

/// Build the tagged object thumbnail rows with remapped media ids.
///
/// # Errors
///
/// Returns [`ImportError::MissingStoredObject`] when a document references
/// an object the uploader did not persist.
pub fn thumbnail_rows(
    file: &FilePlan,
    file_id: Uuid,
    remap: &BTreeMap<Uuid, Uuid>,
) -> Result<Vec<ThumbnailRowPlan>, ImportError> {
    let mut rows = Vec::with_capacity(file.thumbnails.len());
    for thumbnail in &file.thumbnails {
        rows.push(ThumbnailRowPlan {
            file_id,
            object_id: format!(
                "{}/{}/{}/{}",
                file_id, thumbnail.page_id, thumbnail.frame_id, thumbnail.tag
            ),
            tag: thumbnail.tag.clone(),
            media_id: remap_id(remap, thumbnail.media_id)?,
        });
    }
    Ok(rows)
}

fn remap_id(remap: &BTreeMap<Uuid, Uuid>, id: Uuid) -> Result<Uuid, ImportError> {
    remap
        .get(&id)
        .copied()
        .ok_or(ImportError::MissingStoredObject(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::plan_import;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const PAGE: &str = "22222222-2222-2222-2222-222222222222";
    const FRAME: &str = "33333333-3333-3333-3333-333333333333";
    const MEDIA: &str = "44444444-4444-4444-4444-444444444444";
    const THUMB: &str = "55555555-5555-5555-5555-555555555555";

    fn insert(entries: &mut BTreeMap<String, Vec<u8>>, path: String, value: serde_json::Value) {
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
                "files": [{"id": FILE, "name": "File", "features": []}],
                "relations": []
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}.json"),
            serde_json::json!({"id": FILE, "name": "File", "features": []}),
        );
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
                "mtype": "image/png",
                "createdAt": "2026-01-01T00:00:00Z"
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
        for (id, kind, bytes) in [
            (MEDIA, "image/png", b"png".as_slice()),
            (THUMB, "image/jpeg", b"jpg".as_slice()),
        ] {
            insert(
                &mut entries,
                format!("objects/{id}.json"),
                serde_json::json!({
                    "id": id,
                    "size": bytes.len(),
                    "contentType": kind,
                    "bucket": "file-media-object"
                }),
            );
            let ext = if kind == "image/png" { "png" } else { "jpg" };
            entries.insert(format!("objects/{id}.{ext}"), bytes.to_vec());
        }
        entries
    }

    fn build_plan(entries: &BTreeMap<String, Vec<u8>>) -> crate::ImportPlan {
        plan_import(entries).expect("plan")
    }

    fn identity(plan: &crate::ImportPlan) -> BTreeMap<Uuid, Uuid> {
        plan.objects
            .iter()
            .map(|object| (object.id, object.id))
            .collect()
    }

    #[test]
    fn plans_media_rows_and_defaults_the_timestamp() {
        let mut entries = sample();
        let plan = build_plan(&entries);
        let file_id = Uuid::parse_str(FILE).expect("file");
        let rows = media_rows(&plan.files[0], file_id, &identity(&plan), 4242).expect("rows");

        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, Uuid::parse_str(MEDIA).expect("media"));
        assert_eq!(row.file_id, Uuid::parse_str(FILE).expect("file"));
        assert_eq!(row.media_id, row.id);
        assert_eq!(
            row.thumbnail_id,
            Some(Uuid::parse_str(THUMB).expect("thumb"))
        );
        assert_eq!(row.name, "a.png");
        assert_eq!((row.width, row.height), (10, 20));
        assert_eq!(row.mtype, "image/png");
        assert_eq!(
            row.created_at_ms,
            chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                .expect("instant")
                .timestamp_millis()
        );

        insert(
            &mut entries,
            format!("files/{FILE}/media/{MEDIA}.json"),
            serde_json::json!({
                "id": MEDIA,
                "mediaId": MEDIA,
                "name": "a.png",
                "width": 10,
                "height": 20,
                "mtype": "image/png"
            }),
        );
        let plan = build_plan(&entries);
        let rows = media_rows(&plan.files[0], file_id, &identity(&plan), 4242).expect("rows");
        assert_eq!(rows[0].created_at_ms, 4242);
        assert_eq!(rows[0].thumbnail_id, None);
    }

    #[test]
    fn uses_the_remapped_ids() {
        let plan = build_plan(&sample());
        let mut remap = identity(&plan);
        let stored = Uuid::new_v4();
        remap.insert(Uuid::parse_str(MEDIA).expect("media"), stored);

        let file_id = Uuid::parse_str(FILE).expect("file");
        let rows = media_rows(&plan.files[0], file_id, &remap, 0).expect("rows");
        assert_eq!(rows[0].id, stored);
        assert_eq!(rows[0].media_id, stored);

        let thumbnails = thumbnail_rows(&plan.files[0], file_id, &remap).expect("rows");
        assert_eq!(
            thumbnails[0].media_id,
            Uuid::parse_str(THUMB).expect("thumb")
        );
    }

    #[test]
    fn formats_thumbnail_object_ids() {
        let plan = build_plan(&sample());
        let file_id = Uuid::parse_str(FILE).expect("file");
        let rows = thumbnail_rows(&plan.files[0], file_id, &identity(&plan)).expect("rows");

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].object_id, format!("{FILE}/{PAGE}/{FRAME}/full"));
        assert_eq!(rows[0].tag, "full");
        assert_eq!(rows[0].file_id, Uuid::parse_str(FILE).expect("file"));
    }

    #[test]
    fn rows_use_the_remapped_file_id() {
        let plan = build_plan(&sample());
        let new_file = Uuid::new_v4();

        let media = media_rows(&plan.files[0], new_file, &identity(&plan), 0).expect("media");
        assert_eq!(media[0].file_id, new_file);

        let thumbnails =
            thumbnail_rows(&plan.files[0], new_file, &identity(&plan)).expect("thumbnails");
        assert_eq!(thumbnails[0].file_id, new_file);
        assert!(thumbnails[0].object_id.starts_with(&format!("{new_file}/")));
    }

    #[test]
    fn rejects_references_without_a_stored_id() {
        let plan = build_plan(&sample());
        let remap = BTreeMap::new();
        let file_id = Uuid::parse_str(FILE).expect("file");
        assert_eq!(
            media_rows(&plan.files[0], file_id, &remap, 0),
            Err(ImportError::MissingStoredObject(
                Uuid::parse_str(MEDIA).expect("media")
            ))
        );
        assert_eq!(
            thumbnail_rows(&plan.files[0], file_id, &remap),
            Err(ImportError::MissingStoredObject(
                Uuid::parse_str(THUMB).expect("thumb")
            ))
        );
    }
}
