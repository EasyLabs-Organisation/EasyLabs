//! Reading the command line by the descriptions of the command registry, and the help
//! texts made from them.

use crate::agents;
use easylabs_api::{ArgumentKind, ArgumentSpec, CommandSpec};
use easylabs_core::clean_text;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fmt::Write as _,
    path::PathBuf,
};

/// The value of one argument.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Text.
    Text(String),
    /// A path.
    Path(PathBuf),
    /// A whole number that is not negative.
    Count(u64),
    /// A finite number.
    Number(f64),
    /// A switch that was given.
    Switch,
}

/// A command with its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    /// The id of the command.
    pub command: String,
    /// The arguments that were given, by name.
    pub values: BTreeMap<String, Value>,
}

impl Invocation {
    /// The text argument `name`, or `default`.
    pub fn text<'a>(&'a self, name: &str, default: &'a str) -> &'a str {
        match self.values.get(name) {
            Some(Value::Text(text)) => text,
            _ => default,
        }
    }

    /// The path argument `name`.
    pub fn path(&self, name: &str) -> Option<&PathBuf> {
        match self.values.get(name) {
            Some(Value::Path(path)) => Some(path),
            _ => None,
        }
    }

    /// The count argument `name`.
    pub fn count(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(Value::Count(count)) => Some(*count),
            _ => None,
        }
    }

    /// The number argument `name`.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(Value::Number(number)) => Some(*number),
            _ => None,
        }
    }

    /// Whether the switch `name` was given.
    pub fn switch(&self, name: &str) -> bool {
        matches!(self.values.get(name), Some(Value::Switch))
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// A text about the program itself: a help text or its version.
    Help(String),
    /// A command.
    Run(Invocation),
}

/// A command line that cannot be read, with a sentence that says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

fn is_help(argument: &OsStr) -> bool {
    argument == "--help" || argument == "-h"
}

/// `text` from the command line, safe to quote in a message.
fn quoted(text: &OsStr) -> String {
    clean_text(&text.to_string_lossy(), false, 256)
}

/// The command `name` of `specs`.
fn find<'a>(specs: &'a [CommandSpec], name: &OsStr) -> Result<&'a CommandSpec, UsageError> {
    specs
        .iter()
        .find(|spec| OsStr::new(&spec.id) == name)
        .ok_or_else(|| {
            UsageError(format!(
                "there is no command \"{}\"; the commands are: {}",
                quoted(name),
                specs
                    .iter()
                    .map(|spec| spec.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// The name and, if it is written with `=`, the value of an argument `--name[=value]`; none
/// if `argument` does not start with `--`. The value keeps every unit of the argument, also
/// one that is not valid text.
#[cfg(windows)]
fn split_argument(argument: &OsStr) -> Option<(String, Option<OsString>)> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let wide: Vec<u16> = argument.encode_wide().collect();
    let given = wide.strip_prefix(&[u16::from(b'-'), u16::from(b'-')][..])?;
    Some(
        match given.iter().position(|unit| *unit == u16::from(b'=')) {
            Some(at) => (
                String::from_utf16_lossy(&given[..at]),
                Some(OsString::from_wide(&given[at + 1..])),
            ),
            None => (String::from_utf16_lossy(given), None),
        },
    )
}

/// The name and, if it is written with `=`, the value of an argument `--name[=value]`; none
/// if `argument` does not start with `--`. The value keeps every byte of the argument, also
/// one that is not valid text.
#[cfg(unix)]
fn split_argument(argument: &OsStr) -> Option<(String, Option<OsString>)> {
    use std::os::unix::ffi::OsStrExt;
    let given = argument.as_bytes().strip_prefix(b"--")?;
    Some(match given.iter().position(|byte| *byte == b'=') {
        Some(at) => (
            String::from_utf8_lossy(&given[..at]).into_owned(),
            Some(OsStr::from_bytes(&given[at + 1..]).to_os_string()),
        ),
        None => (String::from_utf8_lossy(given).into_owned(), None),
    })
}

/// The name and, if it is written with `=`, the value of an argument `--name[=value]`; none
/// if `argument` does not start with `--`.
#[cfg(not(any(windows, unix)))]
fn split_argument(argument: &OsStr) -> Option<(String, Option<OsString>)> {
    let text = argument.to_string_lossy();
    let given = text.strip_prefix("--")?;
    Some(match given.split_once('=') {
        Some((key, value)) => (key.to_owned(), Some(OsString::from(value))),
        None => (given.to_owned(), None),
    })
}

/// Reads `arguments` (without the name of the program) by the commands `specs`.
///
/// `--help` (or `-h`) anywhere after a command, also where a value belongs, asks for the
/// help of that command; the other arguments still have to be readable. A value that starts
/// with `--` is written with `=`, as in `--folder=--odd`. `help <command>` shows the help
/// of one command. `--version` (or `-V`) alone asks for the version of the program.
///
/// A command with an [input](ArgumentKind::Input) takes one argument without a name; one that
/// starts with `--`, or is `-h`, is written after `--`, behind which nothing else stands.
pub fn parse(specs: &[CommandSpec], arguments: &[OsString]) -> Result<Request, UsageError> {
    let Some(first) = arguments.first() else {
        return Ok(Request::Help(overview(specs)));
    };
    if is_help(first) || first == "help" {
        let by_word = first == "help";
        return match &arguments[1..] {
            [] => Ok(Request::Help(overview(specs))),
            [name] if by_word => Ok(Request::Help(command_help(find(specs, name)?))),
            rest => Err(UsageError(format!(
                "help takes at most the name of a command, not \"{}\"",
                quoted(&rest[usize::from(by_word)])
            ))),
        };
    }
    if first == "--version" || first == "-V" {
        return match &arguments[1..] {
            [] => Ok(Request::Help(version())),
            [extra, ..] => Err(UsageError(format!(
                "{} stands alone, without \"{}\"",
                quoted(first),
                quoted(extra)
            ))),
        };
    }
    let spec = find(specs, first)?;
    let input = spec
        .arguments
        .iter()
        .find(|argument| argument.kind == ArgumentKind::Input);
    let mut values = BTreeMap::new();
    let mut help = false;
    let mut rest = arguments[1..].iter();
    while let Some(argument) = rest.next() {
        if is_help(argument) {
            help = true;
            continue;
        }
        if argument == "--" {
            let Some(input) = input else {
                return Err(UsageError(format!(
                    "the arguments of \"{}\" all have names, so there is nothing for \"--\" to \
                     end",
                    spec.id
                )));
            };
            for argument in rest.by_ref() {
                take_input(spec, input, argument, &mut values)?;
            }
            break;
        }
        let Some((key, inline)) = split_argument(argument) else {
            if let Some(input) = input {
                take_input(spec, input, argument, &mut values)?;
                continue;
            }
            return Err(UsageError(format!(
                "\"{}\" is not an argument of \"{}\"; arguments start with --",
                quoted(argument),
                spec.id
            )));
        };
        let Some(argument_spec) = spec
            .arguments
            .iter()
            .find(|candidate| candidate.name == key && candidate.kind != ArgumentKind::Input)
        else {
            return Err(UsageError(format!(
                "the command \"{}\" has no argument --{}; see \"easylabs {} --help\"",
                spec.id,
                clean_text(&key, false, 256),
                spec.id
            )));
        };
        if values.contains_key(&key) {
            return Err(UsageError(format!("the argument --{key} is given twice")));
        }
        let value = if argument_spec.kind == ArgumentKind::Switch {
            if inline.is_some() {
                return Err(UsageError(format!("the switch --{key} takes no value")));
            }
            Value::Switch
        } else {
            let raw = match inline {
                Some(raw) => raw,
                None => match rest.next() {
                    Some(next) if is_help(next) => {
                        help = true;
                        continue;
                    }
                    Some(next) if !next.as_encoded_bytes().starts_with(b"--") => next.clone(),
                    _ => {
                        return Err(UsageError(format!(
                            "the argument --{key} needs a value; a value that starts with -- \
                             is written as --{key}=<value>"
                        )));
                    }
                },
            };
            convert(&key, argument_spec.kind, raw)?
        };
        values.insert(key, value);
    }
    if help {
        return Ok(Request::Help(command_help(spec)));
    }
    for argument in &spec.arguments {
        if argument.required && !values.contains_key(&argument.name) {
            return Err(UsageError(format!(
                "the command \"{}\" needs {}; see \"easylabs {} --help\"",
                spec.id,
                written(argument),
                spec.id
            )));
        }
    }
    Ok(Request::Run(Invocation {
        command: spec.id.clone(),
        values,
    }))
}

/// The argument as a message names it.
fn written(argument: &ArgumentSpec) -> String {
    if argument.kind == ArgumentKind::Input {
        format!("<{}>", argument.name)
    } else {
        format!("--{}", argument.name)
    }
}

/// Takes `raw` as the one input of the command `spec`, its argument `input`.
fn take_input(
    spec: &CommandSpec,
    input: &ArgumentSpec,
    raw: &OsStr,
    values: &mut BTreeMap<String, Value>,
) -> Result<(), UsageError> {
    if values.contains_key(&input.name) {
        return Err(UsageError(format!(
            "\"{}\" is one argument too many: \"{}\" takes one {}; put a text with spaces in \
             quotes",
            quoted(raw),
            spec.id,
            written(input)
        )));
    }
    let Some(text) = raw.to_str() else {
        return Err(UsageError(format!(
            "the {} is not valid text",
            written(input)
        )));
    };
    values.insert(input.name.clone(), Value::Text(text.to_owned()));
    Ok(())
}

fn convert(key: &str, kind: ArgumentKind, raw: OsString) -> Result<Value, UsageError> {
    match kind {
        ArgumentKind::Path => Ok(Value::Path(PathBuf::from(raw))),
        ArgumentKind::Text
        | ArgumentKind::Input
        | ArgumentKind::Count
        | ArgumentKind::Number
        | ArgumentKind::Switch => {
            let Ok(text) = raw.into_string() else {
                return Err(UsageError(format!(
                    "the value of --{key} is not valid text"
                )));
            };
            if kind == ArgumentKind::Count {
                text.parse().map(Value::Count).map_err(|_| {
                    UsageError(format!(
                        "the value of --{key} has to be a whole number of at least 0, not \"{}\"",
                        clean_text(&text, false, 256)
                    ))
                })
            } else if kind == ArgumentKind::Number {
                match text.parse::<f64>() {
                    Ok(number) if number.is_finite() => Ok(Value::Number(number)),
                    _ => Err(UsageError(format!(
                        "the value of --{key} has to be a number, written with a point, such as \
                         0.7, not \"{}\"",
                        clean_text(&text, false, 256)
                    ))),
                }
            } else {
                Ok(Value::Text(text))
            }
        }
    }
}

/// How an argument is written in a usage line.
fn shape(name: &str, kind: ArgumentKind) -> String {
    match kind {
        ArgumentKind::Text => format!("--{name} <text>"),
        ArgumentKind::Count => format!("--{name} <count>"),
        ArgumentKind::Number => format!("--{name} <number>"),
        ArgumentKind::Input => format!("<{name}>"),
        ArgumentKind::Path => format!("--{name} <path>"),
        ArgumentKind::Switch => format!("--{name}"),
    }
}

/// The name and the version of the program in one line, as a report of a fault needs it.
fn version() -> String {
    format!("easylabs {}\n", env!("CARGO_PKG_VERSION"))
}

/// The help text of the program: every command with its summary.
pub fn overview(specs: &[CommandSpec]) -> String {
    let width = specs.iter().map(|spec| spec.id.len()).max().unwrap_or(0);
    let mut text = format!(
        "EasyLabs {}: build, train and compare AI models.\n\nUsage: easylabs <command> [arguments]\n\nCommands:\n",
        env!("CARGO_PKG_VERSION")
    );
    for spec in specs {
        let _ = writeln!(text, "  {:width$}  {}", spec.id, spec.summary);
    }
    text.push_str("\nRun \"easylabs <command> --help\" for the arguments of a command, and \"easylabs --version\"\nfor the version alone.\n");
    text
}

/// The help text of one command: its usage line and every argument.
pub fn command_help(spec: &CommandSpec) -> String {
    let mut usage = format!("Usage: easylabs {}", spec.id);
    for argument in &spec.arguments {
        let written = shape(&argument.name, argument.kind);
        if argument.required {
            let _ = write!(usage, " {written}");
        } else {
            let _ = write!(usage, " [{written}]");
        }
    }
    let shapes: Vec<String> = spec
        .arguments
        .iter()
        .map(|argument| shape(&argument.name, argument.kind))
        .collect();
    let width = shapes.iter().map(String::len).max().unwrap_or(0);
    let mut text = format!("easylabs {}: {}\n\n{usage}\n", spec.id, spec.summary);
    if !spec.arguments.is_empty() {
        text.push_str("\nArguments:\n");
        for (argument, written) in spec.arguments.iter().zip(&shapes) {
            let required = if argument.required { " (required)" } else { "" };
            let _ = writeln!(text, "  {written:width$}  {}{required}", argument.summary);
        }
    }
    if spec.id == "mcp" {
        let _ = write!(text, "\n{}", agents::how_to_enter());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Request, Value, parse};
    use easylabs_core::command_specs;
    use std::ffi::OsString;

    fn line(text: &str) -> Vec<OsString> {
        text.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn a_command_with_its_arguments_is_read() {
        let specs = command_specs();
        let Request::Run(run) = parse(
            &specs,
            &line("run --project lab --stop-after 10 --confirm-free"),
        )
        .unwrap() else {
            panic!("no command");
        };
        assert_eq!(run.command, "run");
        assert_eq!(run.path("project").unwrap().to_str(), Some("lab"));
        assert_eq!(run.values["stop-after"], Value::Count(10));
        assert!(run.switch("confirm-free"));
        assert_eq!(
            run.text("recipe", "recipes/default.json"),
            "recipes/default.json"
        );
        let Request::Run(run) = parse(&specs, &line("resume --project=lab --run=r1")).unwrap()
        else {
            panic!("no command");
        };
        assert_eq!(run.text("run", ""), "r1");
    }

    #[test]
    fn help_is_made_from_the_registry() {
        let specs = command_specs();
        let Request::Help(text) = parse(&specs, &[]).unwrap() else {
            panic!("no help");
        };
        for spec in &specs {
            assert!(text.contains(&spec.id), "{text}");
        }
        let Request::Help(text) = parse(&specs, &line("run --help")).unwrap() else {
            panic!("no help");
        };
        assert!(text.contains("--stop-after <count>"), "{text}");
        assert!(text.contains("--project <path>"), "{text}");
    }

    #[test]
    fn the_help_of_the_command_for_agents_says_how_to_enter_it() {
        let specs = command_specs();
        let Ok(Request::Help(help)) = parse(&specs, &line("help mcp")) else {
            panic!("no help");
        };
        for part in ["mcpServers", "\"--project\"", "easylabs open-to-agents"] {
            assert!(help.contains(part), "{part}: {help}");
        }
    }

    #[test]
    fn a_wrong_command_line_is_refused_with_a_reason() {
        let specs = command_specs();
        for (text, part) in [
            ("fly", "there is no command \"fly\""),
            ("run", "needs --project"),
            ("run --project", "needs a value"),
            ("run --project a --project b", "given twice"),
            ("run --project a --stop-after -1", "whole number"),
            ("run --project a --speed 3", "no argument --speed"),
            ("run --project a extra", "is not an argument"),
            ("run --project a --confirm-free=yes", "takes no value"),
        ] {
            let error = parse(&specs, &line(text)).unwrap_err();
            assert!(error.0.contains(part), "{text}: {}", error.0);
        }
    }

    #[test]
    fn a_name_where_a_value_belongs_is_not_taken_as_the_value() {
        let specs = command_specs();
        // Help asked for where a value belongs is help, not a folder named --help.
        for text in ["new --folder --help", "new --folder -h", "help new"] {
            let Ok(Request::Help(help)) = parse(&specs, &line(text)) else {
                panic!("{text}: no help");
            };
            assert!(help.contains("easylabs new"), "{text}: {help}");
        }
        for (text, part) in [
            ("run --project --confirm-free", "needs a value"),
            ("new --folder -- -dash", "needs a value"),
            ("new -- --folder lab", "--"),
            ("run --help --bogus-flag", "no argument --bogus-flag"),
            ("help --bogus-flag", "--bogus-flag"),
            ("help run extra", "extra"),
            ("--help extra", "extra"),
        ] {
            let error = parse(&specs, &line(text))
                .err()
                .unwrap_or_else(|| panic!("{text}: not refused"));
            assert!(error.0.contains(part), "{text}: {}", error.0);
        }
        // A value that starts with -- is written with =.
        let Request::Run(run) = parse(&specs, &line("new --folder=--odd")).unwrap() else {
            panic!("no command");
        };
        assert_eq!(run.path("folder").unwrap().to_str(), Some("--odd"));
    }

    #[test]
    fn a_command_with_an_input_takes_one_argument_without_a_name() {
        let specs = command_specs();
        let words = |words: &[&str]| -> Vec<OsString> {
            let start = ["try", "--project", "lab", "--run", "r1"];
            start.iter().chain(words).map(OsString::from).collect()
        };
        let read: [(&[&str], &str); 6] = [
            (&["The cat sat"], "The cat sat"),
            (&["The cat", "--temperature", "0.5"], "The cat"),
            (&["--temperature=0.5", "--", "--help"], "--help"),
            (&["--", "-x"], "-x"),
            (&["-x"], "-x"),
            (&[""], ""),
        ];
        for (given, input) in read {
            let Ok(Request::Run(run)) = parse(&specs, &words(given)) else {
                panic!("{given:?}: no command");
            };
            assert_eq!(
                run.values["input"],
                Value::Text(input.to_owned()),
                "{given:?}"
            );
            if given.len() == 3 {
                assert_eq!(run.number("temperature"), Some(0.5));
            }
        }
        let refused: [(&[&str], &str); 8] = [
            (&["The", "cat"], "one argument too many"),
            (&["--", "The", "cat"], "one argument too many"),
            (&[], "needs <input>"),
            (&["--"], "needs <input>"),
            (&["--input", "The"], "no argument --input"),
            (&["The", "--temperature", "hot"], "has to be a number"),
            (&["The", "--temperature", "0,5"], "written with a point"),
            (&["The", "--top-p", "NaN"], "has to be a number"),
        ];
        for (given, part) in refused {
            let error = parse(&specs, &words(given)).unwrap_err();
            assert!(error.0.contains(part), "{given:?}: {}", error.0);
        }
        let Ok(Request::Help(help)) = parse(&specs, &line("help try")) else {
            panic!("no help");
        };
        assert!(help.contains(" <input>\n"), "{help}");
        assert!(help.contains("[--temperature <number>]"), "{help}");
    }

    #[test]
    fn a_refusal_quotes_the_command_line_without_control_characters() {
        let specs = command_specs();
        let error = parse(&specs, &[OsString::from("\u{1b}[31mfly")]).unwrap_err();
        assert!(!error.0.contains('\u{1b}'), "{:?}", error.0);
        let error = parse(
            &specs,
            &[OsString::from("run"), OsString::from("--\u{1b}[2Jx")],
        )
        .unwrap_err();
        assert!(!error.0.contains('\u{1b}'), "{:?}", error.0);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_written_with_equals_keeps_every_byte_of_its_name() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        // A byte that is no UTF-8 is valid in a file name on Unix but not valid text.
        let argument = OsString::from_vec(b"--project=lab\xff".to_vec());
        let Request::Run(run) =
            parse(&command_specs(), &[OsString::from("runs"), argument]).unwrap()
        else {
            panic!("no command");
        };
        let given = run.path("project").unwrap().as_os_str().as_bytes();
        assert_eq!(given, b"lab\xff");
    }

    #[cfg(windows)]
    #[test]
    fn a_path_written_with_equals_keeps_every_unit_of_its_name() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        // A lone surrogate is a valid file name on Windows but not valid text.
        let mut wide: Vec<u16> = "--project=lab".encode_utf16().collect();
        wide.push(0xD800);
        let Request::Run(run) = parse(
            &command_specs(),
            &[OsString::from("runs"), OsString::from_wide(&wide)],
        )
        .unwrap() else {
            panic!("no command");
        };
        let mut expected: Vec<u16> = "lab".encode_utf16().collect();
        expected.push(0xD800);
        let given: Vec<u16> = run
            .path("project")
            .unwrap()
            .as_os_str()
            .encode_wide()
            .collect();
        assert_eq!(given, expected);
    }
}
