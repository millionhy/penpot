//! External library resolution for v3 imports.
//!
//! `app.binfile.v3/resolve-and-link-libraries` groups every manifest
//! `externalLibraries` entry by the imported file that used it. A single
//! candidate the caller can edit becomes `done`; several candidates become
//! `pending` with the candidates the caller must choose from. Libraries with
//! no candidate, or an empty slug, are absent from the answer.

use std::collections::{BTreeMap, BTreeSet};

use transit::Value;
use uuid::Uuid;

use crate::manifest::ManifestLibrary;

/// One shared file in the target team that matched an external library slug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedLibraryFile {
    pub id: Uuid,
    pub name: String,
    pub project_id: Uuid,
    pub project_name: String,
}

/// Archived external library id -> target library file id.
pub type LinkDecisions = BTreeMap<Uuid, Uuid>;

/// One auto-linked external library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneEntry {
    pub id: Uuid,
    pub name: String,
    pub linked_to: Uuid,
}

/// One external library that needs the caller to choose a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEntry {
    pub id: Uuid,
    pub name: String,
    pub candidates: Vec<SharedLibraryFile>,
}

/// The resolution entries for one imported file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileResolution {
    pub id: Uuid,
    pub name: String,
    pub done: Vec<DoneEntry>,
    pub pending: Vec<PendingEntry>,
}

/// `{:file-id {:id .. :name .. :done [..] :pending [..]}}`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resolution {
    /// Keyed by the imported (new) file id.
    files: BTreeMap<Uuid, FileResolution>,
}

impl Resolution {
    /// Whether no library needed resolution.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The per-file entries, keyed by imported file id.
    #[must_use]
    pub fn files(&self) -> &BTreeMap<Uuid, FileResolution> {
        &self.files
    }

    /// Transit value of the `:resolution` key.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let entries = self
            .files
            .iter()
            .map(|(id, file)| (Value::Uuid(*id), file_value(file)))
            .collect();
        Value::Map(entries)
    }
}

/// Group the manifest libraries by the imported files that used them.
///
/// `file_ids` maps every archived file id to its target id, and
/// `files_info` carries the target id and manifest name of every imported
/// file. `matches` and `decisions` are keyed by the archived external
/// library id.
#[must_use]
pub fn build(
    libraries: &[ManifestLibrary],
    file_ids: &BTreeMap<Uuid, Uuid>,
    files_info: &BTreeMap<Uuid, String>,
    matches: &BTreeMap<Uuid, Vec<SharedLibraryFile>>,
    decisions: &LinkDecisions,
) -> Resolution {
    let mut resolution = Resolution::default();

    for library in libraries {
        if library.slug.is_empty() {
            continue;
        }
        let used_by: BTreeSet<Uuid> = library
            .used_by
            .iter()
            .filter_map(|old| file_ids.get(old).copied())
            .filter(|id| files_info.contains_key(id))
            .collect();
        if used_by.is_empty() {
            continue;
        }

        if let Some(target) = decisions.get(&library.id) {
            let entry = DoneEntry {
                id: library.id,
                name: library.name.clone(),
                linked_to: *target,
            };
            for file_id in used_by {
                let file = resolution.file(file_id, files_info);
                file.done.push(entry.clone());
            }
            continue;
        }

        let Some(candidates) = matches.get(&library.id) else {
            continue;
        };
        if candidates.is_empty() {
            continue;
        }
        let entry = PendingEntry {
            id: library.id,
            name: library.name.clone(),
            candidates: candidates.clone(),
        };
        for file_id in used_by {
            let file = resolution.file(file_id, files_info);
            file.pending.push(entry.clone());
        }
    }

    resolution
}

impl Resolution {
    fn file<'a>(
        &'a mut self,
        id: Uuid,
        files_info: &BTreeMap<Uuid, String>,
    ) -> &'a mut FileResolution {
        self.files.entry(id).or_insert_with(|| FileResolution {
            id,
            name: files_info.get(&id).cloned().unwrap_or_default(),
            done: Vec::new(),
            pending: Vec::new(),
        })
    }
}

fn file_value(file: &FileResolution) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(file.id)),
        (Value::kw("name"), Value::str(file.name.clone())),
        (
            Value::kw("done"),
            Value::vector(file.done.iter().map(done_value)),
        ),
        (
            Value::kw("pending"),
            Value::vector(file.pending.iter().map(pending_value)),
        ),
    ])
}

fn done_value(entry: &DoneEntry) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(entry.id)),
        (Value::kw("name"), Value::str(entry.name.clone())),
        (Value::kw("linked-to"), Value::Uuid(entry.linked_to)),
    ])
}

fn pending_value(entry: &PendingEntry) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(entry.id)),
        (Value::kw("name"), Value::str(entry.name.clone())),
        (
            Value::kw("candidates"),
            Value::vector(entry.candidates.iter().map(candidate_value)),
        ),
    ])
}

fn candidate_value(candidate: &SharedLibraryFile) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(candidate.id)),
        (Value::kw("name"), Value::str(candidate.name.clone())),
        (Value::kw("project-id"), Value::Uuid(candidate.project_id)),
        (
            Value::kw("project-name"),
            Value::str(candidate.project_name.clone()),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(value: u128) -> Uuid {
        Uuid::from_u128(value)
    }

    fn library(slug: &str, used_by: &[Uuid]) -> ManifestLibrary {
        ManifestLibrary {
            id: uuid(1),
            name: String::from("Icons Library"),
            slug: slug.to_owned(),
            used_by: used_by.to_vec(),
        }
    }

    fn candidate(id: u128) -> SharedLibraryFile {
        SharedLibraryFile {
            id: uuid(id),
            name: String::from("Icons Library"),
            project_id: uuid(90),
            project_name: String::from("Drafts"),
        }
    }

    #[test]
    fn records_a_link_only_for_files_that_used_the_library() {
        let file_ids = [(uuid(10), uuid(100))].into_iter().collect();
        let files_info = [(uuid(100), String::from("Imported"))]
            .into_iter()
            .collect();
        let matches = [(uuid(1), vec![candidate(200)])].into_iter().collect();
        let decisions = [(uuid(1), uuid(200))].into_iter().collect();

        let resolution = build(
            &[library("icons-library", &[uuid(10), uuid(11)])],
            &file_ids,
            &files_info,
            &matches,
            &decisions,
        );

        let file = &resolution.files()[&uuid(100)];
        assert_eq!(file.name, "Imported");
        assert_eq!(file.done.len(), 1);
        assert_eq!(file.done[0].linked_to, uuid(200));
        assert!(file.pending.is_empty());
    }

    #[test]
    fn records_candidates_when_no_decision_exists() {
        let file_ids = [(uuid(10), uuid(100))].into_iter().collect();
        let files_info = [(uuid(100), String::from("Imported"))]
            .into_iter()
            .collect();
        let matches = [(uuid(1), vec![candidate(200), candidate(201)])]
            .into_iter()
            .collect();

        let resolution = build(
            &[library("icons-library", &[uuid(10)])],
            &file_ids,
            &files_info,
            &matches,
            &LinkDecisions::default(),
        );

        let file = &resolution.files()[&uuid(100)];
        assert!(file.done.is_empty());
        assert_eq!(file.pending.len(), 1);
        assert_eq!(file.pending[0].candidates.len(), 2);
        assert_eq!(file.pending[0].candidates[0].project_name, "Drafts");
    }

    #[test]
    fn skips_empty_slugs_and_missing_candidates() {
        let file_ids = [(uuid(10), uuid(100))].into_iter().collect();
        let files_info = [(uuid(100), String::from("Imported"))]
            .into_iter()
            .collect();
        let resolution = build(
            &[library("", &[uuid(10)]), library("missing", &[uuid(10)])],
            &file_ids,
            &files_info,
            &BTreeMap::new(),
            &LinkDecisions::default(),
        );
        assert!(resolution.is_empty());
    }

    #[test]
    fn encodes_the_reference_answer_shape() {
        let file_ids = [(uuid(10), uuid(100))].into_iter().collect();
        let files_info = [(uuid(100), String::from("Imported"))]
            .into_iter()
            .collect();
        let matches = [(uuid(1), vec![candidate(200)])].into_iter().collect();
        let decisions = [(uuid(1), uuid(200))].into_iter().collect();
        let resolution = build(
            &[library("icons-library", &[uuid(10)])],
            &file_ids,
            &files_info,
            &matches,
            &decisions,
        );

        let Value::Map(top) = resolution.to_value() else {
            panic!("expected map")
        };
        let Some(Value::Map(file)) = top.get(&Value::Uuid(uuid(100))) else {
            panic!("expected file entry")
        };
        assert_eq!(file.get_kw("name"), Some(&Value::str("Imported")));
        let Some(Value::List(done)) = file.get_kw("done") else {
            panic!("expected done list")
        };
        let Value::Map(entry) = &done[0] else {
            panic!("expected done entry")
        };
        assert_eq!(entry.get_kw("linked-to"), Some(&Value::Uuid(uuid(200))));
    }
}
