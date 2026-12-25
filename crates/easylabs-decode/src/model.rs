//! The one thing the generation loop needs from a model: the logits of the next position.

use crate::ModelError;
use easylabs_api::{Batch, HostTensor, HostValues, Ops, RefOps, Session};
use std::fmt;

/// A model as the generation loop sees it: given a sequence of token ids, the logits of
/// the token that comes next.
///
/// The loop never hands over more than [`NextTokenModel::context_length`] tokens and never
/// an empty sequence; when the text grows longer, it hands over the last tokens only. The
/// answer has exactly [`NextTokenModel::vocab_size`] logits, one per token id; minus
/// infinity marks a token that cannot follow, every other logit is a number.
pub trait NextTokenModel {
    /// The number of tokens the model knows: logits are given for ids `0..vocab_size()`.
    fn vocab_size(&self) -> usize;

    /// The most tokens the model reads at once, at least 1.
    fn context_length(&self) -> usize;

    /// The logits of the token after `context`.
    fn next_logits(&mut self, context: &[u32]) -> Result<Vec<f32>, ModelError>;
}

/// A fixed bigram model computed with [`RefOps`]: the logits of the next token depend on
/// the last token only, and are a row of a table given by hand.
///
/// It is the test model of the generation loop: its answer can be worked out without
/// running it, so a generated sequence can be checked against a sequence known in advance.
/// Each call looks the row up with [`Ops::select`] on reference operations, the way an
/// embedding layer of a real model would.
#[derive(Debug, Clone)]
pub struct BigramModel {
    vocab_size: usize,
    context_length: usize,
    table: Vec<f32>,
    ops: RefOps,
}

impl BigramModel {
    /// A model over `vocab_size` tokens. `table` holds `vocab_size` rows of `vocab_size`
    /// logits: row `a`, entry `b` is the logit of token `b` after token `a`.
    pub fn new(
        vocab_size: usize,
        context_length: usize,
        table: Vec<f32>,
    ) -> Result<Self, ModelError> {
        let invalid = |reason: String| ModelError::Invalid { reason };
        if vocab_size == 0 {
            return Err(invalid("the vocabulary is empty".to_owned()));
        }
        if context_length == 0 {
            return Err(invalid("the context length is 0".to_owned()));
        }
        let cells = vocab_size.checked_mul(vocab_size);
        if cells != Some(table.len()) {
            return Err(invalid(format!(
                "the table has {} logits, {vocab_size} rows of {vocab_size} are needed",
                table.len()
            )));
        }
        Ok(Self {
            vocab_size,
            context_length,
            table,
            ops: RefOps::new(0),
        })
    }

    /// The logits after token `previous`, straight from the table.
    pub fn row(&self, previous: u32) -> Option<&[f32]> {
        let start = (previous as usize).checked_mul(self.vocab_size)?;
        self.table.get(start..start.checked_add(self.vocab_size)?)
    }
}

impl NextTokenModel for BigramModel {
    fn vocab_size(&self) -> usize {
        self.vocab_size
    }

    fn context_length(&self) -> usize {
        self.context_length
    }

    fn next_logits(&mut self, context: &[u32]) -> Result<Vec<f32>, ModelError> {
        let Some(last) = context.last() else {
            return Err(ModelError::EmptyContext);
        };
        if *last as usize >= self.vocab_size {
            return Err(ModelError::Output {
                reason: format!(
                    "the token {last} is not one of the {} tokens of the model",
                    self.vocab_size
                ),
            });
        }
        let ops = &mut self.ops;
        ops.end_step();
        let table = ops.tensor_f32(&[self.vocab_size, self.vocab_size], &self.table)?;
        let index = ops.tensor_i64(&[1], &[i64::from(*last)])?;
        let row = ops.select(table, 0, index)?;
        Ok(ops.read(row)?)
    }
}

/// A [`Session`] of an engine as a [`NextTokenModel`].
///
/// Every call evaluates the session on a batch with one field: the token ids, as an `i64`
/// tensor of shape `[1, positions]`. The output it reads has the logits of every position,
/// of shape `[1, positions, vocabulary]` or `[positions, vocabulary]`; the last row is the
/// answer. The whole context is evaluated at every call: there is no cache of earlier
/// positions.
pub struct SessionModel {
    session: Box<dyn Session>,
    field: String,
    output: usize,
    vocab_size: usize,
    context_length: usize,
}

impl SessionModel {
    /// A model that feeds the batch field `field` and reads output number `output` of the
    /// session (in the order of the graph file).
    pub fn new(
        session: Box<dyn Session>,
        field: &str,
        output: usize,
        vocab_size: usize,
        context_length: usize,
    ) -> Result<Self, ModelError> {
        if vocab_size == 0 || context_length == 0 {
            return Err(ModelError::Invalid {
                reason: format!(
                    "a vocabulary of {vocab_size} and a context length of {context_length}; \
                     both have to be at least 1"
                ),
            });
        }
        Ok(Self {
            session,
            field: field.to_owned(),
            output,
            vocab_size,
            context_length,
        })
    }
}

impl fmt::Debug for SessionModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionModel")
            .field("field", &self.field)
            .field("output", &self.output)
            .field("vocab_size", &self.vocab_size)
            .field("context_length", &self.context_length)
            .finish_non_exhaustive()
    }
}

impl NextTokenModel for SessionModel {
    fn vocab_size(&self) -> usize {
        self.vocab_size
    }

    fn context_length(&self) -> usize {
        self.context_length
    }

    fn next_logits(&mut self, context: &[u32]) -> Result<Vec<f32>, ModelError> {
        if context.is_empty() {
            return Err(ModelError::EmptyContext);
        }
        let positions = context.len();
        let ids = context.iter().map(|id| i64::from(*id)).collect();
        let batch = Batch::from([(
            self.field.clone(),
            HostTensor::i64(vec![1, positions], ids)?,
        )]);
        let report = self.session.eval(&batch)?;
        let output = |reason: String| ModelError::Output { reason };
        let count = report.outputs.len();
        let Some(tensor) = report.outputs.into_iter().nth(self.output) else {
            return Err(output(format!(
                "the session has {count} outputs, output number {} was asked for",
                self.output
            )));
        };
        let expected = [
            vec![1, positions, self.vocab_size],
            vec![positions, self.vocab_size],
        ];
        if !expected
            .iter()
            .any(|shape| shape.as_slice() == tensor.shape())
        {
            return Err(output(format!(
                "the logits have the shape {:?}, [1, {positions}, {}] is needed",
                tensor.shape(),
                self.vocab_size
            )));
        }
        let HostValues::F32(values) = tensor.values() else {
            return Err(output(
                "the logits are whole numbers, f32 is needed".to_owned(),
            ));
        };
        let start = (positions - 1) * self.vocab_size;
        values
            .get(start..)
            .map(<[f32]>::to_vec)
            .ok_or_else(|| output("the logits are shorter than their shape".to_owned()))
    }
}
