//! Path index for the v3 archive.
//!
//! `app.binfile.v3/index-entry-name` classifies every `.json` entry once so
//! the importer can look up tokens, pages, shapes and library objects per
//! file instead of rescanning the archive. This module mirrors that single
//! pass. Unknown paths are ignored; the `.json` suffix is matched literally.

use std::collections::BTreeMap;

use uuid::Uuid;

/// One indexed archive path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct IndexedEntry {
    pub path: String,
}

impl IndexedEntry {
    fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
        }
    }
}

/// One `objects/<id>.json` metadata document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectEntry {
    pub id: Uuid,
    pub path: String,
}

/// One object document under a per-file category directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryEntry {
    pub id: Uuid,
    pub path: String,
}

/// One `files/<file>/pages/<page>.json` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEntry {
    pub id: Uuid,
    pub path: String,
}

/// One `files/<file>/pages/<page>/<shape>.json` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeEntry {
    pub id: Uuid,
    pub path: String,
}

/// One `files/<file>/thumbnails/<tag>/<page>/<frame>.json` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailEntry {
    pub tag: String,
    pub page_id: Uuid,
    pub frame_id: Uuid,
    pub path: String,
}

/// The classified paths of one v3 archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveIndex {
    /// `objects/<id>.json`, in archive order.
    pub objects: Vec<ObjectEntry>,
    /// `files/<file>/tokens.json`, one vector per file.
    pub tokens: BTreeMap<Uuid, Vec<IndexedEntry>>,
    /// `files/<file>/tokens-status.json`, one vector per file.
    pub tokens_status: BTreeMap<Uuid, Vec<IndexedEntry>>,
    /// `files/<file>/thumbnails/<tag>/<page>/<frame>.json`.
    pub thumbnails: BTreeMap<Uuid, Vec<ThumbnailEntry>>,
    /// `files/<file>/pages/<page>.json`.
    pub pages: BTreeMap<Uuid, Vec<PageEntry>>,
    /// `files/<file>/pages/<page>/<shape>.json`.
    pub shapes: BTreeMap<Uuid, BTreeMap<Uuid, Vec<ShapeEntry>>>,
    /// `files/<file>/media/<id>.json`.
    pub media: BTreeMap<Uuid, Vec<CategoryEntry>>,
    /// `files/<file>/colors/<id>.json`.
    pub colors: BTreeMap<Uuid, Vec<CategoryEntry>>,
    /// `files/<file>/components/<id>.json`.
    pub components: BTreeMap<Uuid, Vec<CategoryEntry>>,
    /// `files/<file>/typographies/<id>.json`.
    pub typographies: BTreeMap<Uuid, Vec<CategoryEntry>>,
}

const CATEGORIES: [&str; 4] = ["colors", "components", "media", "typographies"];

/// Classify every archive name in one pass.
///
/// Names whose segments do not form a known shape, whose id segments are not
/// UUIDs, or that do not end in a literal `.json` are ignored.
pub fn index_entries<'a, I>(names: I) -> ArchiveIndex
where
    I: IntoIterator<Item = &'a str>,
{
    let mut index = ArchiveIndex::default();
    for name in names {
        classify(&mut index, name);
    }
    index
}

/// Classify the keys of a read archive.
pub fn index_archive(entries: &BTreeMap<String, Vec<u8>>) -> ArchiveIndex {
    index_entries(entries.keys().map(String::as_str))
}

fn classify(index: &mut ArchiveIndex, name: &str) {
    let Some(base) = name.strip_suffix(".json") else {
        return;
    };
    let segments: Vec<&str> = base.split('/').collect();
    if segments.iter().any(|segment| segment.is_empty()) {
        return;
    }

    match segments.as_slice() {
        ["objects", id] => {
            if let Some(id) = parse_uuid(id) {
                index.objects.push(ObjectEntry {
                    id,
                    path: name.to_owned(),
                });
            }
        }
        ["files", file, "tokens"] => {
            if let Some(file) = parse_uuid(file) {
                index
                    .tokens
                    .entry(file)
                    .or_default()
                    .push(IndexedEntry::new(name));
            }
        }
        ["files", file, "tokens-status"] => {
            if let Some(file) = parse_uuid(file) {
                index
                    .tokens_status
                    .entry(file)
                    .or_default()
                    .push(IndexedEntry::new(name));
            }
        }
        ["files", file, "thumbnails", tag, page, frame] => {
            let ids = parse_uuid(file)
                .zip(parse_uuid(page))
                .zip(parse_uuid(frame));
            if let Some(((file, page), frame)) = ids {
                index
                    .thumbnails
                    .entry(file)
                    .or_default()
                    .push(ThumbnailEntry {
                        tag: (*tag).to_owned(),
                        page_id: page,
                        frame_id: frame,
                        path: name.to_owned(),
                    });
            }
        }
        ["files", file, "pages", page] => {
            let ids = parse_uuid(file).zip(parse_uuid(page));
            if let Some((file, page)) = ids {
                index.pages.entry(file).or_default().push(PageEntry {
                    id: page,
                    path: name.to_owned(),
                });
            }
        }
        ["files", file, "pages", page, shape] => {
            let ids = parse_uuid(file)
                .zip(parse_uuid(page))
                .zip(parse_uuid(shape));
            if let Some(((file, page), shape)) = ids {
                index
                    .shapes
                    .entry(file)
                    .or_default()
                    .entry(page)
                    .or_default()
                    .push(ShapeEntry {
                        id: shape,
                        path: name.to_owned(),
                    });
            }
        }
        ["files", file, category, id] if CATEGORIES.contains(category) => {
            let ids = parse_uuid(file).zip(parse_uuid(id));
            if let Some((file, id)) = ids {
                let bucket = match *category {
                    "colors" => &mut index.colors,
                    "components" => &mut index.components,
                    "media" => &mut index.media,
                    _ => &mut index.typographies,
                };
                bucket.entry(file).or_default().push(CategoryEntry {
                    id,
                    path: name.to_owned(),
                });
            }
        }
        _ => {}
    }
}

fn parse_uuid(segment: &str) -> Option<Uuid> {
    Uuid::parse_str(segment).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const PAGE: &str = "22222222-2222-2222-2222-222222222222";
    const SHAPE: &str = "33333333-3333-3333-3333-333333333333";
    const OBJECT: &str = "44444444-4444-4444-4444-444444444444";
    const FRAME: &str = "55555555-5555-5555-5555-555555555555";

    fn index(paths: &[&str]) -> ArchiveIndex {
        index_entries(paths.iter().copied())
    }

    #[test]
    fn classifies_every_known_path() {
        let tokens = format!("files/{FILE}/tokens.json");
        let status = format!("files/{FILE}/tokens-status.json");
        let page = format!("files/{FILE}/pages/{PAGE}.json");
        let shape = format!("files/{FILE}/pages/{PAGE}/{SHAPE}.json");
        let thumbnail = format!("files/{FILE}/thumbnails/full/{PAGE}/{FRAME}.json");
        let object = format!("objects/{OBJECT}.json");
        let media = format!("files/{FILE}/media/{OBJECT}.json");
        let color = format!("files/{FILE}/colors/{OBJECT}.json");
        let component = format!("files/{FILE}/components/{OBJECT}.json");
        let typography = format!("files/{FILE}/typographies/{OBJECT}.json");

        let index = index(&[
            &tokens,
            &status,
            &page,
            &shape,
            &thumbnail,
            &object,
            &media,
            &color,
            &component,
            &typography,
        ]);
        let file = Uuid::parse_str(FILE).expect("file");
        let page_id = Uuid::parse_str(PAGE).expect("page");

        assert_eq!(index.objects.len(), 1);
        assert_eq!(
            index.objects[0].id,
            Uuid::parse_str(OBJECT).expect("object")
        );
        assert_eq!(index.tokens[&file][0].path, tokens);
        assert_eq!(index.tokens_status[&file][0].path, status);
        assert_eq!(index.pages[&file][0].id, page_id);
        assert_eq!(
            index.shapes[&file][&page_id][0].id,
            Uuid::parse_str(SHAPE).expect("shape")
        );
        let thumb = &index.thumbnails[&file][0];
        assert_eq!(thumb.tag, "full");
        assert_eq!(thumb.page_id, page_id);
        assert_eq!(thumb.frame_id, Uuid::parse_str(FRAME).expect("frame"));
        assert_eq!(index.media[&file][0].path, media);
        assert_eq!(index.colors[&file][0].path, color);
        assert_eq!(index.components[&file][0].path, component);
        assert_eq!(index.typographies[&file][0].path, typography);
    }

    #[test]
    fn groups_repeated_documents() {
        let first = format!("files/{FILE}/tokens.json");
        let second = format!("files/{FILE}/tokens.json");
        let index = index(&[&first, &second]);
        let file = Uuid::parse_str(FILE).expect("file");

        assert_eq!(index.tokens[&file].len(), 2);
    }

    #[test]
    fn ignores_unknown_paths() {
        let index = index(&[
            "manifest.json",
            &format!("files/{FILE}.json"),
            &format!("files/{FILE}/plugin-data.json"),
            &format!("files/{FILE}/tokensXjson"),
            &format!("files/{FILE}/pages/{PAGE}/{SHAPE}/extra.json"),
            "objects/x-json",
            "objects/not-a-uuid.json",
        ]);

        assert_eq!(index, ArchiveIndex::default());
    }

    #[test]
    fn ignores_invalid_uuid_segments() {
        let index = index(&[
            "objects/not-a-uuid.json",
            "files/not-a-uuid/pages/22222222-2222-2222-2222-222222222222.json",
            "files/11111111-1111-1111-1111-111111111111/pages/not-a-uuid.json",
            "files/11111111-1111-1111-1111-111111111111/thumbnails/full/22222222-2222-2222-2222-222222222222/not-a-uuid.json",
        ]);

        assert_eq!(index, ArchiveIndex::default());
    }

    #[test]
    fn index_archive_reads_the_map_keys() {
        let mut entries = BTreeMap::new();
        entries.insert(format!("objects/{OBJECT}.json"), Vec::new());
        entries.insert("manifest.json".to_owned(), Vec::new());

        let index = index_archive(&entries);

        assert_eq!(index.objects.len(), 1);
        assert_eq!(index.objects[0].path, format!("objects/{OBJECT}.json"));
    }
}
