//! The description of a dataset: its splits and their checksums.

use crate::{FileKind, FormatError, JsonFile, Limits, checks::Checker};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How the files of a dataset are to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatasetFormat {
    /// One UTF-8 text per file.
    Text,
    /// One JSON document per line.
    JsonLines,
}

/// One part of a dataset, for example the part to train on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetSplit {
    /// The name of the split, for example `train`; an identifier, unique within the dataset.
    pub name: String,
    /// The path of the file inside the project folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum of the file as 64 lower-case hex digits.
    pub sha256: String,
    /// The size of the file in bytes.
    pub bytes: u64,
}

/// The name of one answer a model can give, in both languages of the program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassName {
    /// The English name.
    pub en: String,
    /// The German name.
    pub de: String,
}

/// The description of a dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetManifest {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The name of the dataset; an identifier that can be a file name.
    pub name: String,
    /// What people call the dataset, in the language of its project, for example "Example
    /// sentences". A window may show it instead of the name; files and commands use the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How the files are to be read.
    pub format: DatasetFormat,
    /// What each token id of the examples stands for: the entry at place `i` belongs to the
    /// id `i`. Either every entry is one character, or the entries are short names that are
    /// written with a space between them. Empty when the file does not say it; then the ids
    /// are known as numbers only. Plain text needs none: its ids are its bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vocabulary: Vec<String>,
    /// The name of each answer, if the targets of the examples are classes and not tokens:
    /// the entry at place `i` belongs to the target `i`. Empty when the targets are tokens or
    /// the file does not name them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassName>,
    /// The splits, at least one.
    pub splits: Vec<DatasetSplit>,
}

impl JsonFile for DatasetManifest {
    const KIND: FileKind = FileKind::Dataset;
}

impl DatasetManifest {
    /// Checks the values of the manifest against `limits`: names, a title that is no longer
    /// than a name may be, paths that stay inside the project folder as text, checksums, sizes
    /// up to `limits.files.max_streamed_bytes`, the vocabulary and the classes, and that no
    /// split is named twice and no two splits name one file (names and paths that differ in
    /// case only count as one).
    ///
    /// Whether the files exist and match their size and checksum is checked where they are
    /// read: [`DatasetSplit::open_verified`] does both and resolves the path on disk.
    pub fn check(&self, limits: &Limits) -> Result<(), FormatError> {
        let checker = Checker::new(Self::KIND);
        let (names, texts) = (
            limits.graph.max_identifier_bytes,
            limits.graph.max_text_bytes,
        );
        checker.file_identifier("name", &self.name, names)?;
        if let Some(title) = &self.title {
            checker.text("title", title, names)?;
        }
        self.check_vocabulary(&checker, texts)?;
        self.check_classes(&checker, texts)?;
        checker.not_empty("splits", &self.splits)?;
        let check_split = |place: &str, split: &DatasetSplit| {
            checker.identifier(&format!("{place}.name"), &split.name, names)?;
            checker.relative_path(&format!("{place}.file"), &split.file, texts)?;
            checker.sha256(&format!("{place}.sha256"), &split.sha256)?;
            checker.at_most(
                &format!("{place}.bytes"),
                split.bytes,
                limits.files.max_streamed_bytes,
            )
        };
        let entries = limits.files.max_entries;
        checker.list(
            "splits",
            &self.splits,
            entries,
            ("name", split_name),
            check_split,
        )?;
        // Two splits of one file would train and test on the same data; paths that differ
        // in case only name one file on Windows.
        checker.list(
            "splits",
            &self.splits,
            entries,
            ("file", split_file),
            |_, _| Ok(()),
        )
    }

    /// Whether every entry of the vocabulary is a single character, so that a text is written
    /// without anything between its tokens. An empty vocabulary has none.
    pub fn has_character_vocabulary(&self) -> bool {
        !self.vocabulary.is_empty() && self.vocabulary.iter().all(|entry| is_character(entry))
    }

    /// Checks that every entry of the vocabulary can be told from the others in a text that
    /// a person types: none is empty, twice there or holds a control character, apart from a
    /// line break and a tab as entries of their own. Names of several characters are
    /// separated by white space, so no entry next to them holds any.
    fn check_vocabulary(&self, checker: &Checker, max_bytes: usize) -> Result<(), FormatError> {
        if self.vocabulary.is_empty() {
            return Ok(());
        }
        self.only_for_examples(checker, "vocabulary")?;
        let bytes = self.vocabulary.iter().map(String::len).sum::<usize>();
        checker.at_most("vocabulary", bytes, max_bytes)?;
        let characters = self.has_character_vocabulary();
        let mut seen = BTreeSet::new();
        for (index, entry) in self.vocabulary.iter().enumerate() {
            let field = format!("vocabulary[{index}]");
            if !(characters && matches!(entry.as_str(), "\n" | "\t")) {
                checker.text(&field, entry, max_bytes)?;
            }
            if !characters && entry.contains(char::is_whitespace) {
                return Err(checker.invalid(
                    &field,
                    "it holds white space, which separates the names of a vocabulary with \
                     entries of more than one character",
                ));
            }
            if !seen.insert(entry.as_str()) {
                return Err(checker.invalid(&field, "the same entry is there twice"));
            }
        }
        Ok(())
    }

    /// Checks that every class has a name in both languages.
    fn check_classes(&self, checker: &Checker, max_bytes: usize) -> Result<(), FormatError> {
        if self.classes.is_empty() {
            return Ok(());
        }
        self.only_for_examples(checker, "classes")?;
        let bytes = self
            .classes
            .iter()
            .map(|class| class.en.len().saturating_add(class.de.len()))
            .sum::<usize>();
        checker.at_most("classes", bytes, max_bytes)?;
        for (index, class) in self.classes.iter().enumerate() {
            checker.text(&format!("classes[{index}].en"), &class.en, max_bytes)?;
            checker.text(&format!("classes[{index}].de"), &class.de, max_bytes)?;
        }
        Ok(())
    }

    /// Refuses the filled `field` for plain text, whose tokens and answers are its bytes.
    fn only_for_examples(&self, checker: &Checker, field: &str) -> Result<(), FormatError> {
        match self.format {
            DatasetFormat::JsonLines => Ok(()),
            DatasetFormat::Text => Err(checker.invalid(
                field,
                "it is only for examples (json_lines); the tokens of plain text are its bytes",
            )),
        }
    }
}

/// Whether `entry` is exactly one character.
fn is_character(entry: &str) -> bool {
    let mut characters = entry.chars();
    characters.next().is_some() && characters.next().is_none()
}

fn split_name(split: &DatasetSplit) -> &str {
    &split.name
}

fn split_file(split: &DatasetSplit) -> &str {
    &split.file
}
