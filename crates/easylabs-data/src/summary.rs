//! Numbers the descriptions share: line endings, length distributions and hints.

use crate::DataError;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// How the lines of a file ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineEndings {
    /// Lines that end in `\n`.
    pub lf: u64,
    /// Lines that end in `\r\n`.
    pub crlf: u64,
    /// The last line, if the file does not end with a line break.
    pub none: u64,
}

/// How long the entries are, in characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LengthSummary {
    /// The shortest length; 0 without entries.
    pub min: u64,
    /// The longest length.
    pub max: u64,
    /// The sum of all lengths.
    pub total: u64,
    /// How many entries fall into each range, from length 0 up to the range of the longest
    /// entry, without gaps. The ranges double: 0, 1, 2–3, 4–7, 8–15, …
    pub buckets: Vec<LengthBucket>,
}

/// The number of entries whose length lies in one range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LengthBucket {
    /// The smallest length of the range.
    pub from: u64,
    /// The largest length of the range.
    pub to: u64,
    /// The number of entries in the range.
    pub entries: u64,
}

/// Counts lengths into a [`LengthSummary`] with constant memory.
#[derive(Debug, Clone)]
pub(crate) struct LengthCounter {
    min: Option<u64>,
    max: u64,
    total: u64,
    buckets: [u64; 65],
}

impl LengthCounter {
    /// A counter that has seen nothing.
    pub(crate) fn new() -> Self {
        Self {
            min: None,
            max: 0,
            total: 0,
            buckets: [0; 65],
        }
    }

    /// Counts one entry of `length` characters.
    pub(crate) fn add(&mut self, length: u64) {
        self.min = Some(self.min.map_or(length, |min| min.min(length)));
        self.max = self.max.max(length);
        self.total = self.total.saturating_add(length);
        let bucket = (u64::BITS - length.leading_zeros()) as usize;
        if let Some(count) = self.buckets.get_mut(bucket) {
            *count += 1;
        }
    }

    /// The summary of what was counted.
    pub(crate) fn summary(&self) -> LengthSummary {
        let used = self
            .buckets
            .iter()
            .rposition(|count| *count > 0)
            .map_or(0, |last| last + 1);
        let buckets = self
            .buckets
            .iter()
            .take(used)
            .enumerate()
            .map(|(index, entries)| {
                let (from, to) = match index {
                    0 => (0, 0),
                    _ => {
                        let from = 1_u64 << (index - 1);
                        (from, from.saturating_sub(1).saturating_add(from))
                    }
                };
                LengthBucket {
                    from,
                    to,
                    entries: *entries,
                }
            })
            .collect();
        LengthSummary {
            min: self.min.unwrap_or(0),
            max: self.max,
            total: self.total,
            buckets,
        }
    }
}

/// Something about a dataset worth a look, as a key the user interface translates and a
/// number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hint {
    /// What the hint is about.
    pub key: HintKey,
    /// How many entries, lines or pairs it concerns.
    pub count: u64,
}

/// What a [`Hint`] is about. In files and for translation it is written as
/// [`HintKey::as_str`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HintKey {
    /// Entries that repeat an earlier entry, white space aside.
    DuplicateEntries,
    /// Entries that hold nothing but white space.
    EmptyEntries,
    /// Entries longer than the length the caller set.
    LongEntries,
    /// Entries that hold a control character other than white space.
    ControlCharacters,
    /// Entries that hold U+FFFD, the mark of text that was once read with the wrong
    /// encoding.
    ReplacementCharacters,
    /// Lines end in both `\n` and `\r\n`; the count is the number of lines with the rarer
    /// ending.
    MixedLineEndings,
    /// Entries with a carriage return inside: a line ends at `\n` only, so a file with the
    /// line endings of old Macs, a carriage return alone, is one entry.
    LoneCarriageReturns,
    /// The file does not end with a line break.
    NoFinalLineBreak,
    /// Preference pairs that repeat an earlier pair, white space aside.
    DuplicatePairs,
}

impl HintKey {
    /// The key as text, for example `duplicate_entries`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DuplicateEntries => "duplicate_entries",
            Self::EmptyEntries => "empty_entries",
            Self::LongEntries => "long_entries",
            Self::ControlCharacters => "control_characters",
            Self::ReplacementCharacters => "replacement_characters",
            Self::MixedLineEndings => "mixed_line_endings",
            Self::LoneCarriageReturns => "lone_carriage_returns",
            Self::NoFinalLineBreak => "no_final_line_break",
            Self::DuplicatePairs => "duplicate_pairs",
        }
    }
}

/// Adds the hint `key` if `count` is not 0.
pub(crate) fn hint_if(hints: &mut Vec<Hint>, key: HintKey, count: u64) {
    if count > 0 {
        hints.push(Hint { key, count });
    }
}

/// The hints about line endings.
pub(crate) fn ending_hints(hints: &mut Vec<Hint>, endings: &LineEndings) {
    hint_if(
        hints,
        HintKey::MixedLineEndings,
        endings.lf.min(endings.crlf),
    );
    hint_if(hints, HintKey::NoFinalLineBreak, endings.none);
}

/// `value`, a `what`, as the bytes of a JSON file: indented, with a final line break.
///
/// Refused when the bytes are more than [`from_json`] reads, [`easylabs_ir::MAX_JSON_BYTES`]:
/// nothing is written that cannot be read back.
pub(crate) fn to_json<T: Serialize>(value: &T, what: &'static str) -> Result<Vec<u8>, DataError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| DataError::Unwritable {
        what,
        detail: error.to_string(),
    })?;
    bytes.push(b'\n');
    if bytes.len() > easylabs_ir::MAX_JSON_BYTES {
        return Err(DataError::Unwritable {
            what,
            detail: format!(
                "it takes {} bytes, more than the {} bytes it can be read back from",
                bytes.len(),
                easylabs_ir::MAX_JSON_BYTES
            ),
        });
    }
    Ok(bytes)
}

/// Reads a `what` from the bytes of a JSON file with the strict reader of `easylabs-ir`.
///
/// Refused are unknown fields, a repeated key, structures written as lists (the value is
/// written back and has to be the same) and another schema version than this build's.
pub(crate) fn from_json<T: Serialize + DeserializeOwned>(
    bytes: &[u8],
    what: &'static str,
    schema_version: fn(&T) -> u32,
) -> Result<T, DataError> {
    let unreadable = |detail: String| DataError::Unreadable { what, detail };
    let value = easylabs_ir::parse(bytes).map_err(|error| unreadable(error.to_string()))?;
    let decoded: T =
        serde_json::from_value(value.clone()).map_err(|error| unreadable(error.to_string()))?;
    let written = serde_json::to_value(&decoded).map_err(|error| unreadable(error.to_string()))?;
    if written != value {
        return Err(unreadable(
            "a structure is written as a list instead of with field names".to_owned(),
        ));
    }
    let version = schema_version(&decoded);
    if version != easylabs_ir::SCHEMA_VERSION {
        return Err(unreadable(format!(
            "it has the schema version {version}, this program reads {}",
            easylabs_ir::SCHEMA_VERSION
        )));
    }
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_fall_into_doubling_ranges() {
        let mut counter = LengthCounter::new();
        for length in [0, 1, 2, 3, 4, 9] {
            counter.add(length);
        }
        let summary = counter.summary();
        assert_eq!((summary.min, summary.max, summary.total), (0, 9, 19));
        let ranges: Vec<(u64, u64, u64)> = summary
            .buckets
            .iter()
            .map(|bucket| (bucket.from, bucket.to, bucket.entries))
            .collect();
        assert_eq!(
            ranges,
            [(0, 0, 1), (1, 1, 1), (2, 3, 2), (4, 7, 1), (8, 15, 1)]
        );
    }

    #[test]
    fn the_largest_lengths_have_a_range_too() {
        let mut counter = LengthCounter::new();
        counter.add(u64::MAX);
        let summary = counter.summary();
        let last = summary.buckets.last().copied().unwrap();
        assert_eq!((last.from, last.to), (1 << 63, u64::MAX));
        assert_eq!(summary.buckets.len(), 65);
    }

    #[test]
    fn nothing_counted_has_no_ranges() {
        let summary = LengthCounter::new().summary();
        assert_eq!((summary.min, summary.max, summary.total), (0, 0, 0));
        assert!(summary.buckets.is_empty());
    }
}
