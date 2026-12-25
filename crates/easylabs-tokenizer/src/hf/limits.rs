//! The bounds a caller sets for the files of the library `tokenizers`.

use serde::{Deserialize, Serialize};

/// The bounds on what is read from the files of a Hugging Face model and on what a loaded
/// [`crate::HfTokenizer`] is asked to do.
///
/// There are no built-in values, no `Default` and no "no bound" value: the caller decides.
/// Every bound is checked while a file is read, before memory for what it describes is taken.
/// A bound set to the largest value of its type checks nothing: for files from elsewhere,
/// choose values the machine can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HfLimits {
    /// The most bytes in one file: `tokenizer.json`, `tokenizer_config.json`,
    /// `special_tokens_map.json` or `chat_template.jinja`.
    pub max_file_bytes: u64,
    /// The most token ids: the tokens of the model plus the added tokens that are not among
    /// them. Each list of the files that holds tokens is held to it on its own as well.
    pub max_vocab_size: usize,
    /// The most merges of the model.
    pub max_merges: usize,
    /// The most bytes all token texts take together: the vocabulary of the model and the
    /// added tokens.
    pub max_vocabulary_bytes: usize,
    /// The most bytes in the text of one token, also in each half of a merge.
    pub max_token_bytes: usize,
    /// The most JSON values in the descriptions of the pipeline (normalizer, pre-tokenizer,
    /// post-processor, decoder and the other settings), counted over a whole file.
    pub max_components: usize,
    /// The most bytes in one string of those descriptions, such as a split pattern.
    pub max_pattern_bytes: usize,
    /// The most bytes of text encoded in one call.
    pub max_text_bytes: usize,
    /// The most bytes of text one call to decode may give.
    pub max_decoded_bytes: usize,
}
