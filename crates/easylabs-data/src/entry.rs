//! One entry of a dataset, and the narrow way from its text to the ids a model reads.

use crate::{
    DataError,
    keys::{self, Key},
};
use serde_json::{Map, Value};

/// One entry of a dataset file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The number of its line in the file, from 1.
    pub line: u64,
    /// What it holds.
    pub content: EntryContent,
    /// The object with every number as it is written, where the JSON reader rounded one (see
    /// [`keys::with_exact_numbers`]); only the keys are made of it.
    pub(crate) exact: Option<Box<Map<String, Value>>>,
}

/// What an entry holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryContent {
    /// A line of a text file, without its line break.
    Text(String),
    /// The object on a line of a JSON Lines file.
    Json(Map<String, Value>),
}

/// Where the text of an entry is taken from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextSource {
    /// The whole line of a text file.
    Line,
    /// A text field of a JSON object.
    Field(String),
}

/// Turns text into the ids a model reads. A tokenizer implements it; this crate has none.
pub trait Encoder {
    /// The ids of `text`.
    fn encode(&mut self, text: &str) -> Result<Vec<u32>, EncodeFailure>;
}

/// Why an [`Encoder`] refused a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeFailure {
    /// The stable code of the encoder's error.
    pub code: &'static str,
    /// What the encoder reports.
    pub message: String,
}

impl Entry {
    /// The text at `source`, if the entry has one there.
    pub fn text_at(&self, source: &TextSource) -> Option<&str> {
        match (&self.content, source) {
            (EntryContent::Text(text), TextSource::Line) => Some(text),
            (EntryContent::Json(object), TextSource::Field(name)) => {
                object.get(name).and_then(Value::as_str)
            }
            _ => None,
        }
    }

    /// The ids of the text at `source`, made by `encoder`.
    pub fn encode(
        &self,
        source: &TextSource,
        encoder: &mut dyn Encoder,
    ) -> Result<Vec<u32>, DataError> {
        let Some(text) = self.text_at(source) else {
            let source_name = match source {
                TextSource::Line => "the whole line".to_owned(),
                TextSource::Field(name) => format!("the text field \"{name}\""),
            };
            return Err(DataError::NoText {
                line: self.line,
                source_name,
            });
        };
        encoder.encode(text).map_err(|failure| DataError::Encode {
            line: self.line,
            code: failure.code,
            message: failure.message,
        })
    }

    /// Calls `visit` with every text in the entry: the line of a text file, or every text
    /// value in a JSON object, nested ones included, in key order.
    pub(crate) fn for_each_text(&self, visit: &mut dyn FnMut(&str)) {
        match &self.content {
            EntryContent::Text(text) => visit(text),
            EntryContent::Json(object) => {
                for value in object.values() {
                    texts_in(value, visit);
                }
            }
        }
    }

    /// Whether the entry holds no character other than white space.
    pub(crate) fn is_blank(&self) -> bool {
        let mut blank = true;
        self.for_each_text(&mut |text| blank &= text.trim().is_empty());
        blank
    }

    /// Whether the entry is a blank line of a text file. Such lines are not handed out for
    /// training; in JSON Lines every line is an entry.
    pub(crate) fn is_blank_line(&self) -> bool {
        matches!(&self.content, EntryContent::Text(text) if text.trim().is_empty())
    }

    /// Whether the entry is a line of a text file that divides the text and says nothing of its
    /// own: one without a letter or a digit, such as `***`, or a mark such as `<|endoftext|>`.
    pub(crate) fn only_divides(&self) -> bool {
        matches!(&self.content, EntryContent::Text(text) if is_divider(text.trim()))
    }

    /// The key that says whether two entries are the same.
    pub(crate) fn key(&self) -> Key {
        match &self.content {
            EntryContent::Text(text) => keys::text_key(text),
            EntryContent::Json(object) => keys::object_key(self.exact.as_deref().unwrap_or(object)),
        }
    }

    /// The key of the value of the field `name`, if the entry is an object that has it.
    pub(crate) fn field_key(&self, name: &str) -> Option<Key> {
        let EntryContent::Json(object) = &self.content else {
            return None;
        };
        let object = self.exact.as_deref().unwrap_or(object);
        object.get(name).map(keys::value_key)
    }
}

/// Whether `line`, which has no white space at its ends, has no letter and no digit, or is one
/// mark `<|name|>` as a whole.
fn is_divider(line: &str) -> bool {
    let mark = line
        .strip_prefix("<|")
        .and_then(|rest| rest.strip_suffix("|>"))
        .is_some_and(|name| !name.contains(['<', '|', '>']));
    mark || !line.contains(char::is_alphanumeric)
}

fn texts_in(value: &Value, visit: &mut dyn FnMut(&str)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter().for_each(|item| texts_in(item, visit)),
        Value::Object(entries) => entries.values().for_each(|item| texts_in(item, visit)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(content: EntryContent) -> Entry {
        Entry {
            line: 1,
            content,
            exact: None,
        }
    }

    fn only_divides(line: &str) -> bool {
        entry(EntryContent::Text(line.to_owned())).only_divides()
    }

    #[test]
    fn a_line_without_a_letter_or_a_digit_and_a_whole_mark_only_divide() {
        for line in [
            "***",
            "* * *",
            "---",
            "  ===\t",
            "\u{2014}",
            "}",
            "<|endoftext|>",
            " <|im_end|> ",
        ] {
            assert!(only_divides(line), "{line:?}");
        }
    }

    #[test]
    fn a_line_that_says_something_does_not_only_divide() {
        for line in [
            "The end.",
            "* * * 7 * * *",
            "\u{E9}",
            "\u{5B57}",
            "[END]",
            "<endoftext>",
            "<|im_start|>user",
            "<|im_start|>yes<|im_end|>",
        ] {
            assert!(!only_divides(line), "{line:?}");
        }
        // An entry of JSON Lines is an example, whatever its texts hold.
        let mut object = Map::new();
        object.insert("text".to_owned(), Value::from("***"));
        assert!(!entry(EntryContent::Json(object)).only_divides());
    }
}
