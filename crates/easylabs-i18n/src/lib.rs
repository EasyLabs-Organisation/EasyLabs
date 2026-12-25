//! Every text a person reads in EasyLabs, in English and German, in one place.
//!
//! The window and the command line get their texts from here and write none of their own.
//! The texts live in two data files, `locales/en.toml` and `locales/de.toml`, which anyone
//! can read and change without knowing Rust. They are embedded when the crate is built, and
//! checked when they are loaded: both languages must have the same entries, and every entry
//! the same placeholders.
//!
//! ```
//! use easylabs_i18n::{Language, Translator};
//!
//! # fn main() -> Result<(), easylabs_i18n::I18nError> {
//! let german = Translator::builtin(Language::De)?;
//! assert_eq!(german.text("area.train"), "Trainieren");
//! assert_eq!(german.plural("steps", 2, &[]), "2 Schritte");
//!
//! let explanation = german.explain("EL-IR-108", &[("node", "hidden_1")]);
//! assert!(explanation.what.contains("hidden_1"));
//! # Ok(())
//! # }
//! ```
//!
//! # Kinds of text
//!
//! - **Plain texts** (`area.start`, `action.save`) with named placeholders:
//!   [`Translator::text`], [`Translator::format`].
//! - **Plural texts** (`steps`: "1 step", "2 steps"): [`Translator::plural`].
//! - **Explanations of error codes**, each in three parts (what happened, why, what to do),
//!   written for people who have never programmed: [`Translator::explain`]. Where a reason or
//!   a way out exists on one system only, the others have words of their own ([`System`]).
//!
//! # Gaps
//!
//! A missing key or value never crashes the program. The functions return a visible marker
//! (`[missing: node]`) so that the gap shows on screen. For tests and tools, the functions
//! starting with `try_` return an [`I18nError`] instead.
//!
//! # Adding an error code
//!
//! Every error code of the crates of the workspace has an explanation in both files under
//! `[error.<code>]`. A test of this crate reads the sources of the crates listed in
//! `tests/common/mod.rs` and fails with the name of any code that has none. A new
//! crate with codes of its own is added to that list, and its explanations to the two
//! files.

mod catalog;
mod error;
mod explanation;
mod language;
pub mod number;
mod plural;
mod pseudo;
mod system;
mod template;
mod texts;
mod translator;

pub use error::I18nError;
pub use explanation::Explanation;
pub use language::{LANGUAGES, Language, language_tag};
pub use pseudo::pseudo;
pub use system::System;
pub use texts::Texts;
pub use translator::Translator;
