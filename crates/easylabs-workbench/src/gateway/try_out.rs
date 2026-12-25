//! Trying a trained model out: what the model of a run takes, an input for it, and the
//! pieces of its answer.

use crate::{LocalizedText, RunId};

/// What to try a trained model with.
#[derive(Debug, Clone, PartialEq)]
pub struct TryOutRequest {
    /// The run whose model answers.
    pub run: RunId,
    /// The checkpoint to use, by its [name](TryOutCheckpoint::name); `None` for the latest.
    pub checkpoint: Option<String>,
    /// The input, written as [`TryOutModel::input`] says.
    pub prompt: String,
    /// How the answer is chosen.
    pub settings: TryOutSettings,
}

/// How the tokens of an answer are chosen, and how many there are. An answer with classes
/// uses none of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TryOutSettings {
    /// How evenly the next token is drawn; 0 always takes the most likely one.
    pub temperature: f64,
    /// How many of the most likely tokens are left to draw from; 0 leaves all.
    pub top_k: u64,
    /// The share the most likely tokens left to draw from reach together; 1 leaves all.
    pub top_p: f64,
    /// By how much a token already in view becomes less likely; 1 is off.
    pub penalty: f64,
    /// The number of tokens the answer has, 1 to [`TryOutSettings::MAX_LENGTH`].
    pub length: u32,
    /// The seed of the random numbers; with a temperature of 0 none is drawn.
    pub seed: u64,
}

impl TryOutSettings {
    /// The most tokens one answer may have.
    pub const MAX_LENGTH: u32 = 2_048;
}

impl Default for TryOutSettings {
    /// The most likely token every time, so that the same input gives the same answer; 64
    /// of them.
    fn default() -> Self {
        Self {
            temperature: 0.0,
            top_k: 0,
            top_p: 1.0,
            penalty: 1.0,
            length: 64,
            seed: 0,
        }
    }
}

/// What the model of a run takes as an input and what it answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutModel {
    /// The run.
    pub run: RunId,
    /// The checkpoints of the run, the last one last. Without one there is nothing to try
    /// out yet.
    pub checkpoints: Vec<TryOutCheckpoint>,
    /// How an input is written.
    pub input: TryOutInput,
    /// The most tokens an input may have ([`TryOutInput::tokens`]).
    pub context: usize,
    /// The names of the classes the model tells apart; empty if it answers with tokens, or
    /// if the dataset does not name them.
    pub classes: Vec<LocalizedText>,
    /// Inputs to choose from, out of data the run was not trained on; none if there is no
    /// such data any more.
    pub examples: Vec<TryOutExample>,
}

/// A checkpoint of a run that can be tried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutCheckpoint {
    /// Its name: the file inside the run folder.
    pub name: String,
    /// The number of steps it holds.
    pub step: u64,
}

/// An input to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryOutExample {
    /// The input.
    pub input: String,
    /// The right answer according to the data: the class, or the token that follows; none
    /// for plain text.
    pub answer: Option<LocalizedText>,
}

/// How an input for a model is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TryOutInput {
    /// Any text; the model reads it byte by byte.
    Text,
    /// These characters, one token each.
    Characters {
        /// The characters.
        known: Vec<String>,
    },
    /// These names, with spaces between them.
    Names {
        /// The names.
        known: Vec<String>,
    },
    /// Whole numbers from 0 up to, but not with, `count`, with spaces or commas between
    /// them: the dataset does not say what its token ids stand for.
    Numbers {
        /// The number of ids the model knows.
        count: u32,
    },
}

impl TryOutInput {
    /// How many tokens `input` has, for showing how full it is. Whether the model knows
    /// them is not looked at; the core checks the input.
    pub fn tokens(&self, input: &str) -> usize {
        match self {
            Self::Text => input.len(),
            Self::Characters { .. } => input.chars().count(),
            Self::Names { .. } => input.split_whitespace().count(),
            Self::Numbers { .. } => number_entries(input).count(),
        }
    }
}

/// The entries of an input made of numbers.
pub(crate) fn number_entries(input: &str) -> impl Iterator<Item = &str> {
    input
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|entry| !entry.is_empty())
}

/// A token or a class of an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct TryOutChance {
    /// The token id or the number of the class.
    pub id: u32,
    /// Its name, ready to be shown; an id without a name shows as its number.
    pub name: LocalizedText,
    /// The probability under the model, between 0 and 1.
    pub probability: f64,
}

/// Why an answer ended by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryOutReason {
    /// It has as many tokens as the settings ask for.
    Length,
    /// The model answered with classes; there is nothing after them.
    Answered,
}

/// A piece of the answer to a [`TryOutRequest`]. Pieces arrive in order.
#[derive(Debug, Clone, PartialEq)]
pub enum TryOutOutput {
    /// An earlier revision of the built-in blocks wrote the checkpoint. Some of them compute
    /// differently now, so the answer may differ from the one the model gave then. If it
    /// comes, it comes before the answer.
    EarlierBlocks {
        /// The revision that wrote the checkpoint.
        written: u32,
        /// The revision that computes the answer.
        current: u32,
    },
    /// Which revision of the built-in blocks wrote the checkpoint cannot be told, for example
    /// because a later version of EasyLabs did. So the answer may differ from the one the
    /// model gave then. If it comes, it comes before the answer and instead of
    /// [`EarlierBlocks`](Self::EarlierBlocks).
    UnknownBlocks {
        /// The revision that computes the answer.
        current: u32,
    },
    /// The next token.
    Token {
        /// Its place in the answer, counted from 0.
        index: u32,
        /// The text that became complete with it; the texts of all tokens put together are
        /// the answer. Empty while a character spread over several tokens is not complete.
        text: String,
        /// The token that was chosen.
        chosen: TryOutChance,
        /// The most likely tokens of the position, the likeliest first.
        best: Vec<TryOutChance>,
    },
    /// The classes the model finds for the input: the whole answer.
    Classes {
        /// How many classes the model tells apart; `best` may name fewer.
        count: u32,
        /// The most likely ones, the likeliest first.
        best: Vec<TryOutChance>,
    },
    /// The answer is complete; only the end of the job follows. A job that was cancelled or
    /// failed has no such piece: its end says why.
    End {
        /// Why it ended.
        reason: TryOutReason,
    },
}

#[cfg(test)]
mod tests {
    use super::TryOutInput;

    #[test]
    fn an_input_has_as_many_tokens_as_the_model_reads() {
        let known = || vec!["a".to_owned(), "ä".to_owned()];
        assert_eq!(TryOutInput::Text.tokens("aä"), 3, "plain text counts bytes");
        assert_eq!(TryOutInput::Characters { known: known() }.tokens("aä a"), 4);
        assert_eq!(TryOutInput::Names { known: known() }.tokens("  a ä\n"), 2);
        assert_eq!(TryOutInput::Numbers { count: 9 }.tokens("1, 2 3,,4"), 4);
        assert_eq!(TryOutInput::Numbers { count: 9 }.tokens(" , "), 0);
    }
}
