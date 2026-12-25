//! Text to token ids and back, for training small language models.
//!
//! Two tokenizers implement the [`Tokenizer`] trait:
//!
//! - [`ByteTokenizer`]: one token per byte. Nothing to train, no text it cannot encode.
//! - [`BpeTokenizer`]: byte-level byte-pair encoding, trained on text up to a target
//!   vocabulary size ([`BpeTokenizer::train`], with a progress callback that can stop it).
//!   The training is deterministic: the same texts and settings give the same tokenizer,
//!   bit for bit. The rules, including how ties are broken, are in the documentation of
//!   [`BpeTokenizer::train`].
//!
//! Token ids are laid out the same way in both: `0..256` are the bytes, then come the
//! [`Specials`] the user chose (a start, an end, a padding token, ...), then the merged
//! tokens. Encoding text never produces a special id, and `decode(encode(text))` gives the
//! text back for every text.
//!
//! A tokenizer is saved as a [`TokenizerFile`] (JSON with `schema_version`) with
//! [`Tokenizer::save`] and loaded with [`AnyTokenizer::load`], which checks the whole file
//! at once; [`Tokenizer::fingerprint`] is the SHA-256 that identifies it. [`TokenWindows`]
//! cuts encoded text into input and target windows for training.
//!
//! [`HfTokenizer`] reads the `tokenizer.json` of a Hugging Face model (byte-level BPE as in
//! SmolLM2 and Qwen3.5) and gives the ids of the library `tokenizers`; [`HfModelFiles`]
//! reads the files next to it and writes chats with the known templates ([`ChatTemplate`]).
//! What it does not implement is refused on loading. Its bounds are an [`HfLimits`].
//!
//! No bound is built in: the sizes of texts, vocabularies, tokens and files are the fields
//! of a [`TokenizerLimits`] that the caller passes. Every error has a stable code
//! `EL-TOK-<NNN>`, see [`TokenizerError::code`].

mod any;
mod bpe;
mod byte;
mod error;
mod file;
mod hf;
mod limits;
mod specials;
mod tokenizer;
mod windows;
mod work;

pub use any::AnyTokenizer;
pub use bpe::{BpeConfig, BpeTokenizer, TrainProgress, TrainStage};
pub use byte::ByteTokenizer;
pub use error::TokenizerError;
pub use file::{TokenizerFile, TokenizerKind};
pub use hf::{
    ChatMessage, ChatOptions, ChatRole, ChatTemplate, HfAddedToken, HfDecodeOptions, HfLimits,
    HfModelFiles, HfTokenizer, HfUnknownBytes, SpecialTokenText, SpecialTokensMap, TokenizerConfig,
};
pub use limits::TokenizerLimits;
pub use specials::{BYTE_TOKEN_COUNT, FIRST_SPECIAL_ID, ID_CAPACITY, Specials};
pub use tokenizer::{DecodeOptions, InvalidUtf8, SpecialDecoding, Tokenizer};
pub use windows::{TokenWindow, TokenWindowIter, TokenWindows};
