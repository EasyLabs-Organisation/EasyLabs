//! What comes with EasyLabs: templates, explanations of the blocks, what a new block starts as,
//! an example formula.
//!
//! Everything here is data that is built into the program, so the app has it without a
//! download. The crate knows no engine; it is written against `easylabs-ir` and
//! `easylabs-api` and is tested with the engine of `easylabs-engine`.
//!
//! # The parts
//!
//! - **Templates.** A [`Template`] is a small project that is ready to train: a model
//!   graph, a recipe, its own sample data, and a title, a description, what one learns and
//!   what to try next, in English and German, at a [`Level`]. [`Library::templates_at`]
//!   lists them by level. [`Template::files`] and [`Template::readme`] are what a project made
//!   from one holds; the core writes them. The first template brings sentences in both
//!   languages, and a project gets those of its own.
//! - **Sample data.** [`SampleData`] reads the examples of a template; [`Batches`] gives
//!   the batch of every step of a run from the seed alone.
//! - **Explanations.** [`Library::block_text`] and [`Library::param_text`] say what a
//!   block or a parameter does, in the language asked for: a sentence for beginners, a
//!   paragraph for the advanced, the formula, the inputs and outputs with their shapes,
//!   usual values and frequent mistakes.
//! - **Starting blocks.** [`starting_block`] gives what a new block of a project starts as: a
//!   short source that passes its acceptance check, with comments in the language asked for.
//! - **Example formula.** [`register_example_formulas`] adds a teaching formula, the cross
//!   entropy of one position written as a formula, [`CROSS_ENTROPY_FORMULA`]. It refuses
//!   a step of more than one position; regular training uses `std.cross_entropy`.
//!
//! ```
//! use easylabs_ir::Language;
//! use easylabs_std::{Level, Library};
//!
//! let library = Library::load()?;
//! let first = library.templates_at(Level::Beginner)[0];
//! assert_eq!(first.id(), "simple-sentences");
//! println!("{}", first.title(Language::De));
//! let linear = library.block_text("std.linear", Language::En).unwrap();
//! println!("{}", linear.beginner);
//! # Ok::<(), easylabs_std::StdError>(())
//! ```
//!
//! # Error codes
//!
//! Every error is a [`StdError`] with a stable code that starts with `EL-STD-`.

#![warn(missing_docs)]

mod catalog;
mod error;
mod explain;
mod formula;
mod library;
mod readme;
mod sample;
mod starting_block;
mod template;
mod text;

pub use error::StdError;
pub use explain::{BlockText, BlockTexts, ParamText, PortText};
pub use formula::{CROSS_ENTROPY_FORMULA, CROSS_ENTROPY_FORMULA_ID, register_example_formulas};
pub use library::Library;
pub use readme::README_FILE;
pub use sample::{Batches, Example, IDS, SampleData, batch_types};
pub use starting_block::{STARTING_KINDS, StartingBlock, starting_block};
pub use template::{Level, Template, TemplateFile, TemplateMeta};
pub use text::Bilingual;
