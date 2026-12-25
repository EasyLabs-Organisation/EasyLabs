//! Datasets of text that are there and cannot be used: they hold their names, so the window
//! tells them beside those a recipe can use ([`Core::datasets`](crate::Core::datasets)).

use crate::CoreFailure;
use std::path::Path;

/// The most characters of the name of a file that the name of its dataset is made from.
const NAME_CHARS: usize = 48;

/// The datasets of a project that are there and cannot be used, without those of media
/// ([`MediaDatasets`](crate::MediaDatasets)).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnusableDatasets {
    /// Those whose description cannot be used, sorted by name.
    pub damaged: Vec<DamagedDataset>,
    /// The names of imports and divisions of text that were stopped before they were done;
    /// none that still runs. They are never usable;
    /// [`Core::remove_media_leftovers`](crate::Core::remove_media_leftovers) removes what is
    /// left of one.
    pub unfinished: Vec<String>,
}

impl UnusableDatasets {
    /// Whether every dataset of text can be used.
    pub fn is_empty(&self) -> bool {
        self.damaged.is_empty() && self.unfinished.is_empty()
    }

    /// Whether one of them has `name`. Names that differ only in upper and lower case are the
    /// same file on Windows.
    pub fn has(&self, name: &str) -> bool {
        self.damaged
            .iter()
            .map(|dataset| &dataset.name)
            .chain(&self.unfinished)
            .any(|other| other.eq_ignore_ascii_case(name))
    }
}

/// A dataset whose description cannot be used.
#[derive(Debug, Clone, PartialEq)]
pub struct DamagedDataset {
    /// Its name.
    pub name: String,
    /// Why its description cannot be used.
    pub problem: CoreFailure,
    /// Whether [`Core::remove_dataset`](crate::Core::remove_dataset) can remove it. Not if its
    /// description only cannot be opened right now or is from a newer EasyLabs.
    pub removable: bool,
}

/// The name [`Core::import_dataset`](crate::Core::import_dataset) gives the dataset of `file`:
/// the name of the file without the ending, in small letters, digits and `_`, starting with a
/// letter.
pub fn dataset_name(file: &Path) -> String {
    let stem = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut name: String = stem
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                '_'
            }
        })
        .take(NAME_CHARS)
        .collect();
    if !name.starts_with(|letter: char| letter.is_ascii_lowercase()) {
        name.insert_str(0, "data_");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dataset_is_named_after_its_file() {
        assert_eq!(dataset_name(Path::new("My Notes.txt")), "my_notes");
        assert_eq!(dataset_name(Path::new("2026 log.jsonl")), "data_2026_log");
        assert_eq!(dataset_name(Path::new(".jsonl")), "data__jsonl");
    }

    #[test]
    fn a_name_is_held_in_any_case() {
        let found = UnusableDatasets {
            damaged: vec![DamagedDataset {
                name: "words".to_owned(),
                problem: CoreFailure::other("EL-DATA-021", "another name"),
                removable: true,
            }],
            unfinished: vec!["story".to_owned()],
        };
        assert!(!found.is_empty());
        assert!(found.has("Words") && found.has("STORY") && !found.has("poems"));
        assert!(UnusableDatasets::default().is_empty());
    }
}
