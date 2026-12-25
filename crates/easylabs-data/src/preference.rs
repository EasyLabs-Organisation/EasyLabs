//! Preference pairs for training with DPO: a prompt, a chosen and a rejected answer.
//!
//! The format is JSON Lines with exactly the text fields `prompt`, `chosen` and `rejected`
//! per line, the text pair layout of Hugging Face TRL. [`Content::Preferences`] checks it.

use crate::{
    Content, DataError, DataLimits, DatasetRef, Entry, EntryContent, Hint, HintKey, LengthSummary,
    check::scan_split,
    dataset::find_split,
    keys::{self, Key},
    progress::{ProgressFn, Stage},
    summary::{self, LengthCounter, hint_if},
};
use easylabs_ir::{DatasetFormat, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// One preference pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferencePair {
    /// The input.
    pub prompt: String,
    /// The answer that is preferred.
    pub chosen: String,
    /// The answer that is not.
    pub rejected: String,
}

impl PreferencePair {
    /// The pair an entry holds. The entry has to come from a file checked with
    /// [`Content::Preferences`]; any other entry gives [`DataError::NoText`].
    pub fn from_entry(entry: &Entry) -> Result<Self, DataError> {
        let field = |name: &str| -> Result<String, DataError> {
            let text = match &entry.content {
                EntryContent::Json(object) => object.get(name).and_then(Value::as_str),
                EntryContent::Text(_) => None,
            };
            text.map(str::to_owned).ok_or_else(|| DataError::NoText {
                line: entry.line,
                source_name: format!("the text field \"{name}\""),
            })
        };
        Ok(Self {
            prompt: field("prompt")?,
            chosen: field("chosen")?,
            rejected: field("rejected")?,
        })
    }
}

/// What is in one split of preference pairs, as data for a display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferenceDescription {
    /// The version of the format the description was written in.
    pub schema_version: u32,
    /// The name of the dataset.
    pub dataset: String,
    /// The name of the split.
    pub split: String,
    /// The number of pairs.
    pub pairs: u64,
    /// The number of different prompts, white space aside.
    pub distinct_prompts: u64,
    /// Pairs that repeat an earlier pair, white space aside.
    pub duplicate_pairs: u64,
    /// How long the prompts are, in characters.
    pub prompt: LengthSummary,
    /// How long the chosen answers are.
    pub chosen: LengthSummary,
    /// How long the rejected answers are.
    pub rejected: LengthSummary,
    /// Pairs whose chosen answer is longer than the rejected one. Many of them can teach a
    /// model that longer is better.
    pub chosen_longer: u64,
    /// Pairs whose rejected answer is longer than the chosen one.
    pub rejected_longer: u64,
    /// What is worth a look, as keys to translate.
    pub hints: Vec<Hint>,
}

impl PreferenceDescription {
    /// The description as the bytes of a JSON file.
    pub fn to_json(&self) -> Result<Vec<u8>, DataError> {
        summary::to_json(self, "preference description")
    }

    /// Reads a description written by [`PreferenceDescription::to_json`].
    pub fn from_json(bytes: &[u8]) -> Result<Self, DataError> {
        summary::from_json(bytes, "preference description", |description: &Self| {
            description.schema_version
        })
    }
}

/// Checks the split `split` of `dataset` as preference pairs and describes it, in one pass.
///
/// Memory: two 16-byte keys per pair, for duplicates and different prompts, and one more
/// with its line for the check of contradictions, each in a hash table: at most
/// [`DataLimits::SCAN_BYTES_PER_ENTRY`] bytes per pair.
pub fn describe_preferences(
    dataset: &DatasetRef<'_>,
    split: &str,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<PreferenceDescription, DataError> {
    limits.check()?;
    let found = find_split(dataset, split, limits)?;
    if found.format != DatasetFormat::JsonLines {
        return Err(DataError::request(
            "dataset",
            "preference pairs are stored as JSON Lines",
        ));
    }
    let mut prompts: HashSet<Key> = HashSet::new();
    let mut seen: HashSet<Key> = HashSet::new();
    let (mut pairs, mut duplicates, mut chosen_longer, mut rejected_longer) = (0, 0, 0, 0);
    let mut lengths = [
        LengthCounter::new(),
        LengthCounter::new(),
        LengthCounter::new(),
    ];
    scan_split(
        &found,
        &Content::Preferences,
        limits,
        Stage::Describing,
        progress,
        &mut |_line, entry| {
            let pair = PreferencePair::from_entry(entry)?;
            let texts = [&pair.prompt, &pair.chosen, &pair.rejected];
            let counts = texts.map(|text| text.chars().count() as u64);
            for (counter, count) in lengths.iter_mut().zip(counts) {
                counter.add(count);
            }
            let [_, chosen, rejected] = counts;
            if chosen > rejected {
                chosen_longer += 1;
            } else if rejected > chosen {
                rejected_longer += 1;
            }
            let [prompt_key, chosen_key, rejected_key] = texts.map(|text| keys::text_key(text));
            prompts.insert(prompt_key);
            if !seen.insert(keys::combined_key(&[prompt_key, chosen_key, rejected_key])) {
                duplicates += 1;
            }
            pairs += 1;
            Ok(())
        },
    )?;
    let mut hints = Vec::new();
    hint_if(&mut hints, HintKey::DuplicatePairs, duplicates);
    let [prompt, chosen, rejected] = lengths.map(|counter| counter.summary());
    Ok(PreferenceDescription {
        schema_version: SCHEMA_VERSION,
        dataset: dataset.name.to_owned(),
        split: split.to_owned(),
        pairs,
        distinct_prompts: prompts.len() as u64,
        duplicate_pairs: duplicates,
        prompt,
        chosen,
        rejected,
        chosen_longer,
        rejected_longer,
        hints,
    })
}
