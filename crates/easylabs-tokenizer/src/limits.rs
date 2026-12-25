//! The bounds a caller sets.

use serde::{Deserialize, Serialize};

/// The bounds on what a tokenizer may be asked to hold, read or train on.
///
/// There are no built-in values, no `Default` and no "no bound" value: the caller decides,
/// normally from the safety profile in effect for the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenizerLimits {
    /// The most text, in bytes, that is trained on or encoded in one piece.
    pub max_text_bytes: usize,
    /// The most tokens in a vocabulary: 256 bytes, the special tokens and the merges.
    pub max_vocab_size: usize,
    /// The most bytes one token may stand for. Merged tokens grow with every merge; this
    /// bounds one token, in training and when a file is loaded. The whole vocabulary is
    /// bounded by `max_vocabulary_bytes`.
    pub max_token_bytes: usize,
    /// The most bytes all tokens together may stand for: the 256 byte tokens and every
    /// merged token. This bounds the memory a vocabulary takes, in training and when a file
    /// is loaded; a file of a few hundred bytes can otherwise describe tokens of terabytes.
    /// Every bound is the caller's; `usize::MAX` here means a file from elsewhere can make
    /// the program run out of memory, so set a value the machine can hold for such files.
    pub max_vocabulary_bytes: usize,
    /// The most bytes in the name of one special token.
    pub max_special_name_bytes: usize,
    /// The most bytes in a tokenizer file, when it is read and when it is written.
    pub max_file_bytes: u64,
}
