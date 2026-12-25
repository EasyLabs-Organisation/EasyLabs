//! `easylabs.toml`: the file that makes a folder a project.

use crate::{
    FileKind, FormatError, Limits, RequestedProfile, SCHEMA_VERSION, TomlFile, checks::Checker,
};
use serde::{Deserialize, Serialize};

/// The language a project's interface texts are shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// English.
    #[default]
    En,
    /// German.
    De,
}

/// The content of `easylabs.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// A name for people.
    pub name: String,
    /// The profile the project asks for. It is a wish of whoever wrote the file and is not
    /// in effect by itself: [`EffectiveProfile::decide`](crate::EffectiveProfile::decide)
    /// weighs it against what the user on this machine allows.
    pub safety_profile: RequestedProfile,
    /// The language of the project.
    pub language: Language,
}

impl TomlFile for ProjectFile {
    const KIND: FileKind = FileKind::Project;
}

impl ProjectFile {
    /// A new project called `name`: current schema version, learning profile, English.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            safety_profile: RequestedProfile::default(),
            language: Language::default(),
        }
    }

    /// Checks the values of the file against `limits`.
    pub fn check(&self, limits: &Limits) -> Result<(), FormatError> {
        Checker::new(Self::KIND).text("name", &self.name, limits.graph.max_text_bytes)
    }
}
