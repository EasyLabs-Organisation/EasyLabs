//! What the tokens of a model stand for: an input as token ids, and the ids a model answers
//! with as text.
//!
//! Plain text is its bytes. For examples the description of the dataset names the tokens,
//! as characters or as short names with a space between them; without that the ids are
//! known as numbers only, and the input is numbers.

use crate::{
    TryOutError, TryOutInput,
    text::{MAX_SHOWN_BYTES, clean_text},
};
use easylabs_decode::Utf8Stream;
use easylabs_ir::{DatasetFormat, DatasetManifest, printable};
use std::collections::BTreeMap;

/// What stands in an answer for a token or byte that is no character.
const NO_CHARACTER: &str = "\u{fffd}";
/// The most bytes of the entry of an input an error names.
const MAX_ENTRY_BYTES: usize = 64;

/// The tokens a model reads and what they stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tokens {
    /// How an input is written.
    pub(crate) input: TryOutInput,
    /// The number of ids the model knows: 0 up to this number.
    pub(crate) count: u32,
}

impl Tokens {
    /// The tokens of a model that knows `count` ids and was trained on `dataset`.
    pub(crate) fn of(dataset: &DatasetManifest, count: u32) -> Self {
        // An entry for an id the model does not know is no entry of its vocabulary.
        let known = || {
            let length = usize::try_from(count).unwrap_or(usize::MAX);
            dataset.vocabulary.iter().take(length).cloned().collect()
        };
        let input = match dataset.format {
            DatasetFormat::Text => TryOutInput::Text,
            DatasetFormat::JsonLines if dataset.vocabulary.is_empty() => {
                TryOutInput::Numbers { count }
            }
            DatasetFormat::JsonLines if dataset.has_character_vocabulary() => {
                TryOutInput::Characters { known: known() }
            }
            DatasetFormat::JsonLines => TryOutInput::Names { known: known() },
        };
        Self { input, count }
    }

    /// The ids of `input`, for a model that reads at most `context` of them. An input that
    /// is empty, holds something the model does not know, or is too long is refused.
    pub(crate) fn read(&self, input: &str, context: usize) -> Result<Vec<u32>, TryOutError> {
        let unknown = |found: &str, index: usize| TryOutError::Unknown {
            found: clean_text(&printable(found), false, MAX_ENTRY_BYTES),
            place: index.saturating_add(1),
            known: self.known(),
        };
        let ids: Vec<u32> = match &self.input {
            TryOutInput::Text => input.bytes().map(u32::from).collect(),
            TryOutInput::Characters { known } => {
                let ids: BTreeMap<char, u32> = (0_u32..)
                    .zip(known)
                    .filter_map(|(id, entry)| Some((entry.chars().next()?, id)))
                    .collect();
                input
                    .chars()
                    .enumerate()
                    .map(|(index, character)| {
                        ids.get(&character)
                            .copied()
                            .ok_or_else(|| unknown(&character.to_string(), index))
                    })
                    .collect::<Result<_, _>>()?
            }
            TryOutInput::Names { known } => {
                let ids: BTreeMap<&str, u32> =
                    known.iter().map(String::as_str).zip(0_u32..).collect();
                input
                    .split_whitespace()
                    .enumerate()
                    .map(|(index, name)| ids.get(name).copied().ok_or_else(|| unknown(name, index)))
                    .collect::<Result<_, _>>()?
            }
            TryOutInput::Numbers { count } => input
                .split(|character: char| character.is_whitespace() || character == ',')
                .filter(|entry| !entry.is_empty())
                .enumerate()
                .map(|(index, entry)| {
                    entry
                        .parse::<u32>()
                        .ok()
                        .filter(|id| id < count)
                        .ok_or_else(|| unknown(entry, index))
                })
                .collect::<Result<_, _>>()?,
        };
        if ids.is_empty() {
            return Err(TryOutError::Empty);
        }
        if ids.len() > context {
            return Err(TryOutError::TooLong {
                tokens: ids.len(),
                limit: context,
            });
        }
        Ok(ids)
    }

    /// `ids` as an input that [`read`](Self::read) turns into them again; none if there is
    /// no such input. The ids of plain text are bytes and have none here.
    pub(crate) fn write(&self, ids: &[u32]) -> Option<String> {
        let entries = |known: &[String]| {
            ids.iter()
                .map(|id| known.get(usize::try_from(*id).ok()?).cloned())
                .collect::<Option<Vec<String>>>()
        };
        match &self.input {
            TryOutInput::Text => None,
            TryOutInput::Characters { known } => entries(known).map(|entries| entries.concat()),
            TryOutInput::Names { known } => entries(known).map(|entries| entries.join(" ")),
            TryOutInput::Numbers { count } => ids.iter().all(|id| id < count).then(|| {
                let numbers: Vec<String> = ids.iter().map(u32::to_string).collect();
                numbers.join(" ")
            }),
        }
    }

    /// The name of the token `id`, ready to be shown on its own: a character that cannot be
    /// seen is written as an escape in quotes, a byte that is no character as a number in
    /// hexadecimal, and an id without an entry as `#` and its number.
    pub(crate) fn name(&self, id: u32) -> String {
        let nameless = || format!("#{id}");
        match &self.input {
            TryOutInput::Text => match u8::try_from(id) {
                Ok(byte) if byte.is_ascii_graphic() => char::from(byte).to_string(),
                Ok(byte) if matches!(byte, b' ' | b'\n' | b'\t') => {
                    seen(&char::from(byte).to_string())
                }
                Ok(byte) => format!("0x{byte:02X}"),
                Err(_) => nameless(),
            },
            TryOutInput::Characters { known } | TryOutInput::Names { known } => usize::try_from(id)
                .ok()
                .and_then(|index| known.get(index))
                .map_or_else(nameless, |entry| seen(entry)),
            TryOutInput::Numbers { .. } => id.to_string(),
        }
    }

    /// What the model knows, as an error lists it.
    fn known(&self) -> String {
        match &self.input {
            TryOutInput::Text => "every text".to_owned(),
            TryOutInput::Characters { known } | TryOutInput::Names { known } => {
                let entries: Vec<String> = known.iter().map(|entry| seen(entry)).collect();
                entries.join(" ")
            }
            TryOutInput::Numbers { count } => {
                format!("whole numbers from 0 to {}", count.saturating_sub(1))
            }
        }
    }
}

/// `entry` as it can be told from nothing: white space on its own in quotes, a line break
/// and a tab as `\n` and `\t`.
fn seen(entry: &str) -> String {
    match entry {
        "\n" => "'\\n'".to_owned(),
        "\t" => "'\\t'".to_owned(),
        blank if blank.trim().is_empty() => format!("'{}'", printable(blank)),
        other => clean_text(&printable(other), false, MAX_SHOWN_BYTES),
    }
}

/// The text of an answer, token by token.
#[derive(Debug, Default)]
pub(crate) struct AnswerText {
    stream: Utf8Stream,
    started: bool,
}

impl AnswerText {
    /// The text that becomes complete with the token `id`, the next one of the answer. A
    /// character of plain text spread over several tokens comes with its last one; a byte
    /// that can never become a character shows as U+FFFD. Names and numbers are separated by
    /// a space. No character that steers a terminal or hides text passes.
    pub(crate) fn push(&mut self, tokens: &Tokens, id: u32) -> String {
        let first = !std::mem::replace(&mut self.started, true);
        let text = match &tokens.input {
            TryOutInput::Text => match u8::try_from(id) {
                Ok(byte) => {
                    let before = self.stream.dropped_invalid_bytes();
                    let whole = self.stream.push(&[byte]);
                    let dropped = self.stream.dropped_invalid_bytes().saturating_sub(before);
                    format!("{}{whole}", NO_CHARACTER.repeat(dropped))
                }
                Err(_) => NO_CHARACTER.to_owned(),
            },
            TryOutInput::Characters { known } => usize::try_from(id)
                .ok()
                .and_then(|index| known.get(index))
                .map_or_else(|| NO_CHARACTER.to_owned(), String::clone),
            TryOutInput::Names { .. } | TryOutInput::Numbers { .. } => {
                format!("{}{}", if first { "" } else { " " }, tokens.name(id))
            }
        };
        clean_text(&text, true, MAX_SHOWN_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::{AnswerText, Tokens};
    use crate::{TryOutError, TryOutInput};
    use easylabs_ir::{DatasetFormat, DatasetManifest, SCHEMA_VERSION};

    fn tokens(format: DatasetFormat, vocabulary: &[&str], count: u32) -> Tokens {
        let dataset = DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: "d".to_owned(),
            title: None,
            format,
            vocabulary: vocabulary.iter().map(|entry| (*entry).to_owned()).collect(),
            classes: Vec::new(),
            splits: Vec::new(),
        };
        Tokens::of(&dataset, count)
    }

    fn answer(tokens: &Tokens, ids: &[u32]) -> Vec<String> {
        let mut text = AnswerText::default();
        ids.iter().map(|id| text.push(tokens, *id)).collect()
    }

    #[test]
    fn plain_text_is_read_and_written_byte_by_byte() {
        let text = tokens(DatasetFormat::Text, &[], 256);
        assert_eq!(text.input, TryOutInput::Text);
        // "ä" is C3 A4.
        assert_eq!(text.read("aä", 3).unwrap(), [97, 0xC3, 0xA4]);
        assert_eq!(
            text.read("aä", 2).unwrap_err(),
            TryOutError::TooLong {
                tokens: 3,
                limit: 2,
            }
        );
        assert_eq!(answer(&text, &[97, 0xC3, 0xA4, 98]), ["a", "", "ä", "b"]);
        // A lead byte without its rest, and a byte that begins nothing.
        assert_eq!(
            answer(&text, &[0xC3, 98, 0xFF]),
            ["", "\u{fffd}b", "\u{fffd}"]
        );
        // An escape sequence for a terminal does not pass, a line break does.
        assert_eq!(answer(&text, &[0x1B, 10]), ["?", "\n"]);
        for (id, name) in [
            (97, "a"),
            (32, "' '"),
            (10, "'\\n'"),
            (0xC3, "0xC3"),
            (7, "0x07"),
        ] {
            assert_eq!(text.name(id), name);
        }
    }

    #[test]
    fn characters_are_read_one_by_one_and_an_unknown_one_is_named_with_its_place() {
        let letters = tokens(DatasetFormat::JsonLines, &[" ", "a", "ä"], 3);
        assert_eq!(letters.read("ä a", 8).unwrap(), [2, 0, 1]);
        assert_eq!(
            letters.read("aXa", 8).unwrap_err(),
            TryOutError::Unknown {
                found: "X".to_owned(),
                place: 2,
                known: "' ' a ä".to_owned(),
            }
        );
        // A character nobody can see is named by its number.
        let hidden = letters.read("a\u{200b}", 8).unwrap_err();
        assert!(
            matches!(&hidden, TryOutError::Unknown { found, place: 2, .. } if found == "\\u{200b}"),
            "{hidden:?}"
        );
        assert_eq!(letters.read("", 8).unwrap_err(), TryOutError::Empty);
        assert_eq!(answer(&letters, &[1, 0, 2]), ["a", " ", "ä"]);
        assert_eq!(letters.write(&[2, 0, 1]).unwrap(), "ä a");
        assert_eq!(letters.write(&[3]), None);
    }

    #[test]
    fn names_are_separated_by_spaces() {
        let names = tokens(DatasetFormat::JsonLines, &["+", "a0", "a1"], 3);
        assert_eq!(names.read("  + a1\na0 ", 8).unwrap(), [0, 2, 1]);
        assert!(matches!(
            names.read("+ a7", 8).unwrap_err(),
            TryOutError::Unknown { found, place: 2, .. } if found == "a7"
        ));
        assert_eq!(names.read(" \n ", 8).unwrap_err(), TryOutError::Empty);
        assert_eq!(answer(&names, &[1, 2]), ["a0", " a1"]);
        assert_eq!(names.write(&[0, 2]).unwrap(), "+ a1");
    }

    #[test]
    fn without_a_vocabulary_the_input_is_numbers_the_model_knows() {
        let numbers = tokens(DatasetFormat::JsonLines, &[], 5);
        assert_eq!(numbers.input, TryOutInput::Numbers { count: 5 });
        assert_eq!(numbers.read("0, 4 3", 8).unwrap(), [0, 4, 3]);
        for wrong in ["5", "-1", "1.5", "a"] {
            let refused = numbers.read(wrong, 8).unwrap_err();
            assert!(
                matches!(&refused, TryOutError::Unknown { found, place: 1, known }
                    if found == wrong && known == "whole numbers from 0 to 4"),
                "{refused:?}"
            );
        }
        assert_eq!(answer(&numbers, &[4, 0]), ["4", " 0"]);
        assert_eq!(numbers.write(&[4, 0]).unwrap(), "4 0");
    }

    #[test]
    fn a_vocabulary_that_does_not_fit_the_model_names_only_what_the_model_knows() {
        // More entries than ids: the last entry is nothing the model reads.
        let longer = tokens(DatasetFormat::JsonLines, &["a", "b", "c"], 2);
        assert_eq!(longer.read("ab", 8).unwrap(), [0, 1]);
        assert_eq!(longer.read("c", 8).unwrap_err().code(), "EL-CORE-142");
        // Fewer entries than ids: the model can answer with an id that has no name.
        let shorter = tokens(DatasetFormat::JsonLines, &["a", "b"], 3);
        assert_eq!(shorter.name(2), "#2");
        assert_eq!(answer(&shorter, &[2]), ["\u{fffd}"]);
    }
}
