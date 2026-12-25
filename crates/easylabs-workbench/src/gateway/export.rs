//! Exporting the model of a run to a folder other programs read.

use std::path::PathBuf;

/// How a run is exported. The default is the last checkpoint without a time, so that the
/// same checkpoint gives the same bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportChoice {
    /// The step of the checkpoint; the last checkpoint of the run if none.
    pub step: Option<u64>,
    /// Whether the description in the folder records when it was made.
    pub record_time: bool,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportInfo {
    /// The folder, for "Open folder". The window shows only its last name
    /// ([`folder_name`](Self::folder_name)): the folders above it are the user's own.
    pub folder: PathBuf,
    /// The step of the exported checkpoint.
    pub step: u64,
    /// Whether the run had finished with this checkpoint; otherwise the model is one from
    /// the middle of its training.
    pub finished: bool,
    /// The names the weights carry.
    pub naming: ExportNaming,
    /// The files in the folder, the description included.
    pub files: Vec<ExportedFile>,
    /// The adapter added into the weights, for a run that trained one.
    pub adapter: Option<ExportedAdapter>,
}

/// The adapter of an exported run. Its numbers are added into the weights, so that the model
/// needs it no longer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedAdapter {
    /// Its rank.
    pub rank: u32,
    /// The name of the file in the folder that holds the adapter alone. None if an earlier
    /// version of the built-in blocks trained it: such a file would not say so.
    pub file: Option<String>,
}

impl ExportInfo {
    /// The last name of the folder, to show.
    pub fn folder_name(&self) -> String {
        self.folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// A file of an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedFile {
    /// Its name in the folder.
    pub name: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// How the weights in an export are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportNaming {
    /// As in EasyLabs: `<node>/<name>`.
    Easylabs,
    /// As in the transformers library, for a model built like Llama.
    Transformers,
}

impl ExportNaming {
    /// The key of the sentence that explains the names, in the texts of `easylabs-i18n`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Easylabs => "export.names_easylabs",
            Self::Transformers => "export.names_transformers",
        }
    }
}
