//! The files of the Hugging Face libraries `tokenizers` and `transformers`: reading a
//! `tokenizer.json` with the files next to it, and encoding as the library `tokenizers`
//! does, without that library.
//!
//! Supported is byte-level BPE as SmolLM2 and Qwen3.5 use it:
//!
//! - normalizer: none or NFC (also as a `Sequence` of NFC);
//! - pre-tokenizer: `Split` with one of three known patterns (GPT-2, Qwen2, Qwen3.5),
//!   `Isolated`, not inverted; `Digits`; and `ByteLevel` as the last step;
//! - model: BPE with merges as lines or pairs, `ignore_merges`, `unk_token`, `fuse_unk` and
//!   `byte_fallback`, without dropout, prefix or suffix; a text with a byte without a token
//!   is refused by default, or the byte is treated as the library treats it if the caller
//!   asks for that (`HfUnknownBytes`);
//! - added tokens with `lstrip`, `rstrip`, `normalized` and `special`;
//! - post-processor: none or `ByteLevel`; decoder: `ByteLevel`;
//! - the chat templates of SmolLM2 and Qwen3.5, known by their text.
//!
//! Everything else is refused when the files are loaded, with an error that names the part
//! (`EL-TOK-202`), so that no id is silently different from the library.

mod added;
mod build;
mod byte_level;
mod chat;
mod components;
mod config;
mod files;
mod json;
mod limits;
mod matcher;
mod merges;
mod model;
mod pattern;
mod read;
mod tokenizer;
mod unicode;

pub use added::HfAddedToken;
pub use chat::{ChatMessage, ChatOptions, ChatRole, ChatTemplate};
pub use config::{SpecialTokensMap, TokenizerConfig};
pub use files::HfModelFiles;
pub use limits::HfLimits;
pub use tokenizer::{HfDecodeOptions, HfTokenizer, HfUnknownBytes, SpecialTokenText};
