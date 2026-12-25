//! The errors of this crate.

use easylabs_api::{BlockError, EngineError, OpsError, UseError};
use easylabs_tokenizer::TokenizerError;

/// Why a model could not give the logits for the next position. Each kind has a stable
/// code; an error that wraps another one reports the code of the inner error.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModelError {
    /// The engine behind the model failed. The code is the code of the [`EngineError`].
    #[error(transparent)]
    Engine(#[from] EngineError),
    /// A tensor operation of the model was refused. The code is the code of the
    /// [`OpsError`].
    #[error(transparent)]
    Ops(#[from] OpsError),
    /// The model answered with something that is not one row of logits per position.
    #[error("the answer of the model does not fit: {reason}")]
    Output {
        /// What was expected and what came.
        reason: String,
    },
    /// The model was asked about an empty sequence of tokens.
    #[error("the model needs at least one token to predict the next one")]
    EmptyContext,
    /// The model cannot be built from what it was given.
    #[error("the model cannot be built: {reason}")]
    Invalid {
        /// What is wrong.
        reason: String,
    },
}

impl ModelError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Engine(error) => error.code(),
            Self::Ops(error) => error.code(),
            Self::Output { .. } => "EL-DECODE-301",
            Self::EmptyContext => "EL-DECODE-302",
            Self::Invalid { .. } => "EL-DECODE-303",
        }
    }
}

/// Why sampling, generating or evaluating failed. Each kind has a stable code
/// `EL-DECODE-<NNN>`: 001 to 099 concern the numbers of one choice, 101 to 199 a
/// generation run, 201 to 299 an evaluation, 301 to 399 the model ([`ModelError`]). An error
/// that wraps another one reports the code of the inner error.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DecodeError {
    /// A setting of a sampler is outside its range.
    #[error("the setting \"{name}\" {reason}")]
    Setting {
        /// The name of the setting.
        name: &'static str,
        /// The value and the range, as the rest of the sentence.
        reason: String,
    },
    /// A logit is not a number or is plus infinity. Minus infinity is allowed: it marks a
    /// token that cannot be chosen.
    #[error("the logit of token {id} is {value}; a number or minus infinity is needed")]
    NotANumber {
        /// The token whose logit it is.
        id: usize,
        /// The value.
        value: f32,
    },
    /// Every logit is minus infinity, so no token can be chosen.
    #[error("every logit is minus infinity, so no token can be chosen")]
    NoPossibleToken,
    /// There are no logits at all.
    #[error("there are no logits: the vocabulary is empty")]
    EmptyVocabulary,
    /// The random number for a choice is not a number.
    #[error("the random number for a choice is {value}; a number from 0 up to 1 is needed")]
    RandomNumber {
        /// The value that came.
        value: f32,
    },
    /// The tokens seen so far, which the repetition penalty reads, cannot be used.
    #[error("the history of tokens cannot be used: {reason}")]
    History {
        /// What is wrong.
        reason: String,
    },

    /// The prompt is longer than the caller allows.
    #[error("the prompt has {bytes} bytes, the limit is {limit}")]
    PromptTooLong {
        /// The length of the prompt.
        bytes: usize,
        /// The limit of the caller.
        limit: usize,
    },
    /// The prompt gives no token and no start token was set.
    #[error("the prompt is empty and no start token is set, so there is nothing to continue")]
    EmptyPrompt,
    /// A special token named in the settings does not exist in the tokenizer.
    #[error("the tokenizer has no special token \"{name}\"")]
    UnknownSpecialToken {
        /// The name in the settings.
        name: String,
    },
    /// The model and the tokenizer count a different number of tokens.
    #[error("the model knows {model} tokens, the tokenizer {tokenizer}")]
    VocabularyMismatch {
        /// The vocabulary size of the model.
        model: usize,
        /// The vocabulary size of the tokenizer.
        tokenizer: usize,
    },
    /// The model gave another number of logits than it has tokens.
    #[error("the model gave {found} logits, it has {expected} tokens")]
    LogitsLength {
        /// The vocabulary size.
        expected: usize,
        /// The number of logits that came.
        found: usize,
    },
    /// The sampler gave something that is not one valid token id.
    #[error("the sampler chose {chosen}, which is no token of a vocabulary of {vocabulary}")]
    InvalidChoice {
        /// What the sampler gave, as text.
        chosen: String,
        /// The vocabulary size.
        vocabulary: usize,
    },
    /// A token id is not in the vocabulary.
    #[error("the token id {id} is not in the vocabulary of {vocabulary} tokens")]
    UnknownToken {
        /// The id.
        id: u32,
        /// The vocabulary size.
        vocabulary: usize,
    },
    /// The model reads no token at all.
    #[error("the model has a context length of 0; it needs to read at least one token")]
    ZeroContext,
    /// The tokenizer contradicts its own file or decoding.
    #[error("the tokenizer is not consistent: {reason}")]
    TokenizerMismatch {
        /// What does not agree.
        reason: String,
    },
    /// The vocabulary holds more tokens than can be told apart on the way they travel.
    #[error(
        "the vocabulary has {size} tokens; at most {limit} can be used, because token ids \
         {reason}"
    )]
    VocabularyTooLarge {
        /// The vocabulary size.
        size: usize,
        /// The largest vocabulary that can be used.
        limit: usize,
        /// Why, as the rest of the sentence.
        reason: &'static str,
    },

    /// A text to score gives no position to predict.
    #[error("the text gives no token to predict: it needs at least two tokens, or a start token")]
    NothingToScore,
    /// A comparison was asked for without any variant.
    #[error("a comparison needs at least one variant")]
    NoVariants,
    /// The length of the n-grams of the repetition rate is 0.
    #[error("the n-gram length of the repetition rate is 0; it has to be at least 1")]
    ZeroNgram,

    /// The model failed. The code is the code of the [`ModelError`].
    #[error(transparent)]
    Model(#[from] ModelError),
    /// The sampler failed. The code is the code of the [`BlockError`].
    #[error("the sampler failed: {0}")]
    Sampler(BlockError),
    /// The sampler of the settings cannot be built. The code is the code of the
    /// [`UseError`].
    #[error(transparent)]
    Use(#[from] UseError),
    /// The tokenizer failed. The code is the code of the [`TokenizerError`].
    #[error(transparent)]
    Tokenizer(#[from] TokenizerError),
    /// A tensor operation of the loop was refused. The code is the code of the
    /// [`OpsError`].
    #[error(transparent)]
    Ops(#[from] OpsError),
}

impl DecodeError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Setting { .. } => "EL-DECODE-001",
            Self::NotANumber { .. } => "EL-DECODE-002",
            Self::NoPossibleToken => "EL-DECODE-003",
            Self::EmptyVocabulary => "EL-DECODE-004",
            Self::RandomNumber { .. } => "EL-DECODE-005",
            Self::History { .. } => "EL-DECODE-006",
            Self::PromptTooLong { .. } => "EL-DECODE-101",
            Self::EmptyPrompt => "EL-DECODE-102",
            Self::UnknownSpecialToken { .. } => "EL-DECODE-103",
            Self::VocabularyMismatch { .. } => "EL-DECODE-104",
            Self::LogitsLength { .. } => "EL-DECODE-105",
            Self::InvalidChoice { .. } => "EL-DECODE-106",
            Self::UnknownToken { .. } => "EL-DECODE-107",
            Self::ZeroContext => "EL-DECODE-108",
            Self::TokenizerMismatch { .. } => "EL-DECODE-109",
            Self::VocabularyTooLarge { .. } => "EL-DECODE-110",
            Self::NothingToScore => "EL-DECODE-201",
            Self::NoVariants => "EL-DECODE-202",
            Self::ZeroNgram => "EL-DECODE-203",
            Self::Model(error) => error.code(),
            Self::Sampler(error) => error.code(),
            Self::Use(error) => error.code(),
            Self::Tokenizer(error) => error.code(),
            Self::Ops(error) => error.code(),
        }
    }

    /// The error as a [`BlockError`], for the [`Sampler`](easylabs_api::Sampler) trait. The
    /// message keeps the code of this crate, since a [`BlockError`] has codes of its own.
    pub fn into_block_error(self) -> BlockError {
        match self {
            Self::Sampler(error) => error,
            Self::Ops(error) => BlockError::Ops(error),
            Self::Setting { name, .. } => BlockError::Param {
                param: name.to_owned(),
                reason: self.describe_after_name(),
            },
            other => BlockError::Invalid {
                reason: format!("{other} ({})", other.code()),
            },
        }
    }

    /// The message of a [`DecodeError::Setting`] without its leading name, followed by the
    /// code.
    fn describe_after_name(&self) -> String {
        match self {
            Self::Setting { reason, .. } => format!("{reason} ({})", self.code()),
            other => format!("{other} ({})", other.code()),
        }
    }
}
