//! Why a run on preference pairs could not start, take a step or be evaluated.

use easylabs_api::{BlockError, EngineError};

/// Why a session could not start a run on preference pairs (DPO), or refused pairs, a
/// reference or a step of such a run. The session is left as it was.
///
/// The interface reports a request that does not fit the session as
/// [`EngineError::Parameters`] or [`EngineError::Unsupported`], pairs or a reference that
/// cannot be used as [`EngineError::Batch`], and scores of the model that are not finite as
/// [`EngineError::Block`]; the message ends with the code of this error in parentheses.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PreferenceError {
    /// `beta` is not a finite number above 0, or none as a 32-bit number.
    #[error(
        "beta is {beta}; it has to be a finite number above 0 that a 32-bit number can hold, \
         for example 0.1"
    )]
    Beta {
        /// The value that was given.
        beta: f64,
    },
    /// The graph is not a language model that pairs can be scored with.
    #[error("the model cannot score preference pairs: {reason}")]
    NotALanguageModel {
        /// What does not fit, as the rest of the sentence.
        reason: String,
    },
    /// The session is a run on preference pairs already.
    #[error("the session is a run on preference pairs already; a session starts one once")]
    AlreadyPreferring,
    /// Something only a run on preference pairs does was asked of another session.
    #[error("{action} outside a run on preference pairs; start one first")]
    NotPreferring {
        /// What was asked for.
        action: &'static str,
    },
    /// A plain training step was asked of a run on preference pairs.
    #[error(
        "a plain training step in a run on preference pairs; such a run trains on pairs, \
         one step at a time"
    )]
    PlainStep,
    /// The model was to change after the run on preference pairs started: the reference is
    /// the model as it was then.
    #[error(
        "{action} after the run on preference pairs started; the model it started with is \
         the reference and stays as it is, so this comes before"
    )]
    ModelFixed {
        /// What was asked for.
        action: &'static str,
    },
    /// The reference was asked for after the model had changed.
    #[error(
        "a reference after the first step: it is computed before the first step, from the \
         model the run started with, and this session has taken {steps_done} steps; the \
         reference computed before is kept and handed on"
    )]
    ReferenceAfterStart {
        /// The steps the session has taken.
        steps_done: u64,
    },
    /// No pairs were given.
    #[error("there is no pair; at least one is needed")]
    NoPairs,
    /// A part of a pair holds no token.
    #[error(
        "the {part} of pair {pair} holds no token; every part needs at least one, and the \
         prompt can be a start token"
    )]
    EmptyPart {
        /// The position of the pair, counted from 0.
        pair: usize,
        /// `prompt`, `chosen answer` or `rejected answer`.
        part: &'static str,
    },
    /// Both answers of a pair are the same.
    #[error(
        "both answers of pair {pair} are the same tokens; a pair needs a chosen and a \
         different rejected answer"
    )]
    SameAnswers {
        /// The position of the pair, counted from 0.
        pair: usize,
    },
    /// A token is not part of the vocabulary of the model.
    #[error(
        "the {part} of pair {pair} holds the token {token}; the model knows the tokens 0 to \
         {}",
        .vocabulary.saturating_sub(1)
    )]
    TokenOutside {
        /// The position of the pair, counted from 0.
        pair: usize,
        /// `prompt`, `chosen answer` or `rejected answer`.
        part: &'static str,
        /// The token.
        token: i64,
        /// The number of tokens the model knows.
        vocabulary: usize,
    },
    /// The prompt and an answer together are longer than the model reads.
    #[error(
        "the prompt and the {answer} of pair {pair} hold {tokens} tokens together; the model \
         reads at most {context} at once and scores the one after them, so at most {} fit",
        .context.saturating_add(1)
    )]
    TooLong {
        /// The position of the pair, counted from 0.
        pair: usize,
        /// `chosen answer` or `rejected answer`.
        answer: &'static str,
        /// The tokens of the prompt and the answer.
        tokens: usize,
        /// The longest sequence the model reads.
        context: usize,
    },
    /// The graph reads a fixed number of sequences, and the pairs give another.
    #[error(
        "{pairs} pairs give {} sequences, but the model reads exactly {rows} at once; give {} \
         pairs",
        .pairs.saturating_mul(2),
        .rows / 2
    )]
    PairCount {
        /// The number of pairs.
        pairs: usize,
        /// The number of sequences the graph reads.
        rows: usize,
    },
    /// A reference does not belong to the model the run started with, or not to the pairs.
    #[error("the reference does not belong to these pairs and this run: {reason}")]
    OtherReference {
        /// What differs, as the rest of the sentence.
        reason: String,
    },
    /// The model gives an answer a log-probability that is not finite.
    #[error(
        "the model gives the {answer} of pair {pair} the log-probability {value}, which is not \
         a finite number"
    )]
    NotFinite {
        /// The position of the pair, counted from 0.
        pair: usize,
        /// `chosen answer` or `rejected answer`.
        answer: &'static str,
        /// The value.
        value: f32,
    },
    /// More pairs than the safety profile allows rows in one computation: every pair is two
    /// rows of token ids, the chosen and the rejected answer.
    #[error(
        "{pairs} pairs are {} rows of token ids, two per pair, and the safety profile allows \
         {limit} rows at once; give at most {} pairs at once",
        .pairs.saturating_mul(2),
        .limit / 2
    )]
    TooManyPairs {
        /// The number of pairs.
        pairs: usize,
        /// The most rows the safety profile allows at once.
        limit: u32,
    },
    /// The reference was asked for from a model that is no longer the one the run started
    /// with, though no step was taken: a checkpoint with other numbers was loaded.
    #[error(
        "a reference from a model that is no longer the one the run started with: its numbers \
         changed without a step, as a checkpoint was loaded; the reference is computed from \
         the model the run started with only, so compute it before loading a checkpoint or \
         read the one saved at the start"
    )]
    ChangedModel,
}

impl PreferenceError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Beta { .. } => "EL-ENGINE-501",
            Self::NotALanguageModel { .. } => "EL-ENGINE-502",
            Self::AlreadyPreferring => "EL-ENGINE-503",
            Self::NotPreferring { .. } => "EL-ENGINE-504",
            Self::PlainStep => "EL-ENGINE-505",
            Self::ModelFixed { .. } => "EL-ENGINE-506",
            Self::ReferenceAfterStart { .. } => "EL-ENGINE-507",
            Self::NoPairs => "EL-ENGINE-508",
            Self::EmptyPart { .. } => "EL-ENGINE-509",
            Self::SameAnswers { .. } => "EL-ENGINE-510",
            Self::TokenOutside { .. } => "EL-ENGINE-511",
            Self::TooLong { .. } => "EL-ENGINE-512",
            Self::PairCount { .. } => "EL-ENGINE-513",
            Self::OtherReference { .. } => "EL-ENGINE-514",
            Self::NotFinite { .. } => "EL-ENGINE-515",
            Self::TooManyPairs { .. } => "EL-ENGINE-516",
            Self::ChangedModel => "EL-ENGINE-517",
        }
    }

    /// The error of the interface, with this code at the end of the message.
    pub(crate) fn refused(&self) -> EngineError {
        let message = format!("{self} ({})", self.code());
        match self {
            Self::Beta { .. }
            | Self::NotALanguageModel { .. }
            | Self::AlreadyPreferring
            | Self::ModelFixed { .. } => EngineError::Parameters {
                reason: message,
                cause: Some(self.code()),
            },
            Self::NotPreferring { .. }
            | Self::PlainStep
            | Self::ReferenceAfterStart { .. }
            | Self::ChangedModel => EngineError::Unsupported { what: message },
            Self::NoPairs
            | Self::EmptyPart { .. }
            | Self::SameAnswers { .. }
            | Self::TokenOutside { .. }
            | Self::TooLong { .. }
            | Self::PairCount { .. }
            | Self::TooManyPairs { .. }
            | Self::OtherReference { .. } => EngineError::Batch {
                field: "preference pairs".to_owned(),
                reason: format!("cannot be used: {message}"),
            },
            Self::NotFinite { .. } => EngineError::Block {
                place: "the scores of the preference pairs".to_owned(),
                source: BlockError::Invalid { reason: message },
            },
        }
    }
}
