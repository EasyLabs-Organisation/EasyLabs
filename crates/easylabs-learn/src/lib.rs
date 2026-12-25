//! Lessons and the glossary for people new to EasyLabs.
//!
//! This crate holds data and rules, no window: it reads lessons and the glossary, checks
//! them, keeps the progress of a person, and answers the questions the window asks. The
//! window shows what it gets from here.
//!
//! ```
//! use easylabs_learn::{Catalog, Language, Progress};
//!
//! # fn main() -> Result<(), easylabs_learn::LearnError> {
//! let catalog = Catalog::builtin()?;
//! let progress = Progress::new();
//! let next = catalog.next_lesson(&progress).expect("a first lesson");
//! assert_eq!(next.title.get(Language::De), "Dein erstes Modell trainieren");
//!
//! let shape = catalog.term_for_code("EL-API-237", Language::En).expect("an entry");
//! assert_eq!(shape.term, "Shape");
//! # Ok(())
//! # }
//! ```
//!
//! # Files
//!
//! Lessons and the glossary are TOML files with a `schema_version`; unknown fields are
//! refused. Every text is written in English and German, side by side:
//!
//! ```toml
//! [title]
//! en = "Train your first model"
//! de = "Dein erstes Modell trainieren"
//! ```
//!
//! A text without one of the two languages is a load error ([`LearnError::MissingLanguage`]),
//! never a silent fallback. A lesson has an id, a title, a goal, what one needs, what one
//! can do afterwards, the lessons it requires, and steps. A step is one of four kinds:
//!
//! - `explain`: text to read;
//! - `terms`: glossary entries worth reading now;
//! - `task`: something to do in the window, with a [`Condition`] the program can check;
//! - `question`: a question with answers, each with the reason why it is right or wrong.
//!
//! A step can name the place in the window where it happens. [`Lesson::missing_places`]
//! tells the window which of these places it has not built yet, so that it can show the
//! lesson as a preview there; tasks can then be ticked off by hand.
//!
//! The lessons and the glossary that ship with EasyLabs are embedded in this crate
//! ([`Catalog::builtin`]). Own lessons are read from a folder ([`Catalog::load_own`]) as
//! untrusted input, under [`LearnLimits`] the caller chooses.
//!
//! # Checks
//!
//! Reading checks every file on its own; [`Catalog`] checks them as a whole: ids are
//! unique, every reference leads somewhere, prerequisites form no circle, every question
//! has exactly the declared number of right answers. Command names and block ids can only
//! be checked against the registries of the app: [`Catalog::check_commands`],
//! [`Catalog::check_blocks`].
//!
//! # Progress
//!
//! [`Progress`] records which steps are done, by id only, in a file of its own; see there
//! for how it stays valid when a newer version adds or removes steps.

mod builtin;
mod catalog;
mod condition;
mod decode;
mod error;
mod limits;
mod model;
mod named;
mod own;
mod progress;
mod query;
mod raw;
mod read;
mod text;
mod validate;

pub use catalog::{Catalog, OwnReport, Refused, builtin_glossary_source};
pub use condition::{AppState, AskedChecks, Condition, ConditionStatus, Opened};
pub use easylabs_ir::Language;
pub use error::LearnError;
pub use limits::LearnLimits;
pub use model::{
    Answer, Glossary, GlossaryEntry, Grade, Group, Lesson, Origin, Place, Question, Step, StepKind,
};
pub use progress::{LessonStatus, Progress};
pub use query::{Locked, TermView};
pub use read::read_lesson;
pub use text::{Text, fold};

/// The version of the lesson, glossary and progress files this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
