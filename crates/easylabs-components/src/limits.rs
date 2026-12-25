//! The bounds the caller sets for everything that comes from a catalog or a source.

use serde::{Deserialize, Serialize};

/// Bounds for catalogs, receipts and downloads.
///
/// A catalog and the files it lists are not trusted, so every size and count in them is
/// held against these values. There are no built-in values: the caller fills them, for
/// example from the safety profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogLimits {
    /// The largest catalog file, in bytes. It also bounds the receipt of an installed entry,
    /// which lists no more than the catalog entry it was made from.
    pub max_catalog_bytes: u64,
    /// The most entries one catalog may list.
    pub max_entries: usize,
    /// The most files one entry may list.
    pub max_files_per_entry: usize,
    /// The largest single file of an entry, in bytes.
    pub max_file_bytes: u64,
    /// The most other entries one entry may depend on.
    pub max_dependencies: usize,
    /// The longest entry id or version, in bytes.
    pub max_name_bytes: usize,
    /// The longest relative file path, in bytes.
    pub max_path_bytes: usize,
    /// The longest text for people (title, purpose, licence, source), in bytes.
    pub max_text_bytes: usize,
}
