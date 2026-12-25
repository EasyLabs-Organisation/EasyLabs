//! A readable summary of any old JSON file: every value with the place of its field.

use crate::{
    path,
    report::{preview, shorten},
};
use easylabs_ir::PREVIEW_CHARACTERS;
use serde::Serialize;
use serde_json::Value;

/// One value of a [`Summary`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SummaryEntry {
    /// The place of the field, for example `evaluation.after.exact_answers`,
    /// `plan.steps[3].method` or `files["train.txt"]`, written as the module `path` of
    /// this crate describes: unique within the file. A place longer than four times
    /// [`PREVIEW_CHARACTERS`](easylabs_ir::PREVIEW_CHARACTERS) bytes is cut and ends in
    /// `…#<n>`, where `n` counts the places cut so far.
    pub field: String,
    /// The value: a text as it is, anything else as compact JSON; shortened to
    /// [`PREVIEW_CHARACTERS`](easylabs_ir::PREVIEW_CHARACTERS) characters, with control
    /// characters escaped.
    pub value: String,
}

/// Every value of an old file, for a reader, within a budget of bytes.
///
/// This is what EasyLabs offers for a format it can only show. Long values are
/// shortened; the unchanged copy of the file keeps them whole. Once the entries reach the
/// budget, the rest is left out and counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// The format of the file.
    pub format: String,
    /// The values in the order of the file; a list of plain values is one entry.
    pub entries: Vec<SummaryEntry>,
    /// Whether values were left out because the budget was reached.
    pub cut: bool,
    /// How many values were left out.
    pub omitted: u64,
}

impl Summary {
    /// The value of `field`, if the summary has it.
    pub fn get(&self, field: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.field == field)
            .map(|entry| entry.value.as_str())
    }
}

/// The summary of `value`, a file of `format`, whose entries take at most `max_bytes`
/// bytes as compact JSON.
///
/// Objects are walked field by field and lists of objects or lists item by item; a list
/// of plain values is shown whole, with its length. An empty object or list is an entry
/// of its own, so that it is not lost from view. Each entry is counted before it is kept,
/// and no entry is longer than its cut place and value, so time and memory grow linearly
/// with the file, and memory stays within `max_bytes` and one entry.
pub fn summarize(format: &str, value: &Value, max_bytes: u64) -> Summary {
    let mut walk = Walk {
        kept: Collector::new(format, max_bytes),
        cut_places: 0,
    };
    walk.value(value, String::new());
    walk.kept.finish()
}

/// Entries of a summary, kept while they fit into a budget of bytes and counted after.
pub(crate) struct Collector {
    format: String,
    entries: Vec<SummaryEntry>,
    used: u64,
    max_bytes: u64,
    omitted: u64,
}

impl Collector {
    /// An empty summary of a `format` file whose entries take at most `max_bytes` bytes as
    /// compact JSON.
    pub(crate) fn new(format: &str, max_bytes: u64) -> Self {
        Self {
            format: format.into(),
            entries: Vec::new(),
            used: 0,
            max_bytes,
            omitted: 0,
        }
    }

    /// Whether an entry did not fit: from then on every entry is counted, not kept.
    fn is_full(&self) -> bool {
        self.omitted > 0
    }

    /// Counts `count` entries as left out.
    fn omit(&mut self, count: u64) {
        self.omitted = self.omitted.saturating_add(count);
    }

    /// Keeps `entry` if it fits into what is left of the budget and no entry was left out
    /// before, and counts it as left out otherwise: the entries kept are the first ones.
    pub(crate) fn push(&mut self, entry: SummaryEntry) {
        if self.is_full() {
            self.omit(1);
            return;
        }
        let cost = serde_json::to_vec(&entry)
            .map_or(u64::MAX, |bytes| {
                u64::try_from(bytes.len()).unwrap_or(u64::MAX)
            })
            .saturating_add(1);
        match self
            .used
            .checked_add(cost)
            .filter(|total| *total <= self.max_bytes)
        {
            Some(total) => {
                self.used = total;
                self.entries.push(entry);
            }
            None => self.omitted += 1,
        }
    }

    /// The summary of the entries kept.
    pub(crate) fn finish(self) -> Summary {
        Summary {
            format: self.format,
            entries: self.entries,
            cut: self.omitted > 0,
            omitted: self.omitted,
        }
    }
}

struct Walk {
    kept: Collector,
    cut_places: u64,
}

impl Walk {
    fn value(&mut self, value: &Value, field: String) {
        // Once the budget is reached, the rest is only counted: no place or value is made
        // of it, so a large file past the budget costs little more than reading it.
        if self.kept.is_full() {
            self.kept.omit(entries_of(value));
            return;
        }
        match value {
            Value::Object(map) if !map.is_empty() => {
                for (position, (key, inner)) in map.iter().enumerate() {
                    let place = self.bounded(path::key(&field, key, position));
                    self.value(inner, place);
                }
            }
            Value::Array(items) if items.iter().any(|item| item.is_object() || item.is_array()) => {
                for (index, item) in items.iter().enumerate() {
                    let place = self.bounded(path::index(&field, index));
                    self.value(item, place);
                }
            }
            Value::Array(items) if !items.is_empty() => {
                let shown = format!("{} ({} items)", preview(value), items.len());
                self.push(field, shown);
            }
            Value::String(text) => self.push(field, shorten(text)),
            other => self.push(field, preview(other)),
        }
    }

    /// `place`, cut to four times [`PREVIEW_CHARACTERS`] bytes if it is longer, with a
    /// number that keeps it unique.
    fn bounded(&mut self, place: String) -> String {
        let max = 4 * PREVIEW_CHARACTERS;
        if place.len() <= max {
            return place;
        }
        self.cut_places += 1;
        let mut end = max;
        while !place.is_char_boundary(end) {
            end -= 1;
        }
        format!(
            "{}…#{}",
            place.get(..end).unwrap_or_default(),
            self.cut_places
        )
    }

    fn push(&mut self, field: String, value: String) {
        self.kept.push(SummaryEntry {
            field: if field.is_empty() {
                "(file)".to_owned()
            } else {
                field
            },
            value,
        });
    }
}

/// How many entries [`Walk::value`] makes of `value`.
fn entries_of(value: &Value) -> u64 {
    match value {
        Value::Object(map) if !map.is_empty() => map.values().map(entries_of).sum(),
        Value::Array(items) if items.iter().any(|item| item.is_object() || item.is_array()) => {
            items.iter().map(entries_of).sum()
        }
        _ => 1,
    }
}
