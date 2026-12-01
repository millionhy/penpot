//! The complete write plan for one imported archive.
//!
//! `app.binfile.v3/import-files` does three things before the transaction:
//! assembles every file, maps archived ids to the ids the uploader and the
//! caller chose, and prepares the rows. This module keeps that ordering in
//! one place, leaving only storage uploads and SQL to the adapter.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::assemble::assemble_import;
use crate::import::{ImportError, ImportPlan, StorageObjectPlan};
use crate::rows::{media_rows, thumbnail_rows, MediaRowPlan, ThumbnailRowPlan};
use crate::stored::{stored_file, StoredFile};

/// Everything one import writes, grouped the way the transaction inserts.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportWritePlan {
    /// Storage objects to upload before the rows reference them.
    pub objects: Vec<StorageObjectPlan>,
    pub files: Vec<FileWritePlan>,
    /// `(file, library)` edges with both sides mapped to target ids.
    pub relations: Vec<(Uuid, Uuid)>,
}

/// One file plus the media and thumbnail rows that point at it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileWritePlan {
    pub file: StoredFile,
    pub media: Vec<MediaRowPlan>,
    pub thumbnails: Vec<ThumbnailRowPlan>,
}

/// Build the write plan.
///
/// `file_ids` maps every archived file id to its target id, and
/// `object_ids` maps every archived storage object id to the id the uploader
/// returned. Relations whose two sides are not both present are dropped, as
/// `import-file-relations` does.
///
/// # Errors
///
/// Returns [`ImportError::MissingFileId`] for an unmapped file and
/// [`ImportError::MissingStoredObject`] for an unmapped object.
pub fn plan_write(
    entries: &BTreeMap<String, Vec<u8>>,
    plan: &ImportPlan,
    file_ids: &BTreeMap<Uuid, Uuid>,
    object_ids: &BTreeMap<Uuid, Uuid>,
    timestamp_ms: i64,
    overwrite: bool,
) -> Result<ImportWritePlan, ImportError> {
    let assembled = assemble_import(entries, plan, timestamp_ms)?;
    let mut files = Vec::with_capacity(assembled.len());

    for (file, file_plan) in assembled.iter().zip(&plan.files) {
        let id = file_ids
            .get(&file_plan.id)
            .copied()
            .ok_or(ImportError::MissingFileId(file_plan.id))?;
        // `lookup-index` returns nil for an unmapped source, and the
        // conditional assoc then drops the field.
        let tokens_source = file
            .document
            .tokens_source
            .and_then(|source| file_ids.get(&source).copied());

        files.push(FileWritePlan {
            file: stored_file(
                file,
                file_plan,
                &plan.manifest,
                id,
                tokens_source,
                timestamp_ms,
                overwrite,
            ),
            media: media_rows(file_plan, id, object_ids, timestamp_ms)?,
            thumbnails: thumbnail_rows(file_plan, id, object_ids)?,
        });
    }

    let relations = plan
        .manifest
        .relations
        .iter()
        .filter_map(|(file, library)| Some((*file_ids.get(file)?, *file_ids.get(library)?)))
        .collect();

    Ok(ImportWritePlan {
        objects: plan.objects.clone(),
        files,
        relations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::plan_import;
    use transit::Value;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const LIBRARY: &str = "22222222-2222-2222-2222-222222222222";
    const NEW_FILE: &str = "33333333-3333-3333-3333-333333333333";
    const NEW_LIBRARY: &str = "44444444-4444-4444-4444-444444444444";
    const PAGE: &str = "55555555-5555-5555-5555-555555555555";
    const FRAME: &str = "66666666-6666-6666-6666-666666666666";
    const MEDIA: &str = "77777777-7777-7777-7777-777777777777";
    const THUMB: &str = "88888888-8888-8888-8888-888888888888";

    fn uuid(text: &str) -> Uuid {
        Uuid::parse_str(text).expect("uuid")
    }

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
                "files": [
                    {"id": FILE, "name": "File", "features": []},
                    {"id": LIBRARY, "name": "Library", "features": []}
                ],
                "relations": [[FILE, LIBRARY]]
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}.json"),
            serde_json::json!({
                "id": FILE,
                "name": "File",
                "features": [],
                "tokensSource": LIBRARY
            }),
        );
        insert(
            &mut entries,
            format!("files/{LIBRARY}.json"),
            serde_json::json!({"id": LIBRARY, "name": "Library", "features": []}),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/pages/{PAGE}.json"),
            serde_json::json!({"id": PAGE, "name": "Page", "index": 0}),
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

    fn file_ids() -> BTreeMap<Uuid, Uuid> {
        [
            (uuid(FILE), uuid(NEW_FILE)),
            (uuid(LIBRARY), uuid(NEW_LIBRARY)),
        ]
        .into_iter()
        .collect()
    }

    fn object_ids(plan: &ImportPlan) -> BTreeMap<Uuid, Uuid> {
        plan.objects
            .iter()
            .map(|object| (object.id, object.id))
            .collect()
    }

    #[test]
    fn plans_files_rows_and_relations_with_target_ids() {
        let entries = sample();
        let plan = plan_import(&entries).expect("plan");
        let write = plan_write(
            &entries,
            &plan,
            &file_ids(),
            &object_ids(&plan),
            4242,
            false,
        )
        .expect("write");

        assert_eq!(write.objects.len(), 2);
        assert_eq!(write.files.len(), 2);
        let first = &write.files[0];
        assert_eq!(first.file.id, uuid(NEW_FILE));
        assert_eq!(first.file.created_at_ms, 4242);
        assert_eq!(first.media.len(), 1);
        assert_eq!(first.media[0].file_id, uuid(NEW_FILE));
        assert_eq!(first.thumbnails.len(), 1);
        assert_eq!(first.thumbnails[0].file_id, uuid(NEW_FILE));
        assert!(first.thumbnails[0]
            .object_id
            .starts_with(&format!("{NEW_FILE}/")));

        let Value::Map(data) = &first.file.data else {
            panic!("expected file data")
        };
        assert_eq!(
            data.get_kw("tokens-source"),
            Some(&Value::Uuid(uuid(NEW_LIBRARY)))
        );

        assert_eq!(write.relations, [(uuid(NEW_FILE), uuid(NEW_LIBRARY))]);
    }

    #[test]
    fn drops_relations_with_an_unmapped_side() {
        let mut entries = sample();
        insert(
            &mut entries,
            "manifest.json".to_owned(),
            serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "files": [
                    {"id": FILE, "name": "File", "features": []},
                    {"id": LIBRARY, "name": "Library", "features": []}
                ],
                "relations": [[FILE, "99999999-9999-9999-9999-999999999999"]]
            }),
        );
        let plan = plan_import(&entries).expect("plan");
        let write =
            plan_write(&entries, &plan, &file_ids(), &object_ids(&plan), 0, false).expect("write");
        assert!(write.relations.is_empty());
    }

    #[test]
    fn requires_every_file_to_have_a_target_id() {
        let entries = sample();
        let plan = plan_import(&entries).expect("plan");
        let ids = BTreeMap::new();
        assert_eq!(
            plan_write(&entries, &plan, &ids, &object_ids(&plan), 0, false),
            Err(ImportError::MissingFileId(uuid(FILE)))
        );
    }
}
