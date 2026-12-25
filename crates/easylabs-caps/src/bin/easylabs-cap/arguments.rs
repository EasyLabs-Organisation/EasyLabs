//! The command line of `easylabs-cap`.

use easylabs_caps::CapLimits;
use std::ffi::OsString;

/// The text printed for `--help` and after a refused command line.
pub(crate) const USAGE: &str = "\
Runs a program under a resource cap: a bound on the memory and on the share of processor
time that the program and everything it starts may use together. It is not a sandbox.

Usage: easylabs-cap --memory-mib <N> --cpu-percent <P> -- <program> [arguments]

Options:
  --memory-mib <N>    Committed memory in MiB, for all capped processes together.
  --cpu-percent <P>   Share of the whole machine's processor time, 1 to 100.
  -h, --help          Print this text.
  --version           Print the version.

Exit status: that of the program. 125 when the command line or the cap was refused,
126 when the program could not be started.";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request {
    /// Print [`USAGE`].
    Help,
    /// Print the version.
    Version,
    /// Run a program under a cap.
    Run(Invocation),
}

/// A program to run and the cap to run it under.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Invocation {
    /// The bounds of the cap.
    pub(crate) limits: CapLimits,
    /// The program to start.
    pub(crate) program: OsString,
    /// The arguments handed to the program unchanged.
    pub(crate) arguments: Vec<OsString>,
}

/// Why a command line was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ArgumentError {
    /// A required option is absent.
    #[error("the option {option} is missing")]
    MissingOption { option: &'static str },
    /// An option stands without its value.
    #[error("the option {option} needs a value")]
    MissingValue { option: &'static str },
    /// The value of an option is not a whole number the option can hold.
    #[error("the option {option} needs a whole number, not \"{value}\"")]
    InvalidValue { option: &'static str, value: String },
    /// An option is given twice.
    #[error("the option {option} is given twice")]
    RepeatedOption { option: &'static str },
    /// The text in front of `--` is not an option of this program.
    #[error("\"{argument}\" is not an option of this program")]
    UnknownOption { argument: String },
    /// No program follows after `--`, or `--` itself is absent.
    #[error("the program to run is missing; it follows after \"--\"")]
    MissingProgram,
}

impl ArgumentError {
    /// The stable code of this kind of error.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::MissingOption { .. } => "EL-CAPS-101",
            Self::MissingValue { .. } => "EL-CAPS-102",
            Self::InvalidValue { .. } => "EL-CAPS-103",
            Self::RepeatedOption { .. } => "EL-CAPS-104",
            Self::UnknownOption { .. } => "EL-CAPS-105",
            Self::MissingProgram => "EL-CAPS-106",
        }
    }
}

const MEMORY_OPTION: &str = "--memory-mib";
const CPU_OPTION: &str = "--cpu-percent";

/// Reads the arguments that follow the program name.
///
/// Whether the two bounds lie in their ranges is decided later by the cap itself; this
/// function only requires them to be whole numbers.
pub(crate) fn parse(
    arguments: impl IntoIterator<Item = OsString>,
) -> Result<Request, ArgumentError> {
    let mut arguments = arguments.into_iter();
    let mut memory_mib: Option<u32> = None;
    let mut cpu_percent: Option<u8> = None;
    let mut separator_seen = false;

    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--") => {
                separator_seen = true;
                break;
            }
            Some("-h" | "--help") => return Ok(Request::Help),
            Some("--version") => return Ok(Request::Version),
            Some(MEMORY_OPTION) => store(&mut memory_mib, MEMORY_OPTION, arguments.next())?,
            Some(CPU_OPTION) => store(&mut cpu_percent, CPU_OPTION, arguments.next())?,
            _ => {
                return Err(ArgumentError::UnknownOption {
                    argument: argument.to_string_lossy().into_owned(),
                });
            }
        }
    }

    let memory_mib = memory_mib.ok_or(ArgumentError::MissingOption {
        option: MEMORY_OPTION,
    })?;
    let cpu_percent = cpu_percent.ok_or(ArgumentError::MissingOption { option: CPU_OPTION })?;
    let program = arguments
        .next()
        .filter(|_| separator_seen)
        .ok_or(ArgumentError::MissingProgram)?;
    Ok(Request::Run(Invocation {
        limits: CapLimits {
            cpu_percent,
            memory_mib,
        },
        program,
        arguments: arguments.collect(),
    }))
}

/// Parses the value of `option` into `slot`, which must still be empty.
fn store<Number: std::str::FromStr>(
    slot: &mut Option<Number>,
    option: &'static str,
    value: Option<OsString>,
) -> Result<(), ArgumentError> {
    if slot.is_some() {
        return Err(ArgumentError::RepeatedOption { option });
    }
    let value = value.ok_or(ArgumentError::MissingValue { option })?;
    let text = value.to_string_lossy();
    let number = text.parse().map_err(|_| ArgumentError::InvalidValue {
        option,
        value: text.clone().into_owned(),
    })?;
    *slot = Some(number);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Request, ArgumentError> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn a_full_command_line_is_read() {
        let request = parse_words(&[
            "--memory-mib",
            "2048",
            "--cpu-percent",
            "50",
            "--",
            "cargo",
            "test",
            "--help",
        ]);
        assert_eq!(
            request,
            Ok(Request::Run(Invocation {
                limits: CapLimits {
                    cpu_percent: 50,
                    memory_mib: 2048,
                },
                program: "cargo".into(),
                arguments: vec!["test".into(), "--help".into()],
            }))
        );
    }

    #[test]
    fn options_may_come_in_either_order() {
        let request = parse_words(&["--cpu-percent", "5", "--memory-mib", "64", "--", "x"]);
        let Ok(Request::Run(invocation)) = request else {
            panic!("{request:?}");
        };
        assert_eq!(
            invocation.limits,
            CapLimits {
                cpu_percent: 5,
                memory_mib: 64,
            }
        );
    }

    #[test]
    fn help_and_version_need_nothing_else() {
        assert_eq!(parse_words(&["--help"]), Ok(Request::Help));
        assert_eq!(parse_words(&["-h"]), Ok(Request::Help));
        assert_eq!(parse_words(&["--version"]), Ok(Request::Version));
    }

    #[test]
    fn each_refusal_has_its_kind_and_code() {
        let cases: [(&[&str], ArgumentError, &str); 8] = [
            (
                &["--cpu-percent", "50", "--", "x"],
                ArgumentError::MissingOption {
                    option: "--memory-mib",
                },
                "EL-CAPS-101",
            ),
            (
                &["--memory-mib", "64", "--", "x"],
                ArgumentError::MissingOption {
                    option: "--cpu-percent",
                },
                "EL-CAPS-101",
            ),
            (
                &["--memory-mib"],
                ArgumentError::MissingValue {
                    option: "--memory-mib",
                },
                "EL-CAPS-102",
            ),
            (
                &["--memory-mib", "64", "--cpu-percent", "half", "--", "x"],
                ArgumentError::InvalidValue {
                    option: "--cpu-percent",
                    value: "half".into(),
                },
                "EL-CAPS-103",
            ),
            (
                &["--memory-mib", "-1", "--cpu-percent", "50", "--", "x"],
                ArgumentError::InvalidValue {
                    option: "--memory-mib",
                    value: "-1".into(),
                },
                "EL-CAPS-103",
            ),
            (
                &["--memory-mib", "64", "--memory-mib", "65"],
                ArgumentError::RepeatedOption {
                    option: "--memory-mib",
                },
                "EL-CAPS-104",
            ),
            (
                &["--memory-mib", "64", "--cpu-percent", "50", "x"],
                ArgumentError::UnknownOption {
                    argument: "x".into(),
                },
                "EL-CAPS-105",
            ),
            (
                &["--memory-mib", "64", "--cpu-percent", "50", "--"],
                ArgumentError::MissingProgram,
                "EL-CAPS-106",
            ),
        ];
        for (words, expected, code) in cases {
            let error = parse_words(words).unwrap_err();
            assert_eq!(error, expected, "{words:?}");
            assert_eq!(error.code(), code, "{words:?}");
        }
    }

    #[test]
    fn an_empty_command_line_names_the_first_missing_option() {
        assert_eq!(
            parse_words(&[]),
            Err(ArgumentError::MissingOption {
                option: "--memory-mib"
            })
        );
    }
}
