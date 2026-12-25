//! The list of merges of a `tokenizer.json`: lines `"a b"` or pairs `["a", "b"]`, not mixed,
//! each half checked against the bound on one token before it is copied.

use super::json::Budget;
use crate::TokenizerError;
use serde::de::{self, DeserializeSeed, Deserializer, SeqAccess, Visitor};
use std::fmt;

/// One entry of the list of merges: a line `"a b"` or a pair `["a", "b"]`.
enum MergeEntry {
    /// A line; `None` for a `#version` line.
    Line(Option<(Box<str>, Box<str>)>),
    /// A pair.
    Pair(Box<str>, Box<str>),
}

/// The list of merges of the model.
pub(crate) struct Merges<'b, 'l>(pub(crate) &'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Merges<'_, '_> {
    type Value = Vec<(Box<str>, Box<str>)>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Merges<'_, '_> {
    type Value = Vec<(Box<str>, Box<str>)>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list of merges")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let budget = self.0;
        let mut merges = Vec::new();
        let (mut lines, mut pairs) = (false, false);
        // Every entry of the list counts against the bound, also a `#version` line that
        // makes no merge: the bound is on what is read.
        let mut entries = 0_usize;
        while let Some(entry) = seq.next_element_seed(Merge(budget, entries))? {
            entries += 1;
            budget.count_entry("model.merges", entries, budget.limits.max_merges)?;
            match entry {
                MergeEntry::Line(line) => {
                    lines = true;
                    merges.extend(line);
                }
                MergeEntry::Pair(left, right) => {
                    pairs = true;
                    merges.push((left, right));
                }
            }
            if lines && pairs {
                return Err(budget.fail(TokenizerError::HfNotThisFormat {
                    detail: "the merges mix lines \"a b\" and pairs [\"a\", \"b\"]".to_owned(),
                }));
            }
        }
        Ok(merges)
    }
}

/// One merge, at the given place of the list.
struct Merge<'b, 'l>(&'b Budget<'l>, usize);

/// Checks one half of a merge before it is copied.
fn half<E: de::Error>(budget: &Budget<'_>, text: &str) -> Result<Box<str>, E> {
    let limit = budget.limits.max_token_bytes;
    if text.len() > limit {
        return Err(budget.fail(TokenizerError::HfTokenTooLong {
            bytes: text.len(),
            limit,
        }));
    }
    Ok(text.into())
}

/// One half of a merge in the pair form.
struct Half<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Half<'_, '_> {
    type Value = Box<str>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Box<str>, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for Half<'_, '_> {
    type Value = Box<str>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("one half of a merge")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Box<str>, E> {
        half(self.0, text)
    }
}

impl Merge<'_, '_> {
    fn malformed<E: de::Error>(&self) -> E {
        self.0.fail(TokenizerError::HfNotThisFormat {
            detail: format!("merge {} is not two tokens", self.1),
        })
    }
}

impl<'de> DeserializeSeed<'de> for Merge<'_, '_> {
    type Value = MergeEntry;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<MergeEntry, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Merge<'_, '_> {
    type Value = MergeEntry;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a merge")
    }

    fn visit_str<E: de::Error>(self, line: &str) -> Result<MergeEntry, E> {
        if line.starts_with("#version") {
            return Ok(MergeEntry::Line(None));
        }
        let mut halves = line.split(' ');
        match (halves.next(), halves.next(), halves.next()) {
            (Some(left), Some(right), None) => Ok(MergeEntry::Line(Some((
                half(self.0, left)?,
                half(self.0, right)?,
            )))),
            _ => Err(self.malformed()),
        }
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<MergeEntry, A::Error> {
        let left = seq.next_element_seed(Half(self.0))?;
        let right = seq.next_element_seed(Half(self.0))?;
        let more: Option<de::IgnoredAny> = seq.next_element()?;
        match (left, right, more) {
            (Some(left), Some(right), None) => Ok(MergeEntry::Pair(left, right)),
            _ => Err(self.malformed()),
        }
    }
}
