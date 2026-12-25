//! Turns the messages of the script language into messages for beginners.
//!
//! Rhai names the right line, but sometimes the wrong cause: a missing `)` is reported as
//! a missing `,`, a value of the wrong type as an unknown function. This module knows the
//! functions of the script host and the source, and says what happened and what to do.

mod parse;
mod run;

pub(crate) use parse::parse_error;
pub(crate) use run::run_error;

use crate::ScriptLimits;
use crate::catalog;
use crate::error::Report;
use crate::similar;
use rhai::Position;

/// What an explanation may draw on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sources<'a> {
    /// The source of the script.
    pub source: &'a str,
    /// The functions the script defines, with their number of inputs.
    pub functions: &'a [(String, usize)],
    /// The limits the script runs under.
    pub limits: &'a ScriptLimits,
    /// Whether `reference` of the script runs, whose inputs are lists of plain numbers.
    pub reference: bool,
}

impl Sources<'_> {
    /// A suggestion for a misspelled function name.
    pub(crate) fn similar_function(&self, name: &str) -> Option<String> {
        let candidates = catalog::SCRIPT_FUNCTIONS
            .iter()
            .map(|entry| entry.name)
            .chain(self.functions.iter().map(|(name, _)| name.as_str()))
            .chain(catalog::LANGUAGE_FUNCTIONS.iter().copied());
        similar::closest(name, candidates).map(str::to_owned)
    }

    /// A suggestion for a misspelled variable or field name: a name that occurs elsewhere
    /// in the source, or one of the fields the host fills in.
    pub(crate) fn similar_name(&self, name: &str) -> Option<String> {
        const FIELDS: &[&str] = &[
            "name",
            "group",
            "value",
            "gradient",
            "loss",
            "gradients",
            "dtype",
            "shape",
            "init",
            "bound",
            "deviation",
        ];
        let words = similar::identifiers(self.source);
        let candidates = words
            .iter()
            .copied()
            .filter(|word| !catalog::KEYWORDS.contains(word))
            .chain(FIELDS.iter().copied());
        similar::closest(name, candidates).map(str::to_owned)
    }
}

/// Line and column of a position, counted from 1.
pub(crate) fn place(position: Position) -> (Option<u32>, Option<u32>) {
    let number = |value: Option<usize>| value.and_then(|value| u32::try_from(value).ok());
    (number(position.line()), number(position.position()))
}

/// The hint for a misspelling, if a close name exists.
pub(crate) fn did_you_mean(suggestion: Option<String>, otherwise: &str) -> String {
    match suggestion {
        Some(name) => format!("did you mean `{name}`?"),
        None => otherwise.to_owned(),
    }
}

/// `report` with the values its explanation names: the `name` that is not known and, if there
/// is one, a `similar` name that may be meant.
pub(crate) fn naming_with_similar(report: Report, name: &str, similar: Option<String>) -> Report {
    let report = report.naming("name", name);
    match similar {
        Some(similar) => report.naming("similar", similar),
        None => report,
    }
}
