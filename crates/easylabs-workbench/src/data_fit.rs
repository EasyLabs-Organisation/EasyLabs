//! Whether a dataset suits a model, as far as that is known before a run starts.
//!
//! The worker is the authority: it reads the whole file of the training part and refuses
//! what the model cannot read. The functions here ask the same of what is known already (the
//! description of the dataset, its first entries, the token input of the graph), so that a
//! person sees while choosing what a start would only refuse. They call nothing a misfit
//! that they do not know to be one: what is unknown stays with the worker.

use crate::{Arg, DatasetInfo, DatasetPreview, Msg, SplitIntegrity};
use easylabs_ir::{DatasetFormat, Graph, ParamValue};
use serde::Deserialize;

/// The part of a dataset a run learns from.
pub const TRAINING_PART: &str = "train";

/// The block the data is fed into.
const TOKEN_INPUT: &str = "std.input_ids";
/// The values a byte can have; plain text is fed byte by byte.
const BYTE_VALUES: i64 = 256;
/// How an entry of a preview ends that was cut because it is long. No whole line of
/// examples ends so.
const CUT: &str = "...";

/// What a model reads: how many different tokens it knows and how long a sequence may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenInput {
    /// The number of token ids the model knows: 0 up to this number.
    pub vocab: i64,
    /// The longest sequence the model reads.
    pub context: u64,
}

impl TokenInput {
    /// The token input of `graph`; none if it does not have exactly one that states both
    /// numbers.
    pub fn of(graph: &Graph) -> Option<Self> {
        let mut inputs = graph
            .nodes
            .iter()
            .filter(|node| node.block.as_str() == TOKEN_INPUT);
        let node = inputs.next()?;
        if inputs.next().is_some() {
            return None;
        }
        let whole = |name: &str| match node.params.get(name) {
            Some(ParamValue::Int(value)) => Some(*value),
            _ => None,
        };
        Some(Self {
            vocab: whole("vocab").filter(|vocab| *vocab > 0)?,
            context: whole("context").and_then(|context| u64::try_from(context).ok())?,
        })
    }
}

/// One line of examples: token ids and, per position, the right answer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    ids: Vec<i64>,
    target: Vec<i64>,
}

/// What the first entries of a part of examples say about the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExampleFacts {
    /// How many entries were looked at.
    pub looked_at: u64,
    /// Whether those are all entries of the part.
    pub all: bool,
    /// The number of the first entry that is no example, counted from 1.
    pub no_example: Option<u64>,
    /// The number of the first entry whose length differs from the first one.
    pub uneven: Option<u64>,
    /// The number of positions of the first example.
    pub positions: Option<u64>,
    /// The largest token id found.
    pub largest_id: Option<i64>,
}

impl ExampleFacts {
    /// What the entries of `preview` say. An entry that was cut for the preview says
    /// nothing.
    pub fn of(preview: &DatasetPreview) -> Self {
        let mut facts = Self::default();
        let mut cut = false;
        for (number, item) in (1..).zip(&preview.items) {
            let example = match serde_json::from_str::<Example>(item) {
                Ok(example) => example,
                Err(_) if item.ends_with(CUT) => {
                    cut = true;
                    continue;
                }
                Err(_) => {
                    facts.no_example.get_or_insert(number);
                    continue;
                }
            };
            facts.looked_at += 1;
            let negative = example.ids.iter().chain(&example.target).any(|id| *id < 0);
            if example.ids.is_empty() || example.ids.len() != example.target.len() || negative {
                facts.no_example.get_or_insert(number);
                continue;
            }
            let length = u64::try_from(example.ids.len()).unwrap_or(u64::MAX);
            if *facts.positions.get_or_insert(length) != length {
                facts.uneven.get_or_insert(number);
            }
            facts.largest_id = facts.largest_id.max(example.ids.iter().copied().max());
        }
        let shown = u64::try_from(preview.items.len()).unwrap_or(u64::MAX);
        facts.all = !cut && preview.total == Some(shown);
        facts
    }
}

/// Why a run cannot learn from a dataset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misfit {
    /// It has no part to train on.
    NoTrainingPart,
    /// The file of its training part is gone.
    Missing,
    /// The file of its training part is not the one that was added.
    Changed,
    /// It is plain text, and the model does not know every value a byte can have.
    NotForText {
        /// The number of tokens the model knows.
        vocab: i64,
    },
    /// Its text is too short for one sequence and the byte after it.
    TooShort {
        /// The size of the text in bytes.
        bytes: u64,
        /// The least number of bytes the model needs.
        needed: u64,
    },
    /// An entry is not a line of token ids and answers.
    NoExample {
        /// The number of the entry.
        entry: u64,
    },
    /// Its examples do not all have the same length.
    Uneven {
        /// The number of the first entry that differs.
        entry: u64,
    },
    /// Its examples are longer than the model reads.
    TooLong {
        /// The number of positions of an example.
        positions: u64,
        /// The most the model reads.
        context: u64,
    },
    /// It holds no preference pairs, and the training needs them.
    NoPairs,
    /// It holds preference pairs, and the training is not one with them.
    OnlyPairs,
    /// An example holds a token the model does not know.
    UnknownToken {
        /// The number of the token.
        id: i64,
        /// The largest number the model knows.
        last: i64,
    },
}

impl Misfit {
    /// The reason as a text of the interface: what does not suit and what to do about it.
    pub fn msg(&self) -> Msg {
        match *self {
            Self::NoTrainingPart => {
                Msg::new("data_fit.no_training_part").with("part", Arg::Text(TRAINING_PART.into()))
            }
            Self::Missing => Msg::new("data_fit.missing"),
            Self::Changed => Msg::new("data_fit.changed"),
            Self::NotForText { vocab } => {
                Msg::new("data_fit.not_for_text").with("vocab", Arg::Int(vocab))
            }
            Self::TooShort { bytes, needed } => Msg::new("data_fit.too_short")
                .with("bytes", Arg::Count(bytes))
                .with("needed", Arg::Count(needed)),
            Self::NoExample { entry } => {
                Msg::new("data_fit.no_example").with("entry", Arg::Count(entry))
            }
            Self::Uneven { entry } => Msg::new("data_fit.uneven").with("entry", Arg::Count(entry)),
            Self::TooLong { positions, context } => Msg::new("data_fit.too_long")
                .with("positions", Arg::Count(positions))
                .with("context", Arg::Count(context)),
            Self::NoPairs => Msg::new("data_fit.no_pairs"),
            Self::OnlyPairs => Msg::new("data_fit.only_pairs"),
            Self::UnknownToken { id, last } => Msg::new("data_fit.unknown_token")
                .with("id", Arg::Int(id))
                .with("last", Arg::Int(last)),
        }
    }
}

/// Why no run at all can learn from `dataset`, whatever its model: its training part is not
/// there or not as it was added. None if nothing is known against it.
pub fn training_part_misfit(dataset: &DatasetInfo) -> Option<Misfit> {
    let mut parts = dataset.manifest.splits.iter();
    if !parts.any(|split| split.name == TRAINING_PART) {
        return Some(Misfit::NoTrainingPart);
    }
    let state = dataset
        .splits
        .iter()
        .find(|(name, _)| name == TRAINING_PART)
        .map(|(_, state)| state);
    match state {
        Some(SplitIntegrity::Missing) => Some(Misfit::Missing),
        Some(SplitIntegrity::Changed { .. }) => Some(Misfit::Changed),
        Some(SplitIntegrity::Verified | SplitIntegrity::NotChecked) | None => None,
    }
}

/// Why training on preference pairs cannot use `dataset`. `pairs` says whether it holds such
/// pairs, if that is known. None if nothing is known against it.
pub fn pairs_misfit(dataset: &DatasetInfo, pairs: Option<bool>) -> Option<Misfit> {
    if let Some(misfit) = training_part_misfit(dataset) {
        return Some(misfit);
    }
    // Pairs come as one line each, so plain text never holds any.
    let none = dataset.manifest.format == DatasetFormat::Text || pairs == Some(false);
    none.then_some(Misfit::NoPairs)
}

/// Why a model with the token input `input` cannot learn from `dataset`. `examples` is what
/// the first entries of its training part say, if it holds examples and they were read. None
/// if nothing is known against it.
pub fn data_misfit(
    dataset: &DatasetInfo,
    examples: Option<&ExampleFacts>,
    input: Option<&TokenInput>,
) -> Option<Misfit> {
    if let Some(misfit) = training_part_misfit(dataset) {
        return Some(misfit);
    }
    match dataset.manifest.format {
        DatasetFormat::Text => {
            let input = input?;
            if input.vocab < BYTE_VALUES {
                return Some(Misfit::NotForText { vocab: input.vocab });
            }
            let mut splits = dataset.manifest.splits.iter();
            let bytes = splits.find(|split| split.name == TRAINING_PART)?.bytes;
            (bytes <= input.context).then(|| Misfit::TooShort {
                bytes,
                needed: input.context.saturating_add(1),
            })
        }
        DatasetFormat::JsonLines => {
            let facts = examples?;
            if let Some(entry) = facts.no_example {
                return Some(Misfit::NoExample { entry });
            }
            if let Some(entry) = facts.uneven {
                return Some(Misfit::Uneven { entry });
            }
            let input = input?;
            if let Some(positions) = facts.positions.filter(|length| *length > input.context) {
                return Some(Misfit::TooLong {
                    positions,
                    context: input.context,
                });
            }
            let id = facts.largest_id.filter(|id| *id >= input.vocab)?;
            Some(Misfit::UnknownToken {
                id,
                last: input.vocab - 1,
            })
        }
    }
}
