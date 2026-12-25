//! `models.lock.toml`: where each model file came from and what it has to hash to.
//!
//! The list belongs to the user. EasyLabs records source, revision and checksum when a model
//! is added. A file of a model is opened with [`LockedFile::open_verified`], which checks
//! its size and checksum before it hands the file out.

use crate::{FileKind, FormatError, Limits, SCHEMA_VERSION, TomlFile, checks::Checker};
use serde::{Deserialize, Serialize};

/// One file of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedFile {
    /// The path of the file inside the folder of the model, written with `/`.
    pub path: String,
    /// The SHA-256 checksum of the file as 64 lower-case hex digits.
    pub sha256: String,
    /// The size of the file in bytes.
    pub bytes: u64,
}

/// One model and the files it consists of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedModel {
    /// The name the project uses for the model; an identifier that can be a folder name,
    /// unique within the file.
    pub name: String,
    /// Where the model came from: an address or a description of a local folder.
    pub source: String,
    /// The revision at the source that was recorded.
    pub revision: String,
    /// The files of the model.
    pub files: Vec<LockedFile>,
}

/// The content of `models.lock.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelsLock {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The models of the project.
    pub models: Vec<LockedModel>,
}

impl TomlFile for ModelsLock {
    const KIND: FileKind = FileKind::ModelsLock;
}

impl Default for ModelsLock {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelsLock {
    /// A lock file without models, in the current schema version.
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            models: Vec::new(),
        }
    }

    /// Checks the values of the file against `limits`: names, paths that stay inside the
    /// model folder as text, checksums, sizes up to `limits.files.max_streamed_bytes`, and
    /// that no model and no file is listed twice (paths that differ in case only count as
    /// one).
    pub fn check(&self, limits: &Limits) -> Result<(), FormatError> {
        let checker = Checker::new(Self::KIND);
        let (names, texts) = (
            limits.graph.max_identifier_bytes,
            limits.graph.max_text_bytes,
        );
        let entries = limits.files.max_entries;
        let check_file = |place: &str, file: &LockedFile| {
            checker.relative_path(&format!("{place}.path"), &file.path, texts)?;
            checker.sha256(&format!("{place}.sha256"), &file.sha256)?;
            checker.at_most(
                &format!("{place}.bytes"),
                file.bytes,
                limits.files.max_streamed_bytes,
            )
        };
        let check_model = |place: &str, model: &LockedModel| {
            checker.file_identifier(&format!("{place}.name"), &model.name, names)?;
            checker.text(&format!("{place}.source"), &model.source, texts)?;
            checker.text(&format!("{place}.revision"), &model.revision, texts)?;
            let files = format!("{place}.files");
            checker.not_empty(&files, &model.files)?;
            checker.list(
                &files,
                &model.files,
                entries,
                ("path", file_path),
                check_file,
            )
        };
        checker.list(
            "models",
            &self.models,
            entries,
            ("name", model_name),
            check_model,
        )
    }
}

fn file_path(file: &LockedFile) -> &str {
    &file.path
}

fn model_name(model: &LockedModel) -> &str {
    &model.name
}
