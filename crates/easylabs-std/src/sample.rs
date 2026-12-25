//! The sample data of a template and the batches a training run takes from it.
//!
//! Sample data is stored as JSON Lines: one example per line, written as
//! `{"ids":[..],"target":[..]}`. `ids` are the token ids a model reads, `target` holds, per
//! position, the id the model should give out there: the next token for a language model,
//! the class for a classifier. Every line of a file has the same number of positions. The
//! format version is the one of the dataset manifest that lists the file.

use crate::StdError;
use easylabs_api::{Batch, Generator, HostTensor, PortTypes, TARGET};
use easylabs_ir::{DType, Dim, TensorType};
use serde::Deserialize;

/// The batch field the token ids of an example go to; `std.input_ids` reads it.
pub const IDS: &str = "ids";

/// One example: token ids and, per position, the id that is the right answer there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    /// The token ids the model reads.
    pub ids: Vec<i64>,
    /// The right answer at every position.
    pub target: Vec<i64>,
}

/// The examples of one file of sample data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleData {
    examples: Vec<Example>,
    positions: usize,
}

impl SampleData {
    /// Reads sample data from the bytes of a JSON Lines file.
    ///
    /// Refused, with the number of the line: a line that is not such an example, an
    /// example without positions, a negative id, `ids` and `target` of different lengths,
    /// and a line whose length differs from the first. An empty file is refused as well.
    pub fn from_json_lines(bytes: &[u8]) -> Result<Self, StdError> {
        let text = std::str::from_utf8(bytes).map_err(|error| StdError::SampleLine {
            line: 1,
            reason: format!("is not UTF-8 text: {error}"),
        })?;
        let mut examples = Vec::new();
        let mut positions = None;
        for (index, line) in text.split_terminator('\n').enumerate() {
            let number = index + 1;
            let refused = |reason: String| StdError::SampleLine {
                line: number,
                reason,
            };
            let line = line.strip_suffix('\r').unwrap_or(line);
            let example: Example = serde_json::from_str(line)
                .map_err(|error| refused(format!("is not an example: {error}")))?;
            let length = example.ids.len();
            if length == 0 {
                return Err(refused("has no positions".to_owned()));
            }
            if example.target.len() != length {
                return Err(refused(format!(
                    "has {length} ids but {} targets",
                    example.target.len()
                )));
            }
            if let Some(negative) = example
                .ids
                .iter()
                .chain(&example.target)
                .find(|id| **id < 0)
            {
                return Err(refused(format!("holds the negative id {negative}")));
            }
            match positions {
                None => positions = Some(length),
                Some(expected) if expected != length => {
                    return Err(refused(format!(
                        "has {length} positions, the first line has {expected}"
                    )));
                }
                Some(_) => {}
            }
            examples.push(example);
        }
        let Some(positions) = positions else {
            return Err(StdError::SampleLine {
                line: 1,
                reason: "is missing: the file holds no example".to_owned(),
            });
        };
        Ok(Self {
            examples,
            positions,
        })
    }

    /// The examples, in the order of the file.
    pub fn examples(&self) -> &[Example] {
        &self.examples
    }

    /// The number of examples, at least 1.
    pub fn len(&self) -> usize {
        self.examples.len()
    }

    /// Always `false`: sample data holds at least one example.
    pub fn is_empty(&self) -> bool {
        self.examples.is_empty()
    }

    /// The number of positions of every example.
    pub fn positions(&self) -> usize {
        self.positions
    }

    /// The largest token id the examples read.
    pub fn largest_id(&self) -> i64 {
        largest(self.examples.iter().flat_map(|example| &example.ids))
    }

    /// The largest id the examples expect as an answer.
    pub fn largest_target(&self) -> i64 {
        largest(self.examples.iter().flat_map(|example| &example.target))
    }

    /// The examples at `rows`, in this order, as a batch: `ids` and `target`, each of type
    /// `i64` and shape `[rows, positions]`.
    ///
    /// A batch whose ids cannot be counted, or for which the memory cannot be had, is an
    /// error, not a panic.
    pub fn batch(&self, rows: &[usize]) -> Result<Batch, StdError> {
        let count = values_of(rows.len(), self.positions)?;
        let mut ids = reserved(count)?;
        let mut target = reserved(count)?;
        for row in rows {
            let example = self.examples.get(*row).ok_or_else(|| StdError::Batch {
                reason: format!("there is no example {row}, the data holds {}", self.len()),
            })?;
            ids.extend_from_slice(&example.ids);
            target.extend_from_slice(&example.target);
        }
        let shape = vec![rows.len(), self.positions];
        let tensor = |values| {
            HostTensor::i64(shape.clone(), values).map_err(|error| StdError::Batch {
                reason: error.to_string(),
            })
        };
        Ok(Batch::from([
            (IDS.to_owned(), tensor(ids)?),
            (TARGET.to_owned(), tensor(target)?),
        ]))
    }
}

fn largest<'a>(ids: impl Iterator<Item = &'a i64>) -> i64 {
    ids.copied().max().unwrap_or(0)
}

/// The number of ids in one field of a batch of `rows` examples with `positions` each.
///
/// Refused when the ids of such a field cannot be counted in bytes on this machine: no
/// memory could hold them, and asking for it would end the program.
fn values_of(rows: usize, positions: usize) -> Result<usize, StdError> {
    rows.checked_mul(positions)
        .filter(|count| {
            count
                .checked_mul(size_of::<i64>())
                .is_some_and(|bytes| isize::try_from(bytes).is_ok())
        })
        .ok_or_else(|| StdError::Batch {
            reason: format!(
                "a batch of {rows} examples of {positions} positions has more ids than this \
                 machine can count in bytes"
            ),
        })
}

/// An empty list with room for `count` values, or an error if the memory cannot be had.
fn reserved<T>(count: usize) -> Result<Vec<T>, StdError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|error| StdError::Batch {
            reason: format!("the memory for {count} values cannot be had: {error}"),
        })?;
    Ok(values)
}

/// The type of every batch field sample data gives: `ids` and `target`, each `i64` of shape
/// `[batch, seq]`. This is what an engine is told when a session is prepared.
pub fn batch_types() -> PortTypes {
    let tokens = TensorType {
        dtype: DType::I64,
        shape: vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("seq".to_owned()),
        ],
    };
    PortTypes::from([
        (IDS.to_owned(), tokens.clone()),
        (TARGET.to_owned(), tokens),
    ])
}

/// The batches of a training run over sample data.
///
/// The examples are taken in an order that is shuffled anew for every pass over the data,
/// from the seed of the run alone. The batch of a step is therefore known from the step
/// number, so a run that is continued from a checkpoint gets the same batches as one in a
/// single piece.
#[derive(Debug, Clone)]
pub struct Batches<'a> {
    data: &'a SampleData,
    size: usize,
    seed: u64,
}

impl<'a> Batches<'a> {
    /// The batches of `size` examples each over `data`, for a run with `seed`.
    ///
    /// Refused: a size of 0, and a size whose batch has more ids than this machine can
    /// count in bytes. A size that can be counted but not held in memory is refused by
    /// [`Batches::batch`]. The limit a safety profile sets on the batch size is checked
    /// with the recipe, not here.
    pub fn new(data: &'a SampleData, size: usize, seed: u64) -> Result<Self, StdError> {
        if size == 0 {
            return Err(StdError::Batch {
                reason: "a batch of 0 examples was asked for, at least 1 is needed".to_owned(),
            });
        }
        values_of(size, data.positions)?;
        Ok(Self { data, size, seed })
    }

    /// The batch of step `step`, counted from 0.
    pub fn batch(&self, step: u64) -> Result<Batch, StdError> {
        let count = self.data.len() as u64;
        let first = step
            .checked_mul(self.size as u64)
            .ok_or_else(|| StdError::Batch {
                reason: format!("step {step} lies beyond the examples this machine can count"),
            })?;
        let mut rows = reserved(self.size)?;
        let mut order: Option<(u64, Vec<usize>)> = None;
        for offset in 0..self.size as u64 {
            let place = first.checked_add(offset).ok_or_else(|| StdError::Batch {
                reason: format!("step {step} lies beyond the examples this machine can count"),
            })?;
            let (pass, index) = (place / count, (place % count) as usize);
            let current = match order.take() {
                Some((known, rows)) if known == pass => rows,
                _ => self.order(pass),
            };
            rows.push(current[index]);
            order = Some((pass, current));
        }
        self.data.batch(&rows)
    }

    /// The order of the examples in pass `pass` over the data: a Fisher-Yates shuffle.
    fn order(&self, pass: u64) -> Vec<usize> {
        let mut generator = Generator::for_name(self.seed, &format!("sample-data/pass-{pass}"));
        let mut rows: Vec<usize> = (0..self.data.len()).collect();
        for last in (1..rows.len()).rev() {
            let other = (generator.next_u64() % (last as u64 + 1)) as usize;
            rows.swap(last, other);
        }
        rows
    }
}
