//! The catalog: the list of every component that can be added, with where it comes from,
//! what it is made of and what it needs.
//!
//! A catalog is a JSON file:
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "revision": 7,
//!   "entries": [{
//!     "id": "models.tiny",
//!     "category": "models",
//!     "title": {"en": "Tiny model", "de": "Kleines Modell"},
//!     "purpose": {"en": "For first steps.", "de": "Für erste Schritte."},
//!     "version": "1.0.0",
//!     "license": "Apache-2.0",
//!     "source": "https://example.invalid/tiny",
//!     "availability": "published",
//!     "files": [{"path": "model.bin", "bytes": 3, "sha256": "<64 hex digits>"}],
//!     "requirements": {"os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0},
//!     "depends_on": []
//!   }]
//! }
//! ```
//!
//! The revision only grows: "check for updates" takes a catalog only if its revision is
//! higher. A catalog is not trusted; [`Catalog::from_json`] checks every value against the
//! [`CatalogLimits`] of the caller before anything is installed from it.

mod check;
mod error;

pub(crate) use check::{check_file_list, is_sha256, text as check_text};
pub use error::CatalogError;

use crate::{CatalogLimits, Requirements, json};
use easylabs_ir::{Language, fingerprint_json};
use serde::{Deserialize, Serialize};

/// The version of the catalog format this program reads and writes.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;

/// The catalog that ships with the program, so that the list can be shown without network.
const BUILT_IN: &[u8] = include_bytes!("../../catalog/components.json");

/// The area of the settings an entry is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    /// Ways to compute: a worker for a graphics card maker, or a remote runtime.
    Compute,
    /// Open models, each with the runtime it needs.
    Models,
    /// Larger example datasets.
    Data,
    /// Extension packages.
    Extensions,
}

/// A text for people in English and German.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizedText {
    /// The English text.
    pub en: String,
    /// The German text.
    pub de: String,
}

impl LocalizedText {
    /// The text in `language`.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::En => &self.en,
            Language::De => &self.de,
        }
    }
}

/// Whether the files of an entry are published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// The files are published and listed with size and checksum.
    Published,
    /// The entry is announced; it lists no files yet and cannot be installed.
    NotYetAvailable,
}

/// One file of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSpec {
    /// The path below the folder of the entry, written with `/`; see
    /// [`check_relative_path`](crate::check_relative_path).
    pub path: String,
    /// The size in bytes.
    pub bytes: u64,
    /// The SHA-256 checksum as 64 lower-case hex digits.
    pub sha256: String,
}

/// One component that can be added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The id, unique in the catalog and the name of the entry's folder; see
    /// [`check_entry_id`](crate::check_entry_id).
    pub id: String,
    /// The area it is shown in.
    pub category: Category,
    /// A short name.
    pub title: LocalizedText,
    /// What it is good for.
    pub purpose: LocalizedText,
    /// The version of the files; see [`check_version`](crate::check_version).
    pub version: String,
    /// The licence, for example as an SPDX expression.
    pub license: String,
    /// Where the files come from, as an address for people.
    pub source: String,
    /// Whether the files are published.
    pub availability: Availability,
    /// The files; empty exactly when the entry is not yet available.
    pub files: Vec<FileSpec>,
    /// What the entry needs from the computer.
    pub requirements: Requirements,
    /// The ids of the entries that have to be installed before this one.
    pub depends_on: Vec<String>,
}

impl Entry {
    /// The size of all files together, in bytes.
    pub fn total_bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0, |total: u64, file| total.saturating_add(file.bytes))
    }
}

/// The form of a catalog file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    revision: u64,
    entries: Vec<Entry>,
}

/// A catalog whose every value has been checked.
///
/// The only way to get one is [`Catalog::from_json`] (or [`Catalog::built_in`]), so a
/// `Catalog` in hand is always valid under the limits it was read with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    revision: u64,
    entries: Vec<Entry>,
}

impl Catalog {
    /// Reads and checks a catalog from the bytes of its file.
    pub fn from_json(bytes: &[u8], limits: &CatalogLimits) -> Result<Self, CatalogError> {
        if u64::try_from(bytes.len()).map_or(true, |length| length > limits.max_catalog_bytes) {
            return Err(CatalogError::TooLarge {
                limit: limits.max_catalog_bytes,
            });
        }
        let document: Document =
            json::decode(bytes, CATALOG_SCHEMA_VERSION).map_err(|fault| match fault {
                json::Fault::Syntax(detail) => CatalogError::Syntax { detail },
                json::Fault::Version(found) => CatalogError::UnsupportedSchemaVersion {
                    found,
                    supported: CATALOG_SCHEMA_VERSION,
                },
                json::Fault::Format(detail) => CatalogError::Format { detail },
            })?;
        check::entries(&document.entries, limits)?;
        Ok(Self {
            revision: document.revision,
            entries: document.entries,
        })
    }

    /// A catalog of `entries` that the program put together itself, checked like a file.
    pub(crate) fn from_entries(
        revision: u64,
        entries: Vec<Entry>,
        limits: &CatalogLimits,
    ) -> Result<Self, CatalogError> {
        if entries.len() > limits.max_entries {
            return Err(CatalogError::Invalid {
                field: "entries".to_owned(),
                reason: format!(
                    "{} entries are over the limit of {}",
                    entries.len(),
                    limits.max_entries
                ),
            });
        }
        check::entries(&entries, limits)?;
        Ok(Self { revision, entries })
    }

    /// The catalog that ships with the program, checked against `limits`.
    pub fn built_in(limits: &CatalogLimits) -> Result<Self, CatalogError> {
        Self::from_json(BUILT_IN, limits)
    }

    /// The revision; a later catalog has a higher one.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The entries in the order of the file.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry with `id`.
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The entry `id` and every entry it depends on, directly or not, each once, in an
    /// order in which each comes after what it depends on; `id` is last. `None` if the
    /// catalog does not list `id`.
    pub fn with_dependencies(&self, id: &str) -> Option<Vec<&Entry>> {
        let root = self.entry(id)?;
        let mut order: Vec<&Entry> = Vec::new();
        let mut placed = std::collections::BTreeSet::new();
        // Depth-first walk without recursion; the catalog check ruled out circles.
        let mut path: Vec<(&Entry, usize)> = vec![(root, 0)];
        while let Some(&(current, next)) = path.last() {
            match current.depends_on.get(next) {
                Some(dependency) => {
                    if let Some(top) = path.last_mut() {
                        top.1 += 1;
                    }
                    let on_path = path.iter().any(|(step, _)| step.id == *dependency);
                    if !placed.contains(dependency.as_str())
                        && !on_path
                        && let Some(found) = self.entry(dependency)
                    {
                        path.push((found, 0));
                    }
                }
                None => {
                    if placed.insert(current.id.as_str()) {
                        order.push(current);
                    }
                    path.pop();
                }
            }
        }
        Some(order)
    }

    fn document(&self) -> Document {
        Document {
            schema_version: CATALOG_SCHEMA_VERSION,
            revision: self.revision,
            entries: self.entries.clone(),
        }
    }

    /// The catalog as the bytes of a JSON file.
    pub fn to_json(&self) -> Result<Vec<u8>, CatalogError> {
        json::encode(&self.document()).map_err(|detail| CatalogError::NotWritable { detail })
    }

    /// The identity of the content: SHA-256 over its canonical JSON form, so that spacing
    /// and key order do not change it.
    pub fn fingerprint(&self) -> Result<String, CatalogError> {
        serde_json::to_value(self.document())
            .map(|value| fingerprint_json(&value))
            .map_err(|error| CatalogError::NotWritable {
                detail: error.to_string(),
            })
    }
}
