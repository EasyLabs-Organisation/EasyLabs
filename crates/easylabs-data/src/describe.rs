//! Describing a dataset ("data coverage"): what is in it and what looks odd, in one pass.

use crate::{
    CharacterClasses, CharacterCount, Content, DataError, DataLimits, DatasetRef, DescribeOptions,
    Description, Entry, EntryContent, FieldSummary, HintKey, LineEndings, NotableEntry,
    NotableReason, Script, ScriptCount,
    check::scan_split,
    dataset::find_split,
    keys::Key,
    lines::Line,
    progress::{ProgressFn, Stage},
    summary::{LengthCounter, ending_hints, hint_if},
};
use easylabs_ir::{DatasetFormat, PREVIEW_CHARACTERS, SCHEMA_VERSION};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashSet},
};

/// Describes the split `split` of `dataset` in one pass over its file, which is checked
/// against the manifest on the way.
///
/// Memory: a 16-byte key per entry the training reader hands out (for duplicates), within
/// [`DataLimits::SCAN_BYTES_PER_ENTRY`]; the counts of the characters, at most
/// [`DataLimits::CHARACTER_COUNT_BYTES`] whatever the file; and the listed items, at most
/// `limits.max_listed` of each kind.
pub fn describe(
    dataset: &DatasetRef<'_>,
    split: &str,
    content: &Content,
    options: &DescribeOptions,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<Description, DataError> {
    limits.check()?;
    let found = find_split(dataset, split, limits)?;
    let mut describer = Describer::new(*options, limits.max_listed);
    let scanned = scan_split(
        &found,
        content,
        limits,
        Stage::Describing,
        progress,
        &mut |line, entry| {
            describer.add(line, entry);
            Ok(())
        },
    )?;
    Ok(describer.finish(Finished {
        dataset: dataset.name,
        split,
        format: found.format,
        bytes: scanned.bytes,
        lines: scanned.lines,
        line_endings: scanned.endings,
    }))
}

/// What the pass over the file tells beyond the entries.
struct Finished<'a> {
    dataset: &'a str,
    split: &'a str,
    format: DatasetFormat,
    bytes: u64,
    lines: u64,
    line_endings: LineEndings,
}

/// Counts what a description says, entry by entry.
struct Describer {
    options: DescribeOptions,
    max_listed: usize,
    entries: u64,
    trainable: u64,
    characters: u64,
    empty: u64,
    duplicates: u64,
    seen: HashSet<Key>,
    lengths: LengthCounter,
    classes: CharacterClasses,
    counts: CharacterCounts,
    scripts: BTreeMap<Script, u64>,
    fields: BTreeMap<String, FieldSummary>,
    unlisted_field_values: u64,
    notable: Vec<NotableEntry>,
    notable_unlisted: u64,
    listed_bytes: usize,
    long: u64,
    with_control: u64,
    with_replacement: u64,
    with_carriage_return: u64,
}

impl Describer {
    fn new(options: DescribeOptions, max_listed: usize) -> Self {
        Self {
            options,
            max_listed,
            entries: 0,
            trainable: 0,
            characters: 0,
            empty: 0,
            duplicates: 0,
            seen: HashSet::new(),
            lengths: LengthCounter::new(),
            classes: CharacterClasses::default(),
            counts: CharacterCounts::new(),
            scripts: BTreeMap::new(),
            fields: BTreeMap::new(),
            unlisted_field_values: 0,
            notable: Vec::new(),
            notable_unlisted: 0,
            listed_bytes: 0,
            long: 0,
            with_control: 0,
            with_replacement: 0,
            with_carriage_return: 0,
        }
    }

    fn add(&mut self, line: &Line<'_>, entry: &Entry) {
        self.entries += 1;
        let mut length = 0_u64;
        let mut control = None;
        let mut replacement = false;
        entry.for_each_text(&mut |text| {
            for character in text.chars() {
                length += 1;
                self.counts.add(character);
                *self.scripts.entry(Script::of(character)).or_insert(0) += 1;
                if character.is_whitespace() {
                    self.classes.whitespace += 1;
                } else if character.is_control() {
                    self.classes.control += 1;
                    control = control.or(Some(u32::from(character)));
                } else if character.is_alphabetic() {
                    self.classes.letters += 1;
                } else if character.is_numeric() {
                    self.classes.digits += 1;
                } else {
                    self.classes.punctuation_and_symbols += 1;
                    replacement |= character == char::REPLACEMENT_CHARACTER;
                }
            }
        });
        self.characters = self.characters.saturating_add(length);
        self.lengths.add(length);
        if entry.is_blank() {
            self.empty += 1;
        }
        // Every entry the reader hands out counts for duplicates, also an object without
        // text: the reader hands both copies out.
        if !entry.is_blank_line() {
            self.trainable += 1;
            if !self.seen.insert(entry.key()) {
                self.duplicates += 1;
            }
        }
        if let EntryContent::Json(object) = &entry.content {
            self.add_fields(object);
        }
        if length > self.options.long_entry_characters {
            self.long += 1;
            self.note(line, NotableReason::Long { characters: length });
        }
        if let Some(code_point) = control {
            self.with_control += 1;
            self.note(line, NotableReason::ControlCharacter { code_point });
        }
        if replacement {
            self.with_replacement += 1;
        }
        // The one before a `\n` belongs to the line break and is not in the content.
        if matches!(entry.content, EntryContent::Text(_)) && line.content.contains(&b'\r') {
            self.with_carriage_return += 1;
        }
    }

    fn add_fields(&mut self, object: &serde_json::Map<String, Value>) {
        for (name, value) in object {
            let listed = self.fields.contains_key(name)
                || (self.fields.len() < self.max_listed && self.room_for(name.len()));
            if !listed {
                self.unlisted_field_values += 1;
                continue;
            }
            let field = self
                .fields
                .entry(name.clone())
                .or_insert_with(|| FieldSummary {
                    name: name.clone(),
                    present: 0,
                    text: 0,
                    empty_text: 0,
                    characters: 0,
                });
            field.present += 1;
            if let Value::String(text) = value {
                field.text += 1;
                if text.trim().is_empty() {
                    field.empty_text += 1;
                }
                field.characters = field.characters.saturating_add(text.chars().count() as u64);
            }
        }
    }

    /// Whether one more listed item with `text_bytes` bytes of text fits [`LISTED_BYTES`];
    /// if so, its room is taken.
    fn room_for(&mut self, text_bytes: usize) -> bool {
        let cost = listed_cost(text_bytes);
        let fits = self.listed_bytes.saturating_add(cost) <= LISTED_BYTES;
        if fits {
            self.listed_bytes += cost;
        }
        fits
    }

    /// The bytes the counts of the characters take.
    #[cfg(test)]
    fn character_table_bytes(&self) -> u64 {
        self.counts.bytes()
    }

    fn note(&mut self, line: &Line<'_>, reason: NotableReason) {
        if self.notable.len() >= self.max_listed {
            self.notable_unlisted += 1;
            return;
        }
        let text = std::str::from_utf8(line.content).unwrap_or_default();
        let mut preview = String::new();
        for character in text.chars().take(PREVIEW_CHARACTERS) {
            if character.is_control() {
                preview.extend(character.escape_default());
            } else {
                preview.push(character);
            }
        }
        if !self.room_for(preview.len()) {
            self.notable_unlisted += 1;
            return;
        }
        self.notable.push(NotableEntry {
            line: line.number,
            reason,
            preview,
        });
    }

    fn finish(self, finished: Finished<'_>) -> Description {
        // As many as are asked for and fit beside the other listed items.
        let room = LISTED_BYTES.saturating_sub(self.listed_bytes) / listed_cost(4);
        let frequent = self.counts.most_frequent(self.max_listed.min(room));
        let mut scripts: Vec<ScriptCount> = self
            .scripts
            .iter()
            .map(|(script, characters)| ScriptCount {
                script: *script,
                characters: *characters,
            })
            .collect();
        scripts.sort_by(|a, b| {
            b.characters
                .cmp(&a.characters)
                .then(a.script.cmp(&b.script))
        });
        let mut hints = Vec::new();
        hint_if(&mut hints, HintKey::DuplicateEntries, self.duplicates);
        hint_if(&mut hints, HintKey::EmptyEntries, self.empty);
        hint_if(&mut hints, HintKey::LongEntries, self.long);
        hint_if(&mut hints, HintKey::ControlCharacters, self.with_control);
        hint_if(
            &mut hints,
            HintKey::ReplacementCharacters,
            self.with_replacement,
        );
        hint_if(
            &mut hints,
            HintKey::LoneCarriageReturns,
            self.with_carriage_return,
        );
        ending_hints(&mut hints, &finished.line_endings);
        Description {
            schema_version: SCHEMA_VERSION,
            dataset: finished.dataset.to_owned(),
            split: finished.split.to_owned(),
            format: finished.format,
            bytes: finished.bytes,
            lines: finished.lines,
            entries: self.entries,
            trainable_entries: self.trainable,
            characters: self.characters,
            empty_entries: self.empty,
            duplicate_entries: self.duplicates,
            lengths: self.lengths.summary(),
            line_endings: finished.line_endings,
            classes: self.classes,
            distinct_characters: self.counts.distinct,
            frequent_characters: frequent,
            scripts,
            fields: self.fields.into_values().collect(),
            unlisted_field_values: self.unlisted_field_values,
            notable: self.notable,
            notable_unlisted: self.notable_unlisted,
            hints,
        }
    }
}

/// The code points of one page of [`CharacterCounts`].
pub(crate) const CHARACTER_PAGE: usize = 256;
/// The number of pages of [`CharacterCounts`]: all code points Unicode has.
pub(crate) const CHARACTER_PAGES: usize = (char::MAX as usize + 1) / CHARACTER_PAGE;

/// How often each character occurs, in memory that does not grow with the file beyond a
/// fixed bound.
///
/// The code points are cut into [`CHARACTER_PAGES`] pages of [`CHARACTER_PAGE`]; a page of
/// counters is made when a character of it first occurs. Text in a few scripts touches a
/// few pages; a file that holds every character Unicode has touches all of them and takes
/// [`DataLimits::CHARACTER_COUNT_BYTES`], no more.
struct CharacterCounts {
    pages: Vec<Option<Box<[u64; CHARACTER_PAGE]>>>,
    distinct: u64,
}

impl CharacterCounts {
    fn new() -> Self {
        Self {
            pages: Vec::new(),
            distinct: 0,
        }
    }

    fn add(&mut self, character: char) {
        if self.pages.is_empty() {
            self.pages.resize_with(CHARACTER_PAGES, || None);
        }
        let code = u32::from(character) as usize;
        let Some(slot) = self.pages.get_mut(code / CHARACTER_PAGE) else {
            return;
        };
        let page = slot.get_or_insert_with(|| Box::new([0; CHARACTER_PAGE]));
        if let Some(count) = page.get_mut(code % CHARACTER_PAGE) {
            if *count == 0 {
                self.distinct += 1;
            }
            *count = count.saturating_add(1);
        }
    }

    /// The bytes the counts take: the list of pages and every page made.
    #[cfg(test)]
    fn bytes(&self) -> u64 {
        let made = self.pages.iter().filter(|page| page.is_some()).count();
        (self.pages.capacity() * size_of::<Option<Box<[u64; CHARACTER_PAGE]>>>()
            + made * size_of::<[u64; CHARACTER_PAGE]>()) as u64
    }

    /// The `most` most frequent characters, most frequent first, equal counts by character.
    /// Holds no more than `most` of them at a time.
    fn most_frequent(&self, most: usize) -> Vec<CharacterCount> {
        // The best are kept; the root of the heap is the worst of them.
        let mut best: BinaryHeap<Reverse<(u64, Reverse<char>)>> = BinaryHeap::new();
        if most == 0 {
            return Vec::new();
        }
        for (number, page) in self.pages.iter().enumerate() {
            let Some(page) = page else {
                continue;
            };
            for (offset, count) in page.iter().enumerate() {
                let code = u32::try_from(number * CHARACTER_PAGE + offset).unwrap_or(u32::MAX);
                let Some(character) = char::from_u32(code).filter(|_| *count > 0) else {
                    continue;
                };
                best.push(Reverse((*count, Reverse(character))));
                if best.len() > most {
                    best.pop();
                }
            }
        }
        // Ascending by `Reverse` is best first.
        best.into_sorted_vec()
            .into_iter()
            .map(|Reverse((count, Reverse(character)))| CharacterCount { character, count })
            .collect()
    }
}

/// How many bytes the listed items of a description may take in its file at most: half of
/// what [`Description::from_json`] reads, so that the counts, ranges and hints always fit
/// beside them. An item beyond it is counted as unlisted, like one beyond `max_listed`.
const LISTED_BYTES: usize = easylabs_ir::MAX_JSON_BYTES / 2;

/// The most bytes one listed item with `text_bytes` bytes of text (a field name, a preview,
/// a character) takes in an indented description file: every byte written as an escape of
/// at most six bytes, and room for its numbers, names and indentation.
fn listed_cost(text_bytes: usize) -> usize {
    text_bytes.saturating_mul(6).saturating_add(256)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::LineEnding;

    fn feed(describer: &mut Describer, number: u64, text: &str) {
        let line = Line {
            number,
            start: 0,
            content: text.as_bytes(),
            ending: LineEnding::Lf,
        };
        let entry = Entry {
            line: number,
            content: EntryContent::Text(text.to_owned()),
            exact: None,
        };
        describer.add(&line, &entry);
    }

    #[test]
    fn the_character_counts_stay_within_their_documented_bound() {
        let mut describer = Describer::new(
            DescribeOptions {
                long_entry_characters: u64::MAX,
            },
            4,
        );
        // Every character Unicode has, in a few entries, and one of them more often.
        let all: Vec<char> = (0..=u32::from(char::MAX))
            .filter_map(char::from_u32)
            .collect();
        for (number, chunk) in (1..).zip(all.chunks(50_000)) {
            feed(&mut describer, number, &chunk.iter().collect::<String>());
        }
        feed(&mut describer, 99, "zzz");
        let held = describer.character_table_bytes();
        assert!(
            held <= DataLimits::CHARACTER_COUNT_BYTES,
            "{held} > {}",
            DataLimits::CHARACTER_COUNT_BYTES
        );
        let description = describer.finish(Finished {
            dataset: "d",
            split: "s",
            format: DatasetFormat::Text,
            bytes: 0,
            lines: 0,
            line_endings: LineEndings::default(),
        });
        assert_eq!(description.distinct_characters, all.len() as u64);
        let first = description.frequent_characters.first().copied().unwrap();
        assert_eq!((first.character, first.count), ('z', 4));
        // Equal counts are listed by character.
        let rest: Vec<char> = description.frequent_characters[1..]
            .iter()
            .map(|count| count.character)
            .collect();
        assert_eq!(rest, ['\0', '\u{1}', '\u{2}']);
    }
}
