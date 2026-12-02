//! v1 binfile reader.
//!
//! `app.binfile.v1` writes a zstd stream of four labelled sections, each
//! carrying Fressian objects:
//!
//! * `v1/metadata`: `{:version .. :files [uuid ..]}`
//! * `v1/files`: for every file id, the file record and its media rows
//! * `v1/rels`: the file library relations
//! * `v1/sobjects`: the storage object ids, then each object as
//!   `uuid + metadata + raw stream`
//!
//! This module only decodes the stream and plans the rows. Uploads and SQL
//! stay in `rpc`/`pg`, mirroring the split the v3 importer uses.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use transit::{Map, Value};
use uuid::Uuid;

use crate::archive::ArchiveLimits;
use crate::rows::{MediaRowPlan, ThumbnailRowPlan};
use crate::stored::{process_file_data, StoredFile, IGNORE_SYNC_WINDOW_MS};
use crate::write::{FileWritePlan, ImportWritePlan};

/// `penpot-magic-number` of `app.binfile.v1`.
pub const MAGIC: i64 = 800_099_563_638_710_213;

const MARK_HEADER: i8 = 1;
const MARK_STREAM: i8 = 2;
const MARK_UUID: i8 = 3;
const MARK_LABEL: i8 = 4;
const MARK_OBJ: i8 = 5;

const HEADER_LEN: usize = 17;

/// One decoded v1 archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Archive {
    /// Header version; always 1 for this reader.
    pub version: i64,
    pub files: Vec<File>,
    pub relations: Vec<Relation>,
    pub objects: Vec<Object>,
}

/// One file record and the media rows it carries.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub id: Uuid,
    pub name: String,
    pub revn: i64,
    pub vern: Option<i64>,
    pub version: Option<i64>,
    pub features: Vec<String>,
    pub is_shared: bool,
    pub has_media_trimmed: bool,
    pub data: Map,
    pub thumbnails: Vec<Thumbnail>,
    pub media: Vec<Media>,
}

/// One `file_media_object` row of the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub id: Uuid,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    pub is_local: bool,
    pub created_at_ms: Option<i64>,
}

/// One `file_tagged_object_thumbnail` row of the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Thumbnail {
    pub object_id: String,
    pub tag: String,
    pub media_id: Uuid,
}

/// One `file_library_rel` row of the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Relation {
    pub file_id: Uuid,
    pub library_file_id: Uuid,
    pub synced_at_ms: Option<i64>,
}

/// One storage object embedded in the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub id: Uuid,
    pub metadata: Map,
    pub content: Vec<u8>,
}

/// A malformed or unsupported v1 binfile.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("binfile v1 is shorter than its header")]
    Header,
    #[error("binfile v1 magic number does not match")]
    Magic,
    #[error("unsupported binfile version {0}")]
    Version(i64),
    #[error("zstd: {0}")]
    Zstd(String),
    #[error("fressian: {0}")]
    Fressian(String),
    #[error("unexpected mark {found}, expected {expected}")]
    Mark { found: i8, expected: i8 },
    #[error("unexpected label {found}, expected {expected}")]
    Label { found: String, expected: String },
    #[error("truncated binfile data")]
    Truncated,
    #[error("binfile entry of {0} bytes exceeds the import limit")]
    TooLarge(u64),
    #[error("inconsistent binfile: {0}")]
    Inconsistent(&'static str),
    #[error("invalid binfile field: {0}")]
    Invalid(&'static str),
}

/// Read one v1 binfile.
///
/// # Errors
///
/// Fails on a short or foreign header, an unknown version, a zstd or
/// Fressian failure, a misplaced mark or label, and any value that breaks
/// the v1 record shape.
pub fn read(bytes: &[u8], limits: &ArchiveLimits) -> Result<Archive, Error> {
    if bytes.len() < HEADER_LEN {
        return Err(Error::Header);
    }
    let mut header = Reader::new(bytes);
    header.expect(MARK_HEADER)?;
    if header.i64()? != MAGIC {
        return Err(Error::Magic);
    }
    let version = header.i64()?;
    if version != 1 {
        return Err(Error::Version(version));
    }

    let body = zstd_decompress(&bytes[HEADER_LEN..], limits.max_text_total_size)?;
    let mut reader = Reader::new(&body);

    expect_label(&mut reader, "v1/metadata", limits)?;
    let metadata = reader.obj(limits)?;
    let ids = metadata_ids(&metadata)?;

    expect_label(&mut reader, "v1/files", limits)?;
    let mut files = Vec::with_capacity(ids.len());
    for id in &ids {
        let file = reader.obj(limits)?;
        let media = reader.obj(limits)?;
        files.push(parse_file(*id, &file, &media)?);
    }

    expect_label(&mut reader, "v1/rels", limits)?;
    let relations = parse_relations(&reader.obj(limits)?)?;

    expect_label(&mut reader, "v1/sobjects", limits)?;
    let object_ids = parse_uuids(&reader.obj(limits)?, "storage object id")?;
    let mut objects = Vec::with_capacity(object_ids.len());
    for expected in object_ids {
        let id = reader.uuid()?;
        if id != expected {
            return Err(Error::Inconsistent("storage object id"));
        }
        let metadata = reader.obj(limits)?;
        let content = reader.stream(limits)?;
        objects.push(Object {
            id,
            metadata: metadata
                .as_map()
                .cloned()
                .ok_or(Error::Invalid("storage object metadata"))?,
            content,
        });
    }

    Ok(Archive {
        version,
        files,
        relations,
        objects,
    })
}

/// New ids the caller chose for every archived file and uploaded object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriteIds {
    pub files: BTreeMap<Uuid, Uuid>,
    pub objects: BTreeMap<Uuid, Uuid>,
}

/// Build the rows one v1 import writes.
///
/// Media row ids get fresh UUIDs here, and every reference is remapped
/// through the file and object ids the caller supplied. The first file takes
/// the caller's `name` when one was given, as `import-binfile` does.
///
/// # Errors
///
/// Returns an inconsistency for an unmapped storage object and an invalid
/// field for a file without a target id.
pub fn plan_write(
    archive: &Archive,
    ids: &WriteIds,
    timestamp_ms: i64,
    name: Option<&str>,
) -> Result<ImportWritePlan, Error> {
    let mut index = ids.files.clone();
    index.extend(ids.objects.iter().map(|(old, new)| (*old, *new)));
    for file in &archive.files {
        for media in &file.media {
            index.insert(media.id, Uuid::new_v4());
        }
    }

    let mut files = Vec::with_capacity(archive.files.len());
    for (position, file) in archive.files.iter().enumerate() {
        let file_id = *ids.files.get(&file.id).ok_or(Error::Invalid("file id"))?;
        let name = if position == 0 {
            name.unwrap_or(&file.name)
        } else {
            &file.name
        };
        files.push(FileWritePlan {
            file: StoredFile {
                id: file_id,
                name: name.to_owned(),
                revn: file.revn,
                vern: file.vern.and_then(|value| i32::try_from(value).ok()),
                version: file.version,
                created_at_ms: timestamp_ms,
                modified_at_ms: timestamp_ms,
                ignore_sync_until_ms: Some(timestamp_ms.saturating_add(IGNORE_SYNC_WINDOW_MS)),
                is_shared: Some(file.is_shared),
                has_media_trimmed: Some(file.has_media_trimmed),
                features: file.features.clone(),
                migrations: Vec::new(),
                generated_by: None,
                referer: None,
                data: process_file_data(Value::Map(file.data.clone()), file_id, &index),
            },
            media: file
                .media
                .iter()
                .map(|media| media_row(media, file_id, &index, timestamp_ms))
                .collect::<Result<_, _>>()?,
            thumbnails: file
                .thumbnails
                .iter()
                .map(|thumbnail| thumbnail_row(thumbnail, file_id, &index))
                .collect::<Result<_, _>>()?,
        });
    }

    let relations = archive
        .relations
        .iter()
        .filter_map(|relation| {
            Some((
                *ids.files.get(&relation.file_id)?,
                *ids.files.get(&relation.library_file_id)?,
            ))
        })
        .collect();

    Ok(ImportWritePlan {
        objects: Vec::new(),
        files,
        relations,
    })
}

fn media_row(
    media: &Media,
    file_id: Uuid,
    index: &BTreeMap<Uuid, Uuid>,
    timestamp_ms: i64,
) -> Result<MediaRowPlan, Error> {
    Ok(MediaRowPlan {
        id: *index.get(&media.id).ok_or(Error::Invalid("media id"))?,
        file_id,
        media_id: *index
            .get(&media.media_id)
            .ok_or(Error::Inconsistent("media storage object"))?,
        thumbnail_id: media
            .thumbnail_id
            .map(|id| {
                index
                    .get(&id)
                    .copied()
                    .ok_or(Error::Invalid("thumbnail id"))
            })
            .transpose()?,
        is_local: media.is_local,
        name: media.name.clone(),
        width: media.width,
        height: media.height,
        mtype: media.mtype.clone(),
        created_at_ms: media.created_at_ms.unwrap_or(timestamp_ms),
    })
}

fn thumbnail_row(
    thumbnail: &Thumbnail,
    file_id: Uuid,
    index: &BTreeMap<Uuid, Uuid>,
) -> Result<ThumbnailRowPlan, Error> {
    Ok(ThumbnailRowPlan {
        file_id,
        object_id: rewrite_thumbnail_object_id(&thumbnail.object_id, file_id),
        tag: thumbnail.tag.clone(),
        media_id: *index
            .get(&thumbnail.media_id)
            .ok_or(Error::Inconsistent("thumbnail storage object"))?,
    })
}

/// `remap-thumbnails` replaces the leading `<old file>/` with the new file id.
fn rewrite_thumbnail_object_id(object_id: &str, file_id: Uuid) -> String {
    match object_id.split_once('/') {
        Some((_, rest)) => format!("{file_id}/{rest}"),
        None => object_id.to_owned(),
    }
}

fn parse_file(id: Uuid, value: &Value, media: &Value) -> Result<File, Error> {
    let map = value.as_map().ok_or(Error::Invalid("file record"))?;
    let found = map
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or(Error::Invalid("file id"))?;
    if found != id {
        return Err(Error::Inconsistent("file id"));
    }

    Ok(File {
        id,
        name: map
            .get_kw("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        revn: map.get_kw("revn").and_then(Value::as_i64).unwrap_or(0),
        vern: map.get_kw("vern").and_then(Value::as_i64),
        version: map.get_kw("version").and_then(Value::as_i64),
        features: string_collection(map.get_kw("features")),
        is_shared: matches!(map.get_kw("is-shared"), Some(Value::Bool(true))),
        has_media_trimmed: matches!(map.get_kw("has-media-trimmed"), Some(Value::Bool(true))),
        data: map
            .get_kw("data")
            .and_then(Value::as_map)
            .cloned()
            .ok_or(Error::Invalid("file data"))?,
        thumbnails: parse_thumbnails(map.get_kw("thumbnails"))?,
        media: parse_media(media)?,
    })
}

fn parse_thumbnails(value: Option<&Value>) -> Result<Vec<Thumbnail>, Error> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(items) = value.items() else {
        return Ok(Vec::new());
    };
    items
        .into_iter()
        .map(|item| {
            let map = item.as_map().ok_or(Error::Invalid("thumbnail row"))?;
            Ok(Thumbnail {
                object_id: map
                    .get_kw("object-id")
                    .and_then(Value::as_str)
                    .ok_or(Error::Invalid("thumbnail object id"))?
                    .to_owned(),
                tag: map
                    .get_kw("tag")
                    .and_then(Value::as_str)
                    .ok_or(Error::Invalid("thumbnail tag"))?
                    .to_owned(),
                media_id: map
                    .get_kw("media-id")
                    .and_then(Value::as_uuid)
                    .ok_or(Error::Invalid("thumbnail media id"))?,
            })
        })
        .collect()
}

fn parse_media(value: &Value) -> Result<Vec<Media>, Error> {
    let Some(items) = value.items() else {
        return Ok(Vec::new());
    };
    items
        .into_iter()
        .map(|item| {
            let map = item.as_map().ok_or(Error::Invalid("media row"))?;
            Ok(Media {
                id: map
                    .get_kw("id")
                    .and_then(Value::as_uuid)
                    .ok_or(Error::Invalid("media id"))?,
                media_id: map
                    .get_kw("media-id")
                    .and_then(Value::as_uuid)
                    .ok_or(Error::Invalid("media storage id"))?,
                thumbnail_id: map.get_kw("thumbnail-id").and_then(Value::as_uuid),
                name: map
                    .get_kw("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                width: map.get_kw("width").and_then(Value::as_i64).unwrap_or(0),
                height: map.get_kw("height").and_then(Value::as_i64).unwrap_or(0),
                mtype: map
                    .get_kw("mtype")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                is_local: !matches!(map.get_kw("is-local"), Some(Value::Bool(false))),
                created_at_ms: map.get_kw("created-at").and_then(Value::as_i64),
            })
        })
        .collect()
}

fn parse_relations(value: &Value) -> Result<Vec<Relation>, Error> {
    let Some(items) = value.items() else {
        return Ok(Vec::new());
    };
    items
        .into_iter()
        .map(|item| {
            let map = item.as_map().ok_or(Error::Invalid("relation row"))?;
            Ok(Relation {
                file_id: map
                    .get_kw("file-id")
                    .and_then(Value::as_uuid)
                    .ok_or(Error::Invalid("relation file id"))?,
                library_file_id: map
                    .get_kw("library-file-id")
                    .and_then(Value::as_uuid)
                    .ok_or(Error::Invalid("relation library id"))?,
                synced_at_ms: map.get_kw("synced-at").and_then(Value::as_i64),
            })
        })
        .collect()
}

fn metadata_ids(value: &Value) -> Result<Vec<Uuid>, Error> {
    let map = value.as_map().ok_or(Error::Invalid("metadata"))?;
    let files = map
        .get_kw("files")
        .ok_or(Error::Invalid("metadata files"))?;
    parse_uuids(files, "file id")
}

fn parse_uuids(value: &Value, field: &'static str) -> Result<Vec<Uuid>, Error> {
    let items = value.items().ok_or(Error::Invalid(field))?;
    items
        .into_iter()
        .map(|item| item.as_uuid().ok_or(Error::Invalid(field)))
        .collect()
}

fn string_collection(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::items)
        .map(|items| {
            items
                .into_iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn expect_label(
    reader: &mut Reader<'_>,
    expected: &str,
    limits: &ArchiveLimits,
) -> Result<(), Error> {
    let found = reader.label(limits)?;
    if found != expected {
        return Err(Error::Label {
            found,
            expected: expected.to_owned(),
        });
    }
    Ok(())
}

fn zstd_decompress(input: &[u8], limit: u64) -> Result<Vec<u8>, Error> {
    let mut decoder =
        zstd::stream::read::Decoder::new(input).map_err(|error| Error::Zstd(error.to_string()))?;
    let mut out = Vec::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = decoder
            .read(&mut buffer)
            .map_err(|error| Error::Zstd(error.to_string()))?;
        if read == 0 {
            break;
        }
        let total = u64::try_from(out.len())
            .unwrap_or(u64::MAX)
            .saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if total > limit {
            return Err(Error::TooLarge(limit));
        }
        out.extend_from_slice(&buffer[..read]);
    }
    Ok(out)
}

struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], Error> {
        let end = self.position.checked_add(size).ok_or(Error::Truncated)?;
        let bytes = self.data.get(self.position..end).ok_or(Error::Truncated)?;
        self.position = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<i8, Error> {
        let byte = *self.take(1)?.first().ok_or(Error::Truncated)?;
        Ok(i8::from_be_bytes([byte]))
    }

    fn i64(&mut self) -> Result<i64, Error> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| Error::Truncated)?;
        Ok(i64::from_be_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| Error::Truncated)?;
        Ok(u64::from_be_bytes(bytes))
    }

    fn expect(&mut self, expected: i8) -> Result<(), Error> {
        let found = self.u8()?;
        if found != expected {
            return Err(Error::Mark { found, expected });
        }
        Ok(())
    }

    fn uuid(&mut self) -> Result<Uuid, Error> {
        self.expect(MARK_UUID)?;
        let high = self.u64()?;
        let low = self.u64()?;
        Ok(Uuid::from_u64_pair(high, low))
    }

    fn obj(&mut self, limits: &ArchiveLimits) -> Result<Value, Error> {
        self.expect(MARK_OBJ)?;
        let size = self.i64()?;
        if size <= 0 {
            return Err(Error::Invalid("object size"));
        }
        let size = u64::try_from(size).map_err(|_| Error::Invalid("object size"))?;
        if size > limits.max_binary_entry_size {
            return Err(Error::TooLarge(size));
        }
        let size = usize::try_from(size).map_err(|_| Error::Invalid("object size"))?;
        let bytes = self.take(size)?;
        fdata::decode_fressian(bytes).map_err(|error| Error::Fressian(error.to_string()))
    }

    fn label(&mut self, limits: &ArchiveLimits) -> Result<String, Error> {
        self.expect(MARK_LABEL)?;
        let value = self.obj(limits)?;
        value
            .as_keyword()
            .map(str::to_owned)
            .ok_or(Error::Invalid("label"))
    }

    fn stream(&mut self, limits: &ArchiveLimits) -> Result<Vec<u8>, Error> {
        self.expect(MARK_STREAM)?;
        let size = self.i64()?;
        if size < 0 {
            return Err(Error::Invalid("stream size"));
        }
        let size = u64::try_from(size).map_err(|_| Error::Invalid("stream size"))?;
        if size > limits.max_binary_entry_size {
            return Err(Error::TooLarge(size));
        }
        let size = usize::try_from(size).map_err(|_| Error::Invalid("stream size"))?;
        Ok(self.take(size)?.to_vec())
    }
}

/// Thumbnail media ids of every file, for the bucket choice.
#[must_use]
pub fn thumbnail_media_ids(archive: &Archive) -> BTreeSet<Uuid> {
    archive
        .files
        .iter()
        .flat_map(|file| file.thumbnails.iter().map(|thumbnail| thumbnail.media_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const FILE: u128 = 0x11;
    const PAGE: u128 = 0x22;
    const MEDIA: u128 = 0x33;
    const LIBRARY: u128 = 0x55;
    const STORAGE: u128 = 0x66;
    const THUMB_STORAGE: u128 = 0x77;

    fn uuid(value: u128) -> Uuid {
        Uuid::from_u128(value)
    }

    fn obj(value: &Value) -> Vec<u8> {
        let bytes = fdata::encode_fressian(value).expect("fressian");
        let mut out = vec![5_u8];
        out.extend_from_slice(&i64::try_from(bytes.len()).expect("size").to_be_bytes());
        out.extend_from_slice(&bytes);
        out
    }

    fn label(name: &str) -> Vec<u8> {
        let mut out = vec![4_u8];
        out.extend(obj(&Value::kw(name)));
        out
    }

    fn uuid_mark(id: Uuid) -> Vec<u8> {
        let (high, low) = id.as_u64_pair();
        let mut out = vec![3_u8];
        out.extend_from_slice(&i64::from_be_bytes(high.to_be_bytes()).to_be_bytes());
        out.extend_from_slice(&i64::from_be_bytes(low.to_be_bytes()).to_be_bytes());
        out
    }

    fn stream(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![2_u8];
        out.extend_from_slice(&i64::try_from(bytes.len()).expect("size").to_be_bytes());
        out.extend_from_slice(bytes);
        out
    }

    fn file_value() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(uuid(FILE))),
            (Value::kw("name"), Value::str("Example")),
            (Value::kw("revn"), Value::Integer(3)),
            (Value::kw("vern"), Value::Integer(1)),
            (
                Value::kw("features"),
                Value::Set([Value::str("design-tokens/v1")].into_iter().collect()),
            ),
            (Value::kw("is-shared"), Value::Bool(false)),
            (
                Value::kw("data"),
                Value::map([
                    (Value::kw("id"), Value::Uuid(uuid(FILE))),
                    (Value::kw("pages"), Value::vector([Value::Uuid(uuid(PAGE))])),
                    (
                        Value::kw("pages-index"),
                        Value::map([(
                            Value::Uuid(uuid(PAGE)),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(uuid(PAGE))),
                                (Value::kw("file-id"), Value::Uuid(uuid(FILE))),
                            ]),
                        )]),
                    ),
                    (
                        Value::kw("media"),
                        Value::map([(
                            Value::Uuid(uuid(MEDIA)),
                            Value::map([(Value::kw("id"), Value::Uuid(uuid(MEDIA)))]),
                        )]),
                    ),
                ]),
            ),
            (
                Value::kw("thumbnails"),
                Value::vector([Value::map([
                    (
                        Value::kw("object-id"),
                        Value::str(format!("{}/{PAGE}/frame/full", uuid(FILE))),
                    ),
                    (Value::kw("tag"), Value::str("full")),
                    (Value::kw("media-id"), Value::Uuid(uuid(THUMB_STORAGE))),
                ])]),
            ),
        ])
    }

    fn media_value() -> Value {
        Value::vector([Value::map([
            (Value::kw("id"), Value::Uuid(uuid(MEDIA))),
            (Value::kw("file-id"), Value::Uuid(uuid(FILE))),
            (Value::kw("media-id"), Value::Uuid(uuid(STORAGE))),
            (Value::kw("thumbnail-id"), Value::Uuid(uuid(THUMB_STORAGE))),
            (Value::kw("name"), Value::str("a.png")),
            (Value::kw("width"), Value::Integer(4)),
            (Value::kw("height"), Value::Integer(5)),
            (Value::kw("mtype"), Value::str("image/png")),
            (Value::kw("is-local"), Value::Bool(true)),
        ])])
    }

    fn archive_bytes(with_media: bool) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(label("v1/metadata"));
        body.extend(obj(&Value::map([
            (Value::kw("version"), Value::map([])),
            (Value::kw("files"), Value::vector([Value::Uuid(uuid(FILE))])),
        ])));
        body.extend(label("v1/files"));
        body.extend(obj(&file_value()));
        let media = if with_media {
            media_value()
        } else {
            Value::Nil
        };
        body.extend(obj(&media));
        body.extend(label("v1/rels"));
        body.extend(obj(&Value::vector([Value::map([
            (Value::kw("file-id"), Value::Uuid(uuid(FILE))),
            (Value::kw("library-file-id"), Value::Uuid(uuid(LIBRARY))),
        ])])));
        body.extend(label("v1/sobjects"));
        body.extend(obj(&Value::vector([
            Value::Uuid(uuid(STORAGE)),
            Value::Uuid(uuid(THUMB_STORAGE)),
        ])));
        for (id, kind, bytes) in [
            (uuid(STORAGE), "image/png", b"png".as_slice()),
            (uuid(THUMB_STORAGE), "image/jpeg", b"jpg".as_slice()),
        ] {
            body.extend(uuid_mark(id));
            body.extend(obj(&Value::map([
                (Value::kw("id"), Value::Uuid(id)),
                (
                    Value::kw("size"),
                    Value::Integer(i64::try_from(bytes.len()).expect("size")),
                ),
                (Value::kw("content-type"), Value::str(kind)),
            ])));
            body.extend(stream(bytes));
        }

        let mut encoded = zstd::stream::write::Encoder::new(Vec::new(), 3).expect("encoder");
        encoded.write_all(&body).expect("write");
        let compressed = encoded.finish().expect("finish");

        let mut out = vec![1_u8];
        out.extend_from_slice(&MAGIC.to_be_bytes());
        out.extend_from_slice(&1_i64.to_be_bytes());
        out.extend_from_slice(&compressed);
        out
    }

    #[test]
    fn reads_every_section() {
        let archive = read(&archive_bytes(true), &ArchiveLimits::default()).expect("read");
        assert_eq!(archive.version, 1);
        assert_eq!(archive.files.len(), 1);
        let file = &archive.files[0];
        assert_eq!(file.id, uuid(FILE));
        assert_eq!(file.name, "Example");
        assert_eq!(file.revn, 3);
        assert_eq!(file.vern, Some(1));
        assert_eq!(file.features, ["design-tokens/v1"]);
        assert_eq!(file.media.len(), 1);
        assert_eq!(file.media[0].name, "a.png");
        assert_eq!(file.thumbnails.len(), 1);
        assert_eq!(archive.relations.len(), 1);
        assert_eq!(archive.relations[0].library_file_id, uuid(LIBRARY));
        assert_eq!(archive.objects.len(), 2);
        assert_eq!(archive.objects[0].content, b"png");
        assert_eq!(
            archive.objects[1]
                .metadata
                .get_kw("content-type")
                .and_then(Value::as_str),
            Some("image/jpeg")
        );
        assert_eq!(
            thumbnail_media_ids(&archive),
            BTreeSet::from([uuid(THUMB_STORAGE)])
        );
    }

    #[test]
    fn accepts_a_file_without_media() {
        let archive = read(&archive_bytes(false), &ArchiveLimits::default()).expect("read");
        assert!(archive.files[0].media.is_empty());
    }

    #[test]
    fn rejects_a_foreign_header() {
        let mut bytes = archive_bytes(true);
        bytes[0] = 9;
        assert!(matches!(
            read(&bytes, &ArchiveLimits::default()),
            Err(Error::Mark { .. })
        ));

        let mut bytes = archive_bytes(true);
        bytes[1..9].copy_from_slice(&0_i64.to_be_bytes());
        assert!(matches!(
            read(&bytes, &ArchiveLimits::default()),
            Err(Error::Magic)
        ));
    }

    #[test]
    fn rejects_a_misplaced_label() {
        let mut body = label("v1/files");
        body.extend(obj(&Value::Nil));
        let mut encoded = zstd::stream::write::Encoder::new(Vec::new(), 3).expect("encoder");
        encoded.write_all(&body).expect("write");
        let compressed = encoded.finish().expect("finish");
        let mut bytes = vec![1_u8];
        bytes.extend_from_slice(&MAGIC.to_be_bytes());
        bytes.extend_from_slice(&1_i64.to_be_bytes());
        bytes.extend_from_slice(&compressed);
        assert!(matches!(
            read(&bytes, &ArchiveLimits::default()),
            Err(Error::Label { .. })
        ));
    }

    #[test]
    fn plans_rows_with_fresh_ids() {
        let archive = read(&archive_bytes(true), &ArchiveLimits::default()).expect("read");
        let ids = WriteIds {
            files: [(uuid(FILE), uuid(0x99))].into_iter().collect(),
            objects: [
                (uuid(STORAGE), uuid(0xaa)),
                (uuid(THUMB_STORAGE), uuid(0xbb)),
            ]
            .into_iter()
            .collect(),
        };
        let write = plan_write(&archive, &ids, 4242, Some("Import")).expect("plan");

        assert!(write.objects.is_empty());
        assert_eq!(write.files.len(), 1);
        let file = &write.files[0];
        assert_eq!(file.file.id, uuid(0x99));
        assert_eq!(file.file.name, "Import");
        assert_eq!(file.file.created_at_ms, 4242);
        assert_eq!(file.file.ignore_sync_until_ms, Some(9242));
        assert_eq!(file.media.len(), 1);
        assert_eq!(file.media[0].file_id, uuid(0x99));
        assert_eq!(file.media[0].media_id, uuid(0xaa));
        assert_eq!(file.media[0].thumbnail_id, Some(uuid(0xbb)));
        assert_eq!(file.media[0].created_at_ms, 4242);
        assert_eq!(file.thumbnails[0].media_id, uuid(0xbb));
        assert_eq!(
            file.thumbnails[0].object_id,
            format!("{}/{PAGE}/frame/full", uuid(0x99))
        );

        let Value::Map(data) = &file.file.data else {
            panic!("expected data")
        };
        assert_eq!(data.get_kw("id"), Some(&Value::Uuid(uuid(0x99))));
        let page = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(uuid(PAGE))))
            .and_then(Value::as_map)
            .expect("page");
        assert_eq!(page.get_kw("file-id"), Some(&Value::Uuid(uuid(0x99))));

        assert!(write.relations.is_empty());
    }

    #[test]
    fn drops_relations_to_files_outside_the_archive() {
        let archive = read(&archive_bytes(true), &ArchiveLimits::default()).expect("read");
        let ids = WriteIds {
            files: [(uuid(FILE), uuid(0x99))].into_iter().collect(),
            objects: [
                (uuid(STORAGE), uuid(STORAGE)),
                (uuid(THUMB_STORAGE), uuid(THUMB_STORAGE)),
            ]
            .into_iter()
            .collect(),
        };
        let write = plan_write(&archive, &ids, 0, None).expect("plan");
        assert!(write.relations.is_empty());
        assert_eq!(write.files[0].file.name, "Example");
    }
}
