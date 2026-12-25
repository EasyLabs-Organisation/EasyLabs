//! The fields of a [`CompareError`] by name, for the explanations of its code.

use crate::CompareError;

impl CompareError {
    /// The fields of the error as name and value, in the names the explanations of the
    /// codes use as placeholders (`found`, `maximum`, `event`, …). Values are written as
    /// their `Display` text; a text that came from a file (a run id, a label, a node) is
    /// passed on as it is, and the caller cleans it before showing it.
    ///
    /// Errors that wrap another error give the code and the message of the inner error as
    /// `inner_code` and `detail` where they have them.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        fn text(value: impl ToString) -> String {
            value.to_string()
        }
        match self {
            Self::EmptyLog => Vec::new(),
            Self::LogTooLarge { found, maximum } => {
                vec![("found", text(found)), ("maximum", text(maximum))]
            }
            Self::TooManyEvents { found, maximum }
            | Self::GraphTooLarge { found, maximum }
            | Self::TooManyVariants { found, maximum }
            | Self::TooManyRuns { found, maximum } => {
                vec![("found", text(found)), ("maximum", text(maximum))]
            }
            Self::NonFinite { event, field } => {
                vec![("event", text(event)), ("field", text(field))]
            }
            Self::StepsNotIncreasing {
                event,
                previous,
                found,
            } => vec![
                ("event", text(event)),
                ("previous", text(previous)),
                ("found", text(found)),
            ],
            Self::ResumeAhead {
                event,
                found,
                reached,
            } => vec![
                ("event", text(event)),
                ("found", text(found)),
                ("reached", text(reached)),
            ],
            Self::BeyondPlan {
                event,
                found,
                planned,
            } => vec![
                ("event", text(event)),
                ("found", text(found)),
                ("planned", text(planned)),
            ],
            Self::RunIdMismatch { expected, found } => {
                vec![("expected", expected.clone()), ("found", found.clone())]
            }
            Self::PinMismatch { what } => vec![("what", text(what))],
            Self::InvalidFile { what, source } => vec![
                ("what", text(what)),
                ("inner_code", text(source.code())),
                ("detail", text(source)),
            ],
            Self::Graph(source) => vec![
                ("inner_code", text(source.code())),
                ("detail", text(source)),
            ],
            Self::DuplicateNode { node } => vec![("node", node.clone())],
            Self::InvalidSmoothing { reason } => vec![("reason", text(reason))],
            Self::InvalidPointBudget { found, minimum } => {
                vec![("found", text(found)), ("minimum", text(minimum))]
            }
            Self::InvalidCurve { point, reason } => {
                vec![("point", text(point)), ("reason", text(reason))]
            }
            Self::InvalidOption { option, reason } => {
                vec![("option", text(option)), ("reason", text(reason))]
            }
            Self::TooFewVariants { found } => vec![("found", text(found))],
            Self::EmptyVariant { label } | Self::InvalidLabel { label } => {
                vec![("label", label.clone())]
            }
            Self::DuplicateRun { run_id } => vec![("run_id", run_id.clone())],
            Self::NotFiniteResult { what } => vec![("what", text(what))],
            Self::ConflictingEndLoss {
                event,
                step,
                step_loss,
                end_loss,
            } => vec![
                ("event", text(event)),
                ("step", text(step)),
                ("step_loss", text(step_loss)),
                ("end_loss", text(end_loss)),
            ],
            Self::NoSpread { group } => vec![("group", text(group))],
            Self::Statistics { reason } => vec![("reason", text(reason))],
            Self::Read(source) => vec![
                ("inner_code", text(source.code())),
                ("detail", text(source)),
            ],
            Self::Event(source) => vec![
                ("inner_code", text(source.code())),
                ("detail", text(source)),
            ],
            Self::Serialize { detail } => vec![("detail", detail.clone())],
            Self::EmptySeedGroup => Vec::new(),
            Self::DuplicateSeed { seed } => vec![("seed", text(seed))],
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::CompareError;

    #[test]
    fn the_fields_carry_the_numbers_of_the_error() {
        let error = CompareError::StepsNotIncreasing {
            event: 7,
            previous: 12,
            found: 9,
        };
        assert_eq!(
            error.fields(),
            vec![
                ("event", "7".to_owned()),
                ("previous", "12".to_owned()),
                ("found", "9".to_owned()),
            ]
        );
        assert!(CompareError::EmptyLog.fields().is_empty());
    }

    #[test]
    fn texts_from_files_are_passed_on_as_they_are() {
        let error = CompareError::RunIdMismatch {
            expected: "run-1".to_owned(),
            found: "run\u{202e}2".to_owned(),
        };
        let fields = error.fields();
        assert_eq!(fields[1], ("found", "run\u{202e}2".to_owned()));
    }

    #[test]
    fn a_conflicting_end_names_both_losses() {
        let error = CompareError::ConflictingEndLoss {
            event: 4,
            step: 3,
            step_loss: 0.5,
            end_loss: 0.25,
        };
        let names: Vec<&str> = error.fields().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["event", "step", "step_loss", "end_loss"]);
    }

    /// The explanation of a seed that appears twice names the seed (`{seed}`).
    #[test]
    fn a_seed_that_appears_twice_is_named_by_its_field() {
        let error = CompareError::DuplicateSeed { seed: 17 };
        assert_eq!(error.fields(), vec![("seed", "17".to_owned())]);
        assert!(CompareError::EmptySeedGroup.fields().is_empty());
    }
}
