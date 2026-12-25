//! Why a catalog was refused.

use crate::{NameFault, PathFault};

/// Why a catalog was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    /// The catalog is larger than the limit of the caller.
    #[error("the catalog is larger than {limit} bytes")]
    TooLarge {
        /// The limit in bytes.
        limit: u64,
    },
    /// The catalog is not one JSON document, for example because it was cut off.
    #[error("the catalog is not valid JSON: {detail}")]
    Syntax {
        /// What the JSON reader found.
        detail: String,
    },
    /// The catalog is of a schema version this program does not read.
    #[error("the catalog has schema version {found}; this program reads version {supported}")]
    UnsupportedSchemaVersion {
        /// The version in the file.
        found: u64,
        /// The version this program reads.
        supported: u32,
    },
    /// A field is missing, unknown, written twice or of the wrong kind.
    #[error("the file is not a catalog: {detail}")]
    Format {
        /// What was found and what was expected.
        detail: String,
    },
    /// A value is not allowed.
    #[error("the catalog is not valid: {field}: {reason}")]
    Invalid {
        /// The field, for example `entries[2].files`.
        field: String,
        /// What is wrong with the value.
        reason: String,
    },
    /// A file path could leave the folder of its entry or is not portable.
    #[error("the catalog is not valid: {field}: {fault}")]
    Path {
        /// The field, for example `entries[0].files[1].path`.
        field: String,
        /// What is wrong with the path.
        fault: PathFault,
    },
    /// An entry id or a version is not a safe folder name.
    #[error("the catalog is not valid: {field}: {fault}")]
    Name {
        /// The field, for example `entries[0].id`.
        field: String,
        /// What is wrong with the name.
        fault: NameFault,
    },
    /// Two entries have the same id.
    #[error("the catalog lists the entry \"{id}\" more than once")]
    DuplicateEntry {
        /// The id.
        id: String,
    },
    /// Two files of an entry are the same file on a system that ignores case, or one is
    /// inside the other.
    #[error("the entry \"{entry}\" lists \"{path}\" and \"{other}\", which collide on disk")]
    DuplicatePath {
        /// The id of the entry.
        entry: String,
        /// The later path.
        path: String,
        /// The earlier path it collides with.
        other: String,
    },
    /// An entry depends on an entry the catalog does not list.
    #[error("the entry \"{entry}\" depends on \"{dependency}\", which the catalog does not list")]
    UnknownDependency {
        /// The id of the entry.
        entry: String,
        /// The missing id.
        dependency: String,
    },
    /// Entries depend on each other in a circle.
    #[error("the entries depend on each other in a circle: {}", entries.join(" -> "))]
    DependencyCycle {
        /// The circle, starting and ending with the same id.
        entries: Vec<String>,
    },
    /// The catalog cannot be written.
    #[error("the catalog cannot be written: {detail}")]
    NotWritable {
        /// What the writer found.
        detail: String,
    },
}

impl CatalogError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "EL-COMP-001",
            Self::Syntax { .. } => "EL-COMP-002",
            Self::UnsupportedSchemaVersion { .. } => "EL-COMP-003",
            Self::Format { .. } => "EL-COMP-004",
            Self::Invalid { .. } => "EL-COMP-005",
            Self::Path { .. } => "EL-COMP-006",
            Self::Name { .. } => "EL-COMP-007",
            Self::DuplicateEntry { .. } => "EL-COMP-008",
            Self::DuplicatePath { .. } => "EL-COMP-009",
            Self::UnknownDependency { .. } => "EL-COMP-010",
            Self::DependencyCycle { .. } => "EL-COMP-011",
            Self::NotWritable { .. } => "EL-COMP-012",
        }
    }
}
