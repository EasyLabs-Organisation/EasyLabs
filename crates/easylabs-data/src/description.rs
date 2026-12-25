//! What a description of a dataset says, as data for a display.

use crate::{DataError, Hint, LengthSummary, LineEndings, Script, summary};
use easylabs_ir::DatasetFormat;
use serde::{Deserialize, Serialize};

/// What the caller decides about a description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DescribeOptions {
    /// Entries with more characters than this are notable and counted as long.
    pub long_entry_characters: u64,
}

/// What is in one split of a dataset, as data for a display.
///
/// For a text file every line is an entry, blank ones included (they are also counted in
/// `empty_entries`); for JSON Lines every line holds one entry. The text of a JSON entry is
/// every text value in it; characters are counted in it, and two entries are duplicates
/// when they are the same after white space is made single spaces (JSON entries: also in
/// any key order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    /// The version of the format the description was written in.
    pub schema_version: u32,
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// How the file is read.
    pub format: DatasetFormat,
    /// The size of the file in bytes.
    pub bytes: u64,
    /// The number of lines.
    pub lines: u64,
    /// The number of entries: every line, blank lines of text included.
    pub entries: u64,
    /// The number of entries the training reader hands out: every line of JSON Lines, every
    /// line of text that is not blank.
    pub trainable_entries: u64,
    /// The number of characters in the text of all entries.
    pub characters: u64,
    /// Entries without text other than white space: blank lines of text, which the training
    /// reader leaves out, and JSON objects without such text, which it hands out.
    pub empty_entries: u64,
    /// Entries the training reader hands out that repeat an earlier one, white space aside;
    /// JSON objects also when they hold no text.
    pub duplicate_entries: u64,
    /// How long the entries are, in characters.
    pub lengths: LengthSummary,
    /// How the lines end.
    pub line_endings: LineEndings,
    /// The characters by kind.
    pub classes: CharacterClasses,
    /// The number of different characters.
    pub distinct_characters: u64,
    /// The most frequent characters, most frequent first, at most `max_listed` and only as
    /// many as the file of a description can hold.
    pub frequent_characters: Vec<CharacterCount>,
    /// The characters by writing system, largest first.
    pub scripts: Vec<ScriptCount>,
    /// The top-level fields of JSON entries, by name, at most `max_listed`; empty for text.
    /// A field is listed only while the listed names fit the file of a description; the
    /// values of the others are counted in `unlisted_field_values`.
    pub fields: Vec<FieldSummary>,
    /// How many field values belong to fields beyond the listed ones.
    pub unlisted_field_values: u64,
    /// Notable entries in file order, at most `max_listed` and only as many as the file of a
    /// description can hold.
    pub notable: Vec<NotableEntry>,
    /// How many notable entries are not listed.
    pub notable_unlisted: u64,
    /// What is worth a look, as keys to translate.
    pub hints: Vec<Hint>,
}

/// The characters of a dataset by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterClasses {
    /// Letters of any script.
    pub letters: u64,
    /// Digits and other numerals.
    pub digits: u64,
    /// Spaces, tabs and other white space.
    pub whitespace: u64,
    /// Control characters other than white space.
    pub control: u64,
    /// Everything else: punctuation, symbols, marks, emoji.
    pub punctuation_and_symbols: u64,
}

/// How often one character occurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCount {
    /// The character.
    pub character: char,
    /// How often it occurs.
    pub count: u64,
}

/// How many characters belong to one writing system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptCount {
    /// The writing system.
    pub script: Script,
    /// The number of its characters.
    pub characters: u64,
}

/// One top-level field of the JSON entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSummary {
    /// The name of the field.
    pub name: String,
    /// In how many entries it occurs.
    pub present: u64,
    /// In how many of them it holds text.
    pub text: u64,
    /// In how many of them it holds text that is nothing but white space.
    pub empty_text: u64,
    /// The characters of its texts.
    pub characters: u64,
}

/// An entry worth a look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotableEntry {
    /// The line of the entry.
    pub line: u64,
    /// Why it is notable.
    pub reason: NotableReason,
    /// The start of the line, with control characters written as escapes.
    pub preview: String,
}

/// Why an entry is notable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NotableReason {
    /// It is longer than the caller's bound.
    Long {
        /// Its length in characters.
        characters: u64,
    },
    /// It holds a control character other than white space.
    ControlCharacter {
        /// The first such character.
        code_point: u32,
    },
}

impl Description {
    /// The description as the bytes of a JSON file.
    pub fn to_json(&self) -> Result<Vec<u8>, DataError> {
        summary::to_json(self, "description")
    }

    /// Reads a description written by [`Description::to_json`].
    pub fn from_json(bytes: &[u8]) -> Result<Self, DataError> {
        summary::from_json(bytes, "description", |description: &Self| {
            description.schema_version
        })
    }
}
