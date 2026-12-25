//! Training on preference pairs (DPO): reading the pairs, the reference they are measured
//! against, the pairs of every step, and what a step and an evaluation report.
//!
//! The pairs of a split are read once, checked against the manifest the run recorded, turned
//! into token ids and kept in the order of the file. The pairs of a step depend on the seed
//! and the number of the step alone, as the sequences of a training text do, so a run that
//! continues from a checkpoint sees the pairs a run in one piece sees.
//!
//! The reference, what the model gave every training pair before the first step, is
//! computed once and written to a file. A run that continues reads that file, whose
//! checksum its log names, and never computes the reference again: after a step the model
//! is no longer the one the run started with.
//!
//! What a run holds is bounded before it is held: a split takes at most a fixed share of the
//! memory of the worker and at most [`MAX_PAIRS`] pairs, and a pair that is longer than the
//! model reads is refused with its line, never cut, because a cut answer is another answer.

use crate::{
    checkpoint::checksum,
    codes,
    failure::{coded, engine_call, failure},
    graph_input::IDS,
};
use easylabs_api::{
    Generator, PortTypes, PreferencePair, PreferenceReference, PreferenceStepReport, Session,
    TARGET,
};
use easylabs_core::Failure;
use easylabs_data::{
    Content, DATA_FOLDER, DataError, DataLimits, DatasetRef, EncodeFailure, Encoder, MediaLimits,
    TextSource, TrainingReader,
};
use easylabs_ir::{
    DType, DatasetFormat, DatasetManifest, Dim, Graph, LeftOver, Limits, TensorType, verify_file,
};
use std::{ops::ControlFlow, path::Path};

/// The share of pairs of a step whose chosen answer the model gives a higher probability.
pub(crate) const CHOSEN_SHARE: &str = "chosen_share";
/// The mean of `log p(chosen) - log p(rejected)` over the pairs of a step.
pub(crate) const MEAN_MARGIN: &str = "mean_margin";
/// The share of pairs of a step that moved towards the chosen answer since the start.
pub(crate) const REFERENCE_SHARE: &str = "reference_share";
/// The mean distance the pairs of a step moved from the reference, times `beta`.
pub(crate) const REFERENCE_MARGIN: &str = "reference_margin";
/// [`CHOSEN_SHARE`] over the pairs that were held out.
pub(crate) const HELD_OUT_CHOSEN_SHARE: &str = "held_out_chosen_share";
/// [`MEAN_MARGIN`] over the pairs that were held out.
pub(crate) const HELD_OUT_MEAN_MARGIN: &str = "held_out_mean_margin";

const BYTES_PER_MIB: u64 = 1024 * 1024;
/// One split of pairs, with the reference of its pairs, may take this share of the memory
/// of the worker (here an eighth); the rest is for the model and its steps.
const SHARE_OF_MEMORY: u64 = 8;
/// The longest line of a file of pairs may take this share of what the split may take: the
/// line and its JSON value are held at once, several times its length.
const LINE_SHARE: u64 = 16;
/// What the reference takes per pair at its peak, while it is written: its checksum in
/// memory twice, in the header of the file twice, and the values.
const REFERENCE_BYTES_PER_PAIR: u64 = 512;
/// What a token takes at the peak: a list that grows holds the old and the new buffer, the
/// new one filled to just over half.
const BYTES_PER_TOKEN: u64 = 3 * size_of::<u32>() as u64;
/// What a pair takes besides its tokens: what the reader keeps, its place in the list,
/// which grows the same way, and its reference.
const BYTES_PER_PAIR: u64 =
    DataLimits::READER_BYTES_PER_ENTRY + 3 * size_of::<Place>() as u64 + REFERENCE_BYTES_PER_PAIR;
/// The most pairs of a split. The reference file names the checksum of every pair in its
/// header, 69 bytes each, and a header holds at most 100 million bytes: with more pairs the
/// file could not be read back, and the run not be continued.
const MAX_PAIRS: u64 = 1_400_000;
/// The block of a graph that shares positions out among experts.
const ROUTER: &str = "std.moe_router";
/// The name of the file of the reference.
pub(crate) const REFERENCE_FILE: &str = "preference-reference.safetensors";

/// Why a step on pairs ended before its result.
#[derive(Debug)]
pub(crate) enum Halt {
    /// It was asked to stop. Nothing was written.
    Cancelled,
    /// It failed.
    Failed(Failure),
}

impl From<Failure> for Halt {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl From<DataError> for Halt {
    fn from(error: DataError) -> Self {
        match error {
            DataError::Cancelled => Self::Cancelled,
            other => Self::Failed(coded(other.code(), &other)),
        }
    }
}

/// Called again and again while a long computation runs, so that the caller can report that
/// it is alive; [`ControlFlow::Break`] stops the computation with [`Halt::Cancelled`].
pub(crate) type Alive<'a> = dyn FnMut() -> ControlFlow<()> + 'a;

fn go_on(alive: &mut Alive<'_>) -> Result<(), Halt> {
    match alive() {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(Halt::Cancelled),
    }
}

/// Turns text into the token ids of a model that reads bytes: every byte is its own id.
pub(crate) struct ByteEncoder;

impl Encoder for ByteEncoder {
    fn encode(&mut self, text: &str) -> Result<Vec<u32>, EncodeFailure> {
        Ok(text.bytes().map(u32::from).collect())
    }
}

/// How the texts of a pair become token ids, and what the model can read.
///
/// The three texts are encoded one by one, as they are, without a chat template.
pub(crate) struct TokenRules<'a> {
    /// Turns one text into ids.
    pub(crate) encoder: &'a mut dyn Encoder,
    /// The token put in front of every prompt, if the tokenizer of the model has one.
    pub(crate) start: Option<u32>,
    /// The number of tokens the model knows.
    pub(crate) vocabulary: usize,
    /// The longest sequence the model reads.
    pub(crate) context: usize,
}

/// Where the pairs of a run come from.
pub(crate) struct PairSource<'a> {
    /// The project folder.
    pub(crate) project: &'a Path,
    /// The manifest of the dataset as the run recorded it.
    pub(crate) dataset: &'a DatasetManifest,
    /// The split to read.
    pub(crate) split: &'a str,
    /// The limits of the run.
    pub(crate) limits: &'a Limits,
}

/// Where the tokens of a pair lie in the list of all tokens: prompt, chosen and rejected
/// answer one after the other.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// The line of the pair in its file, from 1.
    line: u64,
    start: usize,
    prompt: usize,
    chosen: usize,
    rejected: usize,
}

/// The pairs of a split as token ids, in the order of the file.
#[derive(Debug)]
pub(crate) struct PairData {
    tokens: Vec<u32>,
    places: Vec<Place>,
}

impl PairData {
    /// The number of pairs, at least one.
    pub(crate) fn len(&self) -> usize {
        self.places.len()
    }

    /// The longest text the model reads of a pair, in tokens: a prompt and an answer without
    /// its last token, which is only compared with.
    pub(crate) fn longest(&self) -> usize {
        self.places
            .iter()
            .map(|place| (place.prompt + place.chosen.max(place.rejected)).saturating_sub(1))
            .max()
            .unwrap_or(0)
    }

    /// The pairs at `positions`, in that order; a position past the end is left out.
    fn pairs(&self, positions: &[usize]) -> Vec<PreferencePair> {
        positions
            .iter()
            .filter_map(|position| self.places.get(*position))
            .map(|place| self.pair(place))
            .collect()
    }

    fn pair(&self, place: &Place) -> PreferencePair {
        let mut rest = self.tokens[place.start..].iter().copied().map(i64::from);
        let mut part = |length: usize| rest.by_ref().take(length).collect();
        PreferencePair {
            prompt: part(place.prompt),
            chosen: part(place.chosen),
            rejected: part(place.rejected),
        }
    }
}

/// The most bytes one split of pairs may take under `limits`.
fn memory_share(limits: &Limits) -> u64 {
    u64::from(limits.worker.memory_mib).saturating_mul(BYTES_PER_MIB) / SHARE_OF_MEMORY
}

/// The limits a file of pairs is read under: no more pairs and no longer lines than fit
/// into the share of the memory.
fn data_limits(limits: &Limits) -> DataLimits {
    let share = memory_share(limits);
    DataLimits {
        project: *limits,
        max_file_bytes: limits.files.max_streamed_bytes,
        max_line_bytes: limits.files.max_file_bytes.min(share / LINE_SHARE).max(1),
        max_entries: (share / BYTES_PER_PAIR).clamp(1, MAX_PAIRS),
        max_listed: 1,
        // Pairs are text; nothing of a media dataset is read.
        media: MediaLimits {
            max_files: 1,
            max_file_bytes: 1,
            max_total_bytes: 1,
            max_name_bytes: 1,
            max_label_bytes: 1,
            max_depth: 1,
            max_source_entries: 1,
        },
    }
}

/// Reads the pairs of `source` and turns them into token ids with `rules`.
///
/// The file is read through the reader of the datasets, which checks it against its
/// manifest and every line for a whole pair; that manifest has to state the file the run
/// recorded.
pub(crate) fn load_pairs(
    source: &PairSource<'_>,
    rules: &mut TokenRules<'_>,
    alive: &mut Alive<'_>,
) -> Result<PairData, Halt> {
    let name = &source.dataset.name;
    let refused = |reason: String| Halt::Failed(failure(codes::PREFERENCE_DATA, reason));
    if source.dataset.format != DatasetFormat::JsonLines {
        return Err(refused(format!(
            "the dataset \"{name}\" is text and holds no preference pairs; a run on pairs \
             needs a JSON Lines file with the fields prompt, chosen and rejected"
        )));
    }
    let Some(split) = source
        .dataset
        .splits
        .iter()
        .find(|split| split.name == source.split)
    else {
        return Err(refused(format!(
            "the dataset \"{name}\" has no split \"{}\"",
            source.split
        )));
    };
    let limits = data_limits(source.limits);
    let dataset = DatasetRef {
        project: source.project,
        name,
    };
    // The seed orders what the reader hands out; the pairs are put back into the order of
    // the file below, so it does not matter which one it is.
    let mut reader = TrainingReader::open(
        &dataset,
        source.split,
        &Content::Preferences,
        0,
        &limits,
        &mut |_| alive(),
    )?;
    if reader.state().sha256 != split.sha256 {
        return Err(refused(format!(
            "the split \"{}\" in {DATA_FOLDER}/{name}.json is not the one the run recorded; the \
             dataset was replaced",
            source.split
        )));
    }
    let mut data = PairData {
        tokens: Vec::new(),
        places: Vec::new(),
    };
    for _ in 0..reader.entries() {
        go_on(alive)?;
        let entry = reader.next_entry()?;
        let mut part =
            |field: &str| entry.encode(&TextSource::Field(field.to_owned()), &mut *rules.encoder);
        let parts = [part("prompt")?, part("chosen")?, part("rejected")?];
        let place = check_pair(entry.line, &parts, rules, data.tokens.len()).map_err(|reason| {
            refused(format!("\"{}\", line {}: {reason}", split.file, entry.line))
        })?;
        let tokens = data.tokens.len() + place.prompt + place.chosen + place.rejected;
        let held = as_u64(data.places.len() + 1)
            .saturating_mul(BYTES_PER_PAIR)
            .saturating_add(as_u64(tokens).saturating_mul(BYTES_PER_TOKEN));
        let too_large = || {
            failure(
                codes::MEMORY,
                format!(
                    "the pairs of \"{}\" need more than {} MiB, the part of the memory of the \
                     worker ({} MiB under the safety profile) that a split of pairs may take",
                    split.file,
                    memory_share(source.limits) / BYTES_PER_MIB,
                    source.limits.worker.memory_mib
                ),
            )
        };
        if held > memory_share(source.limits) {
            return Err(too_large().into());
        }
        data.tokens
            .try_reserve(tokens - data.tokens.len())
            .and_then(|()| data.places.try_reserve(1))
            .map_err(|_| too_large())?;
        data.tokens.extend(rules.start);
        parts.iter().for_each(|part| data.tokens.extend(part));
        data.places.push(place);
    }
    if data.places.is_empty() {
        return Err(refused(format!("\"{}\" holds no pairs", split.file)));
    }
    data.places.sort_unstable_by_key(|place| place.line);
    Ok(data)
}

/// Checks the token ids `[prompt, chosen, rejected]` of the pair on `line` against what the
/// model reads, and gives the place they take from `start` on; or what is wrong with them,
/// as the rest of a sentence.
fn check_pair(
    line: u64,
    parts: &[Vec<u32>; 3],
    rules: &TokenRules<'_>,
    start: usize,
) -> Result<Place, String> {
    let [prompt, chosen, rejected] = parts;
    let known = |token: &u32| usize::try_from(*token).is_ok_and(|token| token < rules.vocabulary);
    if let Some(token) = rules
        .start
        .iter()
        .chain(parts.iter().flatten())
        .find(|token| !known(token))
    {
        return Err(format!(
            "the token {token} is not among the {} tokens of the model",
            rules.vocabulary
        ));
    }
    let prompt = prompt.len() + usize::from(rules.start.is_some());
    if prompt == 0 || chosen.is_empty() || rejected.is_empty() {
        return Err("the prompt or an answer has no token".to_owned());
    }
    if chosen == rejected {
        return Err("the two answers are the same tokens, so neither is preferred".to_owned());
    }
    // The last token is only compared with, never read.
    let most = rules.context.saturating_add(1);
    for (answer, tokens) in [("chosen", chosen), ("rejected", rejected)] {
        let total = prompt + tokens.len();
        if total > most {
            return Err(format!(
                "the prompt and the {answer} answer have {total} tokens together, the model \
                 takes at most {most}; shorten the pair or leave it out"
            ));
        }
    }
    Ok(Place {
        line,
        start,
        prompt,
        chosen: chosen.len(),
        rejected: rejected.len(),
    })
}

fn as_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The fields of a batch of a run on pairs. The number of rows and their length are open:
/// the pairs of a step are as long as its longest one, and the last group of pairs a
/// reference is computed for may be smaller than a step.
pub(crate) fn preference_batch() -> PortTypes {
    let tokens = || TensorType {
        dtype: DType::I64,
        shape: vec![
            Dim::Symbol("rows".to_owned()),
            Dim::Symbol("length".to_owned()),
        ],
    };
    PortTypes::from([(IDS.to_owned(), tokens()), (TARGET.to_owned(), tokens())])
}

/// Refuses a graph with a router among experts: whether the probability of an answer stays
/// apart from the other pairs of a step has not been checked for it, and the reference
/// depends on that.
pub(crate) fn check_graph(graph: &Graph) -> Result<(), Failure> {
    let Some(node) = graph
        .nodes
        .iter()
        .find(|node| node.block.as_str() == ROUTER)
    else {
        return Ok(());
    };
    let mut refused = failure(
        codes::PREFERENCE_GRAPH,
        format!(
            "node \"{}\": training on preference pairs is not offered for a model with the \
             block {ROUTER}",
            node.id
        ),
    );
    refused.node = Some(node.id.clone());
    Err(refused)
}

/// Where the reference of a run comes from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ReferenceSource<'a> {
    /// The run starts: it is computed and written to this new file.
    Compute(&'a Path),
    /// The run continues: it is read from this file, whose checksum the log names.
    Saved {
        /// The file.
        file: &'a Path,
        /// Its SHA-256 checksum.
        sha256: &'a str,
    },
}

/// The file a reference was written to.
#[derive(Debug)]
pub(crate) struct SavedReference {
    /// Its SHA-256 checksum.
    pub(crate) sha256: String,
    /// Its size in bytes.
    pub(crate) bytes: u64,
    /// The temporary file of the write, if it could not be removed.
    pub(crate) left_over: Option<LeftOver>,
}

/// The reference of a run.
#[derive(Debug)]
pub(crate) struct Reference {
    /// One entry per training pair, in their order.
    pub(crate) values: PreferenceReference,
    /// The file it was written to; none when it was read from one.
    pub(crate) saved: Option<SavedReference>,
}

/// The reference of all pairs of `data` for `session`, a run on pairs.
///
/// Computed in groups of `batch` pairs, so that no group needs more memory than a step.
/// It is read back from its file before the first step: a run whose reference cannot be
/// read again could not be continued.
pub(crate) fn reference(
    session: &mut dyn Session,
    data: &PairData,
    batch: usize,
    source: ReferenceSource<'_>,
    limits: &Limits,
    alive: &mut Alive<'_>,
) -> Result<Reference, Halt> {
    match source {
        ReferenceSource::Saved { file, sha256 } => Ok(Reference {
            values: read_reference(session, data, file, sha256, limits)?,
            saved: None,
        }),
        ReferenceSource::Compute(file) => {
            let computed = compute_reference(session, data, batch, alive)?;
            let written = engine_call("writing the reference", || {
                session.save_preference_reference(&computed, file)
            })?;
            let sha256 = checksum(file, limits.files.max_streamed_bytes)?;
            let values = read_reference(session, data, file, &sha256, limits)?;
            Ok(Reference {
                values,
                saved: Some(SavedReference {
                    sha256,
                    bytes: written.bytes,
                    left_over: written.left_over,
                }),
            })
        }
    }
}

fn compute_reference(
    session: &mut dyn Session,
    data: &PairData,
    batch: usize,
    alive: &mut Alive<'_>,
) -> Result<PreferenceReference, Halt> {
    let mut whole: Option<PreferenceReference> = None;
    for group in data.places.chunks(batch.max(1)) {
        go_on(alive)?;
        let pairs: Vec<PreferencePair> = group.iter().map(|place| data.pair(place)).collect();
        let part = engine_call("computing the reference", || {
            session.preference_reference(&pairs)
        })?;
        match &mut whole {
            Some(whole) => whole.pairs.extend(part.pairs),
            None => whole = Some(part),
        }
    }
    whole.ok_or_else(|| failure(codes::PREFERENCE_DATA, "there are no pairs to learn from").into())
}

fn read_reference(
    session: &dyn Session,
    data: &PairData,
    file: &Path,
    sha256: &str,
    limits: &Limits,
) -> Result<PreferenceReference, Failure> {
    let verified = verify_file(file, sha256, None, limits.files.max_streamed_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    let reference = engine_call("reading the reference", || {
        session.load_preference_reference(verified)
    })?;
    let same = reference.pairs.len() == data.len()
        && data
            .places
            .iter()
            .zip(&reference.pairs)
            .all(|(place, entry)| data.pair(place).identity() == entry.pair);
    if same {
        Ok(reference)
    } else {
        Err(failure(
            codes::PREFERENCE_DATA,
            "the saved reference belongs to other pairs than the ones the run learns from",
        ))
    }
}

/// The positions of the pairs of the step that follows `steps_done` steps: `batch` of the
/// `pairs` pairs, each drawn on its own with the generator of `seed` for this step.
///
/// They depend on nothing else, so a run that continues from a checkpoint sees the same
/// pairs as a run in one piece.
fn step_positions(seed: u64, steps_done: u64, batch: usize, pairs: usize) -> Vec<usize> {
    let mut generator = Generator::for_name(seed, &format!("preferences/{steps_done}"));
    let pairs = as_u64(pairs).max(1);
    (0..batch)
        .map(|_| usize::try_from(generator.next_u64() % pairs).unwrap_or(0))
        .collect()
}

/// Trains the step that follows `steps_done` steps on `batch` pairs of `data`.
pub(crate) fn step(
    session: &mut dyn Session,
    data: &PairData,
    reference: &PreferenceReference,
    seed: u64,
    steps_done: u64,
    batch: usize,
) -> Result<PreferenceStepReport, Failure> {
    let positions = step_positions(seed, steps_done, batch, data.len());
    let pairs = data.pairs(&positions);
    let reference = reference.select(&positions).ok_or_else(|| {
        failure(
            codes::PREFERENCE_DATA,
            "the reference holds fewer entries than there are pairs",
        )
    })?;
    engine_call("computing a step", || {
        session.train_preferences(&pairs, &reference)
    })
}

/// The measures of a step under their names in the log: how the model judged the pairs of
/// the step before it changed.
pub(crate) fn step_measures(report: &PreferenceStepReport) -> [(&'static str, f64); 4] {
    [
        (CHOSEN_SHARE, report.measures.preferred),
        (MEAN_MARGIN, report.measures.mean_margin),
        (REFERENCE_SHARE, report.reward.accuracy),
        (REFERENCE_MARGIN, report.reward.mean_margin),
    ]
}

/// How a model judges all pairs of a split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Judgement {
    /// The number of pairs.
    pub(crate) pairs: u64,
    /// The share of pairs, from 0 to 1, whose chosen answer the model gives a higher
    /// probability than the rejected one.
    pub(crate) chosen_share: f64,
    /// The mean of `log p(chosen) - log p(rejected)`.
    pub(crate) mean_margin: f64,
    /// The tokens of all chosen answers.
    pub(crate) chosen_tokens: u64,
    /// The mean of `-log p` over the tokens of the chosen answers: the loss of the model on
    /// them.
    pub(crate) chosen_loss: f64,
}

impl Judgement {
    /// The measures of pairs that were held out, under their names in the log.
    pub(crate) fn held_out_measures(&self) -> [(&'static str, f64); 2] {
        [
            (HELD_OUT_CHOSEN_SHARE, self.chosen_share),
            (HELD_OUT_MEAN_MARGIN, self.mean_margin),
        ]
    }
}

/// How the model judges all pairs of `data` now, in groups of `batch` pairs, without
/// changing it. The sums run over the pairs in the order of the file, so they do not
/// depend on the size of the groups.
pub(crate) fn evaluate(
    session: &mut dyn Session,
    data: &PairData,
    batch: usize,
    alive: &mut Alive<'_>,
) -> Result<Judgement, Halt> {
    let mut preferred = 0_u64;
    let mut margin = 0.0_f64;
    let mut chosen_total = 0.0_f64;
    for group in data.places.chunks(batch.max(1)) {
        go_on(alive)?;
        let pairs: Vec<PreferencePair> = group.iter().map(|place| data.pair(place)).collect();
        let report = engine_call("evaluating preference pairs", || {
            session.eval_preferences(&pairs, None)
        })?;
        for (chosen, rejected) in report.chosen.iter().zip(&report.rejected) {
            preferred += u64::from(chosen > rejected);
            margin += f64::from(*chosen) - f64::from(*rejected);
            chosen_total += f64::from(*chosen);
        }
    }
    let count = data.len() as f64;
    let chosen_tokens: usize = data.places.iter().map(|place| place.chosen).sum();
    Ok(Judgement {
        pairs: as_u64(data.len()),
        chosen_share: preferred as f64 / count,
        mean_margin: margin / count,
        chosen_tokens: as_u64(chosen_tokens),
        chosen_loss: -chosen_total / chosen_tokens as f64,
    })
}

pub(crate) mod run;

#[cfg(test)]
mod tests;
