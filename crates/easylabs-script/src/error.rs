//! What a script host reports when a script cannot be compiled or fails while it runs.
//!
//! Every error carries a [`Report`] written for someone who has never seen the inside of
//! the script host: where it happened, the line of source, what happened and what to do.

use easylabs_api::SourceFault;
use std::{collections::BTreeMap, fmt};

/// A message about a script, in the form an editor shows it next to the source.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// The line in the source, counted from 1, if it is known.
    pub line: Option<u32>,
    /// The column in that line, counted from 1 in characters, if it is known.
    pub column: Option<u32>,
    /// The text of that line of source, without its line break.
    pub source_line: Option<String>,
    /// What happened, as one sentence.
    pub what: String,
    /// What to do about it, as one sentence.
    pub hint: String,
    /// The message of the script language or the tensor operations, unchanged, for people
    /// who want the technical details.
    pub detail: Option<String>,
    /// The values by which the explanation of the error speaks of this case, such as the `name`
    /// of a function that does not exist. [`ScriptError::value_names`] says which an error of
    /// its kind always has.
    pub values: BTreeMap<&'static str, String>,
}

impl Report {
    /// A report without a position.
    pub fn new(what: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            hint: hint.into(),
            ..Self::default()
        }
    }

    /// The same report with the technical message added.
    pub fn with_detail(self, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..self
        }
    }

    /// The same report with `value` under `name`, for the explanation of the error.
    pub(crate) fn naming(mut self, name: &'static str, value: impl ToString) -> Self {
        self.values.insert(name, value.to_string());
        self
    }

    /// The same report placed at `line` and `column` of `source`.
    pub fn at(self, source: &str, line: Option<u32>, column: Option<u32>) -> Self {
        let source_line = line
            .and_then(|line| line.checked_sub(1))
            .and_then(|index| source.lines().nth(index as usize))
            .map(|text| text.trim_end_matches('\r').to_owned());
        Self {
            line,
            column,
            source_line,
            ..self
        }
    }

    /// The report as text. With `location`, the first line names line and column; without
    /// it, a caller that states the position itself (as [`easylabs_api::BlockError`] does)
    /// avoids saying it twice.
    pub fn render(&self, location: bool) -> String {
        let mut text = self.what.clone();
        if location {
            match (self.line, self.column) {
                (Some(line), Some(column)) => {
                    text.push_str(&format!(" (line {line}, column {column})"))
                }
                (Some(line), None) => text.push_str(&format!(" (line {line})")),
                _ => {}
            }
        }
        if let (Some(line), Some(source_line)) = (self.line, &self.source_line) {
            let number = line.to_string();
            let gutter = " ".repeat(number.len());
            text.push_str(&format!("\n {number} | {source_line}"));
            if let Some(column) = self.column {
                let marker: String = source_line
                    .chars()
                    .take(column.saturating_sub(1) as usize)
                    .map(|character| if character == '\t' { '\t' } else { ' ' })
                    .collect();
                text.push_str(&format!("\n {gutter} | {marker}^"));
            }
        }
        if !self.hint.is_empty() {
            text.push_str(&format!("\nhint: {}", self.hint));
        }
        text
    }
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.render(true))
    }
}

/// Defines [`ScriptError`], its codes and the matching private [`Fault`]. Behind a code stand in
/// brackets the names of the values that every error of the kind has for its explanation.
macro_rules! script_errors {
    ($($(#[$doc:meta])* $variant:ident = $code:literal $([$($value:ident),*])?,)*) => {
        /// Why a script was refused or stopped. Each kind has a stable code
        /// `EL-SCRIPT-<NNN>`; every kind carries a [`Report`] for the person who wrote the
        /// script.
        #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
        pub enum ScriptError {
            $($(#[$doc])* #[error("{0}")] $variant(Box<Report>),)*
        }

        impl ScriptError {
            /// The stable code of this kind of error.
            pub fn code(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => $code,)*
                }
            }

            /// The message for the person who wrote the script.
            pub fn report(&self) -> &Report {
                match self {
                    $(Self::$variant(report) => report,)*
                }
            }

            /// The names of the values that every error of this kind has in its report.
            pub fn value_names(&self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant(_) => &[$($(stringify!($value)),*)?],)*
                }
            }

            /// The report, to add to it.
            pub(crate) fn report_mut(&mut self) -> &mut Report {
                match self {
                    $(Self::$variant(report) => report,)*
                }
            }
        }

        /// The kind of a [`ScriptError`] without its report; it crosses threads and is
        /// joined with a report where the position is known.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Fault {
            $($variant,)*
        }

        impl Fault {
            /// The error of this kind with `report`.
            pub(crate) fn with(self, report: Report) -> ScriptError {
                match self {
                    $(Self::$variant => ScriptError::$variant(Box::new(report)),)*
                }
            }
        }
    };
}

script_errors! {
    /// The source is longer than the limits allow.
    SourceTooLong = "EL-SCRIPT-001",
    /// The source is not valid Rhai.
    Syntax = "EL-SCRIPT-002",
    /// The script lacks a function its kind of block needs, or defines it with the wrong
    /// number of inputs.
    Contract = "EL-SCRIPT-003" [function],
    /// The script calls a function that does not exist.
    UnknownFunction = "EL-SCRIPT-004" [name],
    /// A function was called with values of the wrong kind, or with a number of values that
    /// none of the ways to call it takes.
    WrongArguments = "EL-SCRIPT-005",
    /// The script uses a variable that was never defined.
    UnknownVariable = "EL-SCRIPT-006" [name],
    /// The script reads a field that a map does not have.
    UnknownField = "EL-SCRIPT-007" [name],
    /// A tensor operation was refused, for example because shapes do not fit.
    Operation = "EL-SCRIPT-008",
    /// A function of the script returned something its kind of block cannot use.
    WrongResult = "EL-SCRIPT-009",
    /// The script ran more operations in one call than the limits allow; usually an
    /// endless loop.
    TooManyOperations = "EL-SCRIPT-010",
    /// Function calls or expressions were nested deeper than the limits allow; usually an
    /// endless recursion.
    TooDeep = "EL-SCRIPT-011",
    /// A text, list, map or the number of variables or functions grew beyond the limits.
    TooLarge = "EL-SCRIPT-012",
    /// The script made more tensor values in one call than the limits allow.
    TensorBudget = "EL-SCRIPT-013",
    /// One call took longer than the limits allow.
    TimeLimit = "EL-SCRIPT-014",
    /// The script tried to use something scripts may not use: files, the network,
    /// programs, the clock, `eval` or `import`.
    NotAllowed = "EL-SCRIPT-015",
    /// A number the script returned is infinite or not a number.
    NotFinite = "EL-SCRIPT-016",
    /// The script stopped with an error of its own, such as `throw`, a division of whole
    /// numbers by zero or an index outside a list.
    Runtime = "EL-SCRIPT-017",
    /// The thread that runs the script ended unexpectedly.
    HostStopped = "EL-SCRIPT-018",
    /// The limits cannot be used.
    InvalidLimits = "EL-SCRIPT-019",
    /// The script was compiled for another kind of block than it is used as, or for a kind
    /// that has no script form.
    WrongKind = "EL-SCRIPT-020",
    /// A function was called where it is not available, for example a tensor operation
    /// while a layer only describes types.
    NotAvailable = "EL-SCRIPT-021",
    /// A number would change on its way: a whole number that a float cannot hold
    /// exactly, a number outside the range of the `f32` values of tensors, a count beyond
    /// the whole numbers of the script language, or a division of whole numbers that
    /// leaves a remainder.
    Inexact = "EL-SCRIPT-022",
    /// An operator or function was used where its meaning depends on whether the values
    /// are numbers or tensors, or on a convention: a tensor in a comparison, `^` on whole
    /// numbers, `%` of a negative value, or `max` of a tensor and a whole number.
    Ambiguous = "EL-SCRIPT-023",
    /// The tensor operations of one call would do more work than the limits allow.
    TensorWork = "EL-SCRIPT-024",
    /// The states the script keeps would hold more values than the limits allow.
    StateBudget = "EL-SCRIPT-025",
    /// A call kept some of the states it wrote and then could not keep the others, because
    /// its time ran out or the tensor operations refused; or such a call came before, and
    /// the script does not run again.
    PartialCommit = "EL-SCRIPT-026",
    /// The script was computed again to check its result, and rounding or the range of
    /// `f32` decides the result: digits it needs are lost, a value leaves the range, or a
    /// comparison or a number read with `item` comes out by chance.
    Undetermined = "EL-SCRIPT-027",
    /// The script draws random numbers where its result has to be computed again.
    Unrepeatable = "EL-SCRIPT-028",
    /// A bracket is open where the script ends or goes on without its partner.
    NeverClosed = "EL-SCRIPT-029",
    /// A function that takes one number of values only was called with another number.
    ArgumentCount = "EL-SCRIPT-030" [name, expected, found],
}

impl ScriptError {
    /// The error as data for a user interface: the code and the values of its report.
    pub fn fault(&self) -> SourceFault {
        let values = &self.report().values;
        values
            .iter()
            .fold(SourceFault::new(self.code()), |fault, (name, value)| {
                fault.with(name, value)
            })
    }
}

impl From<ScriptError> for easylabs_api::BlockError {
    /// A script error as the error of a block. The code of the block error is
    /// `EL-API-106`; the message starts with the code of the script error.
    fn from(error: ScriptError) -> Self {
        let report = error.report();
        Self::Source {
            line: report.line,
            column: report.column,
            message: format!("{}: {}", error.code(), report.render(false)),
            fault: Some(Box::new(error.fault())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_shows_line_marker_and_hint() {
        let source = "fn loss(p, t) {\n    mean(scal(p, 2))\n}";
        let report = Report::new("the function `scal` is not known", "did you mean `scale`?").at(
            source,
            Some(2),
            Some(10),
        );
        assert_eq!(
            report.to_string(),
            "the function `scal` is not known (line 2, column 10)\n 2 |     mean(scal(p, 2))\n   \
             |          ^\nhint: did you mean `scale`?"
        );
        assert!(!report.render(false).contains("(line 2"));
    }

    #[test]
    fn every_kind_has_its_own_code() {
        let kinds = [
            Fault::SourceTooLong,
            Fault::Syntax,
            Fault::Contract,
            Fault::UnknownFunction,
            Fault::WrongArguments,
            Fault::UnknownVariable,
            Fault::UnknownField,
            Fault::Operation,
            Fault::WrongResult,
            Fault::TooManyOperations,
            Fault::TooDeep,
            Fault::TooLarge,
            Fault::TensorBudget,
            Fault::TimeLimit,
            Fault::NotAllowed,
            Fault::NotFinite,
            Fault::Runtime,
            Fault::HostStopped,
            Fault::InvalidLimits,
            Fault::WrongKind,
            Fault::NotAvailable,
            Fault::Inexact,
            Fault::Ambiguous,
            Fault::TensorWork,
            Fault::StateBudget,
            Fault::PartialCommit,
            Fault::Undetermined,
            Fault::Unrepeatable,
            Fault::NeverClosed,
            Fault::ArgumentCount,
        ];
        let codes: Vec<&str> = kinds
            .iter()
            .map(|kind| kind.with(Report::default()).code())
            .collect();
        let expected: Vec<String> = (1..=30).map(|n| format!("EL-SCRIPT-{n:03}")).collect();
        assert_eq!(codes, expected);
    }

    #[test]
    fn a_script_error_becomes_a_source_error_of_the_block() {
        let report = Report::new("no", "yes")
            .at("x", Some(1), Some(1))
            .naming("name", "scal");
        let error = Fault::UnknownFunction.with(report);
        let fault = SourceFault::new("EL-SCRIPT-004").with("name", "scal");
        assert_eq!(error.fault(), fault);
        let block = easylabs_api::BlockError::from(error);
        assert_eq!(block.code(), "EL-API-106");
        assert!(
            block
                .to_string()
                .starts_with("line 1, column 1: EL-SCRIPT-004: no")
        );
        let easylabs_api::BlockError::Source { fault: found, .. } = &block else {
            panic!("expected a fault in the source, found {block}");
        };
        assert_eq!(found.as_deref(), Some(&fault));
    }
}
