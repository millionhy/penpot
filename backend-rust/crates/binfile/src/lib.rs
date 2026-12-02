//! Binfile (`.penpot` archive) support.
//!
//! `app.binfile.v3` writes every entry as JSON. The values come from the
//! decoded file data, so they are transit [`transit::Value`] instances: maps
//! keep keyword keys, sets stay sets and instants stay millisecond values.
//! This crate turns those values into the JSON documents the archive carries.

pub mod archive;
pub mod assemble;
pub mod document;
pub mod dtcg;
pub mod import;
pub mod index;
pub mod json;
pub mod layout;
pub mod manifest;
pub mod media;
pub mod merge;
pub mod relink;
pub mod resolution;
pub mod rows;
pub mod shape;
pub mod stored;
pub mod typed;
pub mod v1;
pub mod write;

pub use archive::{
    read_archive, ArchiveError, ArchiveLimits, DEFAULT_MAX_BINARY_ENTRY_SIZE,
    DEFAULT_MAX_TEXT_ENTRY_SIZE, DEFAULT_MAX_TEXT_TOTAL_SIZE, DEFAULT_MAX_ZIP_ENTRIES,
};
pub use assemble::{assemble_file, assemble_import, ImportedFile, ImportedPage};
pub use document::{DocumentError, FileDoc, PageDoc, DEFAULT_REVN};
pub use dtcg::{export_dtcg, import_dtcg, DtcgError};
pub use import::{
    object_hash, object_remap, plan_import, FilePlan, ImportError, ImportPlan, MediaDocument,
    StorageObjectPlan, ThumbnailDocument,
};
pub use index::{
    index_archive, index_entries, ArchiveIndex, CategoryEntry, IndexedEntry, ObjectEntry,
    PageEntry, ShapeEntry, ThumbnailEntry,
};
pub use json::{camel_key, kebab_key, kebabize, to_json, JsonError};
pub use layout::{
    detach_external_references, export_entries, manifest_files, manifest_json, slugify_name,
    ExportFile, ExportType, ExternalLibrary, FileEntry, LayoutError, LayoutOptions, ManifestFile,
    Relation,
};
pub use manifest::{
    Manifest, ManifestError, ManifestFile as ManifestFileEntry, ManifestLibrary, IMPORT_VERSION,
    MANIFEST_KIND,
};
pub use media::{mtype_extension, storage_object_json, thumbnail_json, MediaEntry};
pub use merge::absorb_assets;
pub use relink::{lookup, relink_colors, relink_media, relink_refs};
pub use resolution::{
    build as build_resolution, DoneEntry, FileResolution, LinkDecisions, PendingEntry, Resolution,
    SharedLibraryFile,
};
pub use rows::{media_rows, thumbnail_rows, MediaRowPlan, ThumbnailRowPlan};
pub use shape::{ShapeDoc, ROOT_SHAPE_ID};
pub use stored::{process_file_data, stored_file, StoredFile, IGNORE_SYNC_WINDOW_MS};
pub use typed::{svg_attrs_from_json, value_from_json, KEYWORD_VALUE_KEYS};
pub use v1::{
    plan_write as plan_v1_write, read as read_v1, thumbnail_media_ids, Archive as V1Archive,
    Error as V1Error, WriteIds as V1WriteIds,
};
pub use write::{plan_write, FileWritePlan, ImportWritePlan};
