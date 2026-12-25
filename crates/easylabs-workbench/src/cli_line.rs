//! The command line that does what an action does, ready to paste into a shell.
//!
//! The window shows it below each action that has one; the words come from the
//! [`CommandSpec`] the core lists, so the window and the program `easylabs` cannot drift apart. The window acts for a person, who may run
//! every command ([`Caller::Person`](easylabs_api::Caller::Person)); the level
//! of the command is passed on so that the window can show it.

use crate::text_safety::is_hidden_or_control;
use crate::{ActionId, ActionRegistry, Arg, Msg, WbError};
use easylabs_api::{ArgumentKind, CommandLevel, CommandSpec};

/// The name of the command line program.
pub const PROGRAM: &str = "easylabs";

/// The shell a line is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shell {
    /// PowerShell 7, the shell of Windows.
    PowerShell,
    /// A POSIX shell: sh, bash, zsh.
    Posix,
}

impl Shell {
    /// The shell of the system the program runs on: PowerShell on Windows, else POSIX.
    pub fn native() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Posix
        }
    }
}

/// The line that runs `spec` with `args` (name and value) in `shell`:
/// `easylabs run --project 'My Project' --recipe r.json`.
///
/// Arguments are written in the order of `spec`, each as `--<name> <value>`; a switch as
/// `--<name>` when its value is empty or `true`, and not at all when it is `false`. An input
/// is written without its name, after `--` if it starts with `-`. A value is quoted where
/// the shell would read it otherwise.
///
/// Refused: an argument `spec` does not have (`EL-WB-050`), a required argument that is
/// missing (`EL-WB-051`), an argument given twice, a switch with another value, a count
/// that is not a whole number of at least 0, a number that is none, a value with a
/// character a person cannot see (`EL-WB-052`): a control character (C0 with NUL, line
/// breaks, tab and escape, DEL, C1 with NEL and CSI), a direction mark, embedding, override
/// or isolate (U+061C, U+200E/F, U+202A to U+202E, U+2066 to U+2069), an invisible
/// character (soft hyphen, zero-width space and joiners, word joiner and invisible
/// operators, byte order mark, line and paragraph separator, Hangul fillers, tag characters)
/// or a variation selector (U+FE00 to U+FE0F, U+E0100 to U+E01EF), since such a value could
/// make a terminal run more than the line shows, or make two lines that look the same
/// differ; a value with `"` for PowerShell (`EL-WB-052`); and a command or argument name
/// that is not a plain word (`EL-WB-053`).
///
/// The line is written for `shell` only; Windows `cmd.exe` is not one of them, and a line
/// for PowerShell must not be pasted there.
pub fn cli_line(
    spec: &CommandSpec,
    args: &[(String, String)],
    shell: Shell,
) -> Result<String, WbError> {
    check_name(&spec.id)?;
    let mut given: Vec<Option<&str>> = vec![None; spec.arguments.len()];
    for (name, value) in args {
        let Some(index) = spec
            .arguments
            .iter()
            .position(|argument| &argument.name == name)
        else {
            return Err(WbError::CliUnknownArgument {
                command: spec.id.clone(),
                argument: name.clone(),
            });
        };
        if given[index].is_some() {
            return Err(refused(name, "is given twice"));
        }
        given[index] = Some(value);
    }
    let mut words = vec![PROGRAM.to_owned(), spec.id.clone()];
    for (argument, value) in spec.arguments.iter().zip(given) {
        check_name(&argument.name)?;
        let Some(value) = value else {
            if argument.required {
                return Err(WbError::CliMissingArgument {
                    command: spec.id.clone(),
                    argument: argument.name.clone(),
                });
            }
            continue;
        };
        if value.contains('\0') {
            return Err(refused(
                &argument.name,
                "contains a NUL character, which no command line can carry",
            ));
        }
        if value.chars().any(is_hidden_or_control) {
            return Err(refused(
                &argument.name,
                "contains a control character, a direction mark or an invisible character; \
                 pasted into a terminal it could run more than the line shows",
            ));
        }
        if shell == Shell::PowerShell && value.contains('"') {
            return Err(refused(
                &argument.name,
                "contains a double quote, which Windows PowerShell 5.1 drops when it hands \
                 the value to a program, so the value would be split",
            ));
        }
        let option = format!("--{}", argument.name);
        match argument.kind {
            ArgumentKind::Switch => match value {
                "" | "true" => words.push(option),
                "false" => {}
                _ => {
                    return Err(refused(
                        &argument.name,
                        "is a switch; its value can only be empty, \"true\" or \"false\"",
                    ));
                }
            },
            ArgumentKind::Count if value.parse::<u64>().is_err() => {
                return Err(refused(
                    &argument.name,
                    "must be a whole number that is not negative",
                ));
            }
            ArgumentKind::Number if !value.parse::<f64>().is_ok_and(f64::is_finite) => {
                return Err(refused(
                    &argument.name,
                    "must be a number, written with a point, such as 0.7",
                ));
            }
            ArgumentKind::Input => {
                // Behind this mark nothing is read as the name of an argument.
                if value.starts_with('-') {
                    words.push("--".to_owned());
                }
                words.push(quote_argument(value, shell));
            }
            ArgumentKind::Count
            | ArgumentKind::Number
            | ArgumentKind::Text
            | ArgumentKind::Path => {
                words.push(option);
                words.push(quote_argument(value, shell));
            }
        }
    }
    Ok(words.join(" "))
}

fn refused(argument: &str, reason: &str) -> WbError {
    WbError::CliArgumentValue {
        argument: argument.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Names are plain words, so that they never need quotes: letters, digits, `_` and `-`,
/// not starting with `-`.
fn check_name(name: &str) -> Result<(), WbError> {
    let plain = !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if plain {
        Ok(())
    } else {
        Err(WbError::CliName {
            name: name.to_owned(),
        })
    }
}

/// The characters PowerShell treats as a single quote. Inside a single-quoted string each
/// of them is written twice.
const POWERSHELL_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];

/// `value` as one word of `shell`: as it is where nothing in it has a meaning to the shell,
/// otherwise in single quotes, inside which no shell expands anything.
///
/// A value is quoted when it is empty, starts with `-`, or holds any character outside a
/// small safe set; every character beyond ASCII is quoted, because PowerShell reads some of
/// them (typographic quotes and dashes) as its own syntax.
pub fn quote_argument(value: &str, shell: Shell) -> String {
    let safe = |c: char| {
        c.is_ascii_alphanumeric()
            || match shell {
                Shell::PowerShell => matches!(c, '_' | '-' | '.' | '/' | '\\' | ':' | '=' | '+'),
                Shell::Posix => {
                    matches!(c, '_' | '-' | '.' | '/' | ':' | '=' | '+' | ',' | '@' | '%')
                }
            }
    };
    if !value.is_empty() && !value.starts_with('-') && value.chars().all(safe) {
        return value.to_owned();
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for c in value.chars() {
        match shell {
            Shell::PowerShell if POWERSHELL_QUOTES.contains(&c) => {
                quoted.push(c);
                quoted.push(c);
            }
            Shell::Posix if c == '\'' => quoted.push_str("'\\''"),
            _ => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

/// What the window shows as the command line of an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandHint {
    /// The line to copy, and what the command is allowed to do.
    Line {
        /// The line, as [`cli_line`] writes it.
        text: String,
        /// What the command may do.
        level: CommandLevel,
    },
    /// The action exists only in the window: there is no command for it (F10).
    InterfaceOnly,
    /// The action has a command, but the core does not list it yet.
    NotOffered {
        /// The name of the command.
        command: &'static str,
    },
}

impl CommandHint {
    /// The note the window shows instead of a line, from
    /// [`action_texts`](crate::action_texts); `None` for a line.
    pub fn note(&self) -> Option<Msg> {
        match self {
            Self::Line { .. } => None,
            Self::InterfaceOnly => Some(Msg::new("command_line.interface_only")),
            Self::NotOffered { command } => Some(
                Msg::new("command_line.not_offered")
                    .with("command", Arg::Code((*command).to_owned())),
            ),
        }
    }
}

impl ActionRegistry {
    /// The command line of `id`, with `args` filled in by the window from what it shows
    /// (project folder, recipe, …), against the commands the core lists
    /// ([`Core::commands`](crate::Core::commands)). The errors are those of [`cli_line`].
    pub fn command_hint(
        &self,
        id: ActionId,
        commands: &[CommandSpec],
        args: &[(String, String)],
        shell: Shell,
    ) -> Result<CommandHint, WbError> {
        let Some(cli) = self.get(id).and_then(|spec| spec.cli) else {
            return Ok(CommandHint::InterfaceOnly);
        };
        let Some(spec) = commands.iter().find(|spec| spec.id == cli.command) else {
            return Ok(CommandHint::NotOffered {
                command: cli.command,
            });
        };
        Ok(CommandHint::Line {
            text: cli_line(spec, args, shell)?,
            level: spec.level,
        })
    }
}
