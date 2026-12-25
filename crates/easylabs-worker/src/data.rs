//! The data of a run: a split of its dataset, read once into memory, checked against its
//! checksum, and cut into batches that depend only on the seed and the number of the step.
//!
//! A split is one of two things:
//!
//! - **Plain text** ([`DatasetFormat::Text`]) is fed byte by byte, so the model has to know
//!   every value a byte can have. It is cut into sequences as long as the context of the
//!   model, and the target of a position is the byte that follows.
//! - **Examples** ([`DatasetFormat::JsonLines`]) are lines `{"ids":[..],"target":[..]}` of
//!   token ids and, per position, the right answer, as [`SampleData`] of `easylabs-std`
//!   describes them. Every example is a sequence, and training takes them in the order of
//!   [`Batches`].

use crate::{
    codes,
    failure::{coded, failure},
    graph_input::{IDS, TokenInput},
};
use easylabs_api::{Batch, Generator, HostTensor, TARGET};
use easylabs_core::Failure;
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, Limits};
use easylabs_std::{Batches, SampleData, StdError};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};

/// The split a run trains on.
const TRAIN: &str = "train";

const BYTES_PER_MIB: u64 = 1024 * 1024;
/// A file of examples may take this share of the worker's memory (here a sixteenth): an id
/// of two bytes in the file, a digit and a comma, takes eight bytes in memory, or sixteen
/// while the list of its line grows.
const EXAMPLES_SHARE_OF_MEMORY: u64 = 16;

/// A split, read and ready to be cut into batches for one model.
#[derive(Debug)]
pub(crate) struct SplitData {
    content: Content,
    /// The size of the file.
    bytes: u64,
    /// The number of positions of a sequence.
    length: usize,
}

#[derive(Debug)]
enum Content {
    Text(TextData),
    Examples(SampleData),
}

/// Plain text, byte by byte.
#[derive(Debug)]
pub(crate) struct TextData {
    bytes: Vec<u8>,
}

/// Reads the training split of `dataset` from `project` for a model with the token input
/// `input`, see [`load_split`]. Plain text has to be long enough for one sequence.
pub(crate) fn load_training(
    project: &Path,
    dataset: &DatasetManifest,
    input: &TokenInput,
    limits: &Limits,
) -> Result<SplitData, Failure> {
    let data = load_split(project, dataset, TRAIN, input, limits)?;
    if let Content::Text(text) = &data.content {
        text.check_length(data.length)?;
    }
    Ok(data)
}

/// Reads the split `name` of `dataset` from `project` for a model with the token input
/// `input`.
///
/// Refused is data the model cannot read: plain text if its vocabulary does not hold every
/// byte, examples that are longer than its context or hold an id beyond its vocabulary.
pub(crate) fn load_split(
    project: &Path,
    dataset: &DatasetManifest,
    name: &str,
    input: &TokenInput,
    limits: &Limits,
) -> Result<SplitData, Failure> {
    let Some(split) = dataset.splits.iter().find(|split| split.name == name) else {
        return Err(failure(
            codes::DATA,
            format!("the dataset \"{}\" has no split \"{name}\"", dataset.name),
        ));
    };
    let kind = match dataset.format {
        DatasetFormat::Text => "text",
        DatasetFormat::JsonLines => "examples",
    };
    let (what, again) = if name == TRAIN {
        (format!("the training {kind}"), "start the run again")
    } else {
        (
            format!("the {kind} of the split \"{name}\""),
            "evaluate again",
        )
    };
    let memory = u64::from(limits.worker.memory_mib).saturating_mul(BYTES_PER_MIB);
    let (content, bytes, length) = match dataset.format {
        DatasetFormat::Text => {
            input.check_bytes()?;
            let bytes = read_split(project, split, &what, again, u64::MAX, limits)?;
            let size = bytes.len();
            (Content::Text(TextData { bytes }), size, input.context)
        }
        DatasetFormat::JsonLines => {
            let most = memory / EXAMPLES_SHARE_OF_MEMORY;
            let bytes = read_split(project, split, &what, again, most, limits)?;
            let examples = read_examples(&bytes, input).map_err(|reason| {
                failure(codes::DATA, format!("{what} \"{}\": {reason}", split.file))
            })?;
            let length = examples.positions();
            (Content::Examples(examples), bytes.len(), length)
        }
    };
    Ok(SplitData {
        content,
        bytes: u64::try_from(bytes).unwrap_or(u64::MAX),
        length,
    })
}

/// The examples in `bytes`, which have to fit the token input `input`; otherwise the reason,
/// with the line it was found in.
fn read_examples(bytes: &[u8], input: &TokenInput) -> Result<SampleData, String> {
    let examples = SampleData::from_json_lines(bytes).map_err(|error| {
        format!(
            "{error}. A line of examples is {{\"ids\":[..],\"target\":[..]}}, token ids and \
             the right answer at every position"
        )
    })?;
    if examples.positions() > input.context {
        return Err(format!(
            "every example has {} positions, the model reads at most {} (the context of its \
             token input)",
            examples.positions(),
            input.context
        ));
    }
    for (index, example) in examples.examples().iter().enumerate() {
        if let Some(id) = example.ids.iter().find(|id| **id >= input.vocab) {
            return Err(format!(
                "line {} holds the id {id}, the vocabulary of the model has {} entries, 0 to {}",
                index + 1,
                input.vocab,
                input.vocab - 1
            ));
        }
    }
    Ok(examples)
}

/// Reads the file of `split` from `project`; `what` names it for messages, and `again` says
/// what to do when it changed.
///
/// The file is checked for its path, size and checksum before it is read, read into memory
/// reserved in one piece (a file of more than `most` bytes and memory the cap does not grant
/// are failures, not crashes), and its checksum is computed again over the bytes in memory,
/// so that a file changed between the two reads is noticed.
fn read_split(
    project: &Path,
    split: &DatasetSplit,
    what: &str,
    again: &str,
    most: u64,
    limits: &Limits,
) -> Result<Vec<u8>, Failure> {
    let verified = split
        .open_verified(project, limits)
        .map_err(|error| coded(error.code(), &error))?;
    if verified.size() > most {
        return Err(too_large(what, verified.size(), limits));
    }
    let size =
        usize::try_from(verified.size()).map_err(|_| too_large(what, verified.size(), limits))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| too_large(what, verified.size(), limits))?;
    bytes.resize(size, 0);
    let mut file = verified.into_file();
    let read_failed = |error: std::io::Error| {
        failure(
            codes::IO,
            format!("{what} \"{}\" could not be read: {error}", split.file),
        )
    };
    file.read_exact(&mut bytes).map_err(read_failed)?;
    let mut more = [0_u8; 1];
    let extra = file.read(&mut more).map_err(read_failed)?;
    let sha256: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if extra != 0 || sha256 != split.sha256 {
        return Err(failure(
            codes::DATA,
            format!(
                "{what} \"{}\" changed while it was read; {again}",
                split.file
            ),
        ));
    }
    Ok(bytes)
}

fn too_large(what: &str, bytes: u64, limits: &Limits) -> Failure {
    failure(
        codes::MEMORY,
        format!(
            "{what} has {bytes} bytes, which do not fit into the memory of the \
             worker ({} MiB under the safety profile)",
            limits.worker.memory_mib
        ),
    )
}

impl SplitData {
    /// The size of the file in bytes.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The number of positions of a sequence: the context of the model for plain text, the
    /// length of the examples otherwise.
    pub(crate) fn length(&self) -> usize {
        self.length
    }

    /// The batch of the step that follows `steps_done` steps: `rows` sequences. It depends
    /// on `seed` and `steps_done` alone, so a run that continues from a checkpoint sees the
    /// same batches as a run in one piece.
    pub(crate) fn batch(&self, seed: u64, steps_done: u64, rows: usize) -> Result<Batch, Failure> {
        match &self.content {
            Content::Text(text) => text.batch(seed, steps_done, rows, self.length),
            Content::Examples(examples) => Batches::new(examples, rows, seed)
                .and_then(|batches| batches.batch(steps_done))
                .map_err(|error| no_batch(&error)),
        }
    }

    /// The number of sequences an evaluation takes: the pieces plain text is cut into from
    /// its start, or the examples.
    pub(crate) fn sequences(&self) -> usize {
        match &self.content {
            Content::Text(text) => text.sequences(self.length),
            Content::Examples(examples) => examples.len(),
        }
    }

    /// The sequences `first..first + rows` of those of an evaluation as one batch; there
    /// have to be so many.
    pub(crate) fn sequence_batch(&self, first: usize, rows: usize) -> Result<Batch, Failure> {
        match &self.content {
            Content::Text(text) => text.sequence_batch(first, rows, self.length),
            Content::Examples(examples) => {
                let rows: Vec<usize> = (first..first.saturating_add(rows)).collect();
                examples.batch(&rows).map_err(|error| no_batch(&error))
            }
        }
    }

    /// What the split holds and what a sequence needs, for a split without a single one.
    pub(crate) fn no_sequence(&self) -> String {
        match &self.content {
            Content::Text(_) => format!(
                "has {} bytes; one sequence of the model is {} bytes long and needs the byte \
                 after it as well",
                self.bytes, self.length
            ),
            Content::Examples(_) => "has no examples".to_owned(),
        }
    }
}

/// The failure for a batch that cannot be made from examples.
fn no_batch(error: &StdError) -> Failure {
    coded(error.code(), error)
}

impl TextData {
    /// Checks that sequences of `length` bytes, each with the byte that follows, can be cut
    /// from the text.
    pub(crate) fn check_length(&self, length: usize) -> Result<(), Failure> {
        if self.bytes.len() > length {
            Ok(())
        } else {
            Err(failure(
                codes::DATA,
                format!(
                    "the training text has {} bytes; a sequence of the model needs {} bytes \
                     and the byte after it",
                    self.bytes.len(),
                    length
                ),
            ))
        }
    }

    /// The batch of the step that follows `steps_done` steps: `rows` sequences of `length`
    /// bytes, each from an offset drawn with the generator of `seed` for this step, and per
    /// position the byte that follows as the target.
    ///
    /// The batch depends on nothing else, so a run that continues from a checkpoint sees
    /// the same batches as a run in one piece.
    pub(crate) fn batch(
        &self,
        seed: u64,
        steps_done: u64,
        rows: usize,
        length: usize,
    ) -> Result<Batch, Failure> {
        self.check_length(length)?;
        let offsets = u64::try_from(self.bytes.len() - length).unwrap_or(u64::MAX);
        let mut generator = Generator::for_name(seed, &format!("data/{steps_done}"));
        let starts =
            (0..rows).map(|_| usize::try_from(generator.next_u64() % offsets).unwrap_or(0));
        self.windows(starts, rows, length)
    }

    /// The number of sequences an evaluation cuts from the text: from its start, pieces of
    /// `length + 1` bytes, a sequence and the byte that follows it, as in training.
    pub(crate) fn sequences(&self, length: usize) -> usize {
        length
            .checked_add(1)
            .map_or(0, |piece| self.bytes.len() / piece)
    }

    /// The sequences `first..first + rows` of the cut of [`TextData::sequences`] as one
    /// batch; they have to lie within the text.
    pub(crate) fn sequence_batch(
        &self,
        first: usize,
        rows: usize,
        length: usize,
    ) -> Result<Batch, Failure> {
        let beyond = first
            .checked_add(rows)
            .is_none_or(|end| end > self.sequences(length));
        if beyond {
            return Err(failure(
                codes::EVALUATION,
                format!(
                    "the sequences {first} to {} lie beyond the {} sequences of the text",
                    first.saturating_add(rows),
                    self.sequences(length)
                ),
            ));
        }
        let piece = length + 1;
        self.windows(
            (first..first + rows).map(|index| index * piece),
            rows,
            length,
        )
    }

    /// A batch of the `rows` windows that start at `starts`: `length` bytes each, and per
    /// position the byte that follows as the target. Every window has to lie in the text.
    fn windows(
        &self,
        starts: impl Iterator<Item = usize>,
        rows: usize,
        length: usize,
    ) -> Result<Batch, Failure> {
        let count = rows
            .checked_mul(length)
            .ok_or_else(|| batch_too_large(rows, length))?;
        let mut ids = Vec::new();
        let mut targets = Vec::new();
        ids.try_reserve_exact(count)
            .and_then(|()| targets.try_reserve_exact(count))
            .map_err(|_| batch_too_large(rows, length))?;
        for offset in starts {
            let window = &self.bytes[offset..=offset + length];
            ids.extend(window[..length].iter().map(|byte| i64::from(*byte)));
            targets.extend(window[1..].iter().map(|byte| i64::from(*byte)));
        }
        let tensor = |values: Vec<i64>| {
            HostTensor::i64(vec![rows, length], values).map_err(|error| coded(error.code(), &error))
        };
        Ok(Batch::from([
            (IDS.to_owned(), tensor(ids)?),
            (TARGET.to_owned(), tensor(targets)?),
        ]))
    }
}

fn batch_too_large(rows: usize, length: usize) -> Failure {
    failure(
        codes::MEMORY,
        format!("a batch of {rows} sequences of {length} bytes does not fit into memory"),
    )
}

#[cfg(test)]
mod tests {
    use super::{TextData, read_examples};
    use crate::graph_input::TokenInput;
    use easylabs_api::{HostValues, TARGET};
    use easylabs_ir::NodeId;
    use easylabs_std::Batches;

    fn values(batch: &easylabs_api::Batch, field: &str) -> Vec<i64> {
        match batch[field].values() {
            HostValues::I64(values) => values.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_batch_depends_only_on_seed_and_step_and_targets_follow_the_ids() {
        let data = TextData {
            bytes: (0..=200).collect(),
        };
        let first = data.batch(7, 3, 4, 5).unwrap();
        let again = data.batch(7, 3, 4, 5).unwrap();
        assert_eq!(first, again);
        assert_ne!(
            values(&first, "ids"),
            values(&data.batch(7, 4, 4, 5).unwrap(), "ids")
        );
        let ids = values(&first, "ids");
        let targets = values(&first, TARGET);
        assert_eq!(ids.len(), 20);
        for (id, target) in ids.iter().zip(&targets) {
            assert_eq!(*target, id + 1);
        }
    }

    #[test]
    fn an_evaluation_cuts_the_text_from_its_start_into_sequences_and_the_byte_after_each() {
        let data = TextData {
            bytes: (0..=20).collect(),
        };
        // 21 bytes in pieces of 4 + 1: five sequences, the last byte left over.
        assert_eq!(data.sequences(4), 4);
        assert_eq!(data.sequences(3), 5);
        let batch = data.sequence_batch(1, 2, 4).unwrap();
        assert_eq!(values(&batch, "ids"), [5, 6, 7, 8, 10, 11, 12, 13]);
        assert_eq!(values(&batch, TARGET), [6, 7, 8, 9, 11, 12, 13, 14]);
        assert_eq!(
            data.sequence_batch(3, 2, 4).unwrap_err().code,
            crate::codes::EVALUATION
        );
        assert!(data.sequence_batch(usize::MAX, 2, 4).is_err());
        assert_eq!(data.sequences(usize::MAX), 0);
    }

    #[test]
    fn a_text_shorter_than_a_sequence_is_refused() {
        let data = TextData {
            bytes: vec![1, 2, 3],
        };
        assert_eq!(data.batch(1, 0, 1, 3).unwrap_err().code, crate::codes::DATA);
        assert!(data.batch(1, 0, 1, 2).is_ok());
    }

    fn input(vocab: i64, context: usize) -> TokenInput {
        TokenInput {
            node: NodeId::new("ids"),
            vocab,
            context,
        }
    }

    const EXAMPLES: &[u8] = b"{\"ids\":[0,1],\"target\":[1,2]}\n\
        {\"ids\":[2,3],\"target\":[3,0]}\n";

    #[test]
    fn examples_are_read_for_the_model_they_fit() {
        let examples = read_examples(EXAMPLES, &input(4, 2)).unwrap();
        assert_eq!((examples.len(), examples.positions()), (2, 2));
        // A model that reads longer sequences or knows more tokens reads them, too.
        assert!(read_examples(EXAMPLES, &input(66, 16)).is_ok());
    }

    #[test]
    fn examples_that_do_not_fit_the_model_are_refused_with_the_reason() {
        let refused = |bytes: &[u8], vocab, context| {
            read_examples(bytes, &input(vocab, context)).unwrap_err()
        };
        let beyond = refused(EXAMPLES, 3, 2);
        assert!(beyond.contains("line 2"), "{beyond}");
        assert!(beyond.contains("the id 3"), "{beyond}");
        let long = refused(EXAMPLES, 4, 1);
        assert!(long.contains("2 positions"), "{long}");
        let other = refused(b"{\"text\":\"a story\"}\n", 4, 2);
        assert!(other.contains("line 1"), "{other}");
        assert!(other.contains("\"ids\""), "{other}");
        assert!(refused(b"", 4, 2).contains("no example"));
    }

    #[test]
    fn the_batches_of_examples_are_those_the_templates_are_checked_with() {
        let examples = read_examples(EXAMPLES, &input(4, 2)).unwrap();
        let data = super::SplitData {
            length: examples.positions(),
            bytes: EXAMPLES.len() as u64,
            content: super::Content::Examples(examples.clone()),
        };
        let expected = Batches::new(&examples, 3, 17).unwrap();
        for step in [0, 1, 5] {
            assert_eq!(
                data.batch(17, step, 3).unwrap(),
                expected.batch(step).unwrap()
            );
        }
        // An evaluation takes the examples in the order of the file.
        assert_eq!(data.sequences(), 2);
        let batch = data.sequence_batch(0, 2).unwrap();
        assert_eq!(values(&batch, "ids"), [0, 1, 2, 3]);
        assert_eq!(values(&batch, TARGET), [1, 2, 3, 0]);
        assert_eq!(data.sequence_batch(1, 2).unwrap_err().code, "EL-STD-008");
    }
}
