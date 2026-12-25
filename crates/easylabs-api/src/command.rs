//! The command registry: one list of everything EasyLabs can be told to do.
//!
//! Menu, shortcuts, command palette, command line and the agent interface all read this
//! list, so a command exists once and is allowed or refused by one rule.

use easylabs_ir::check_identifier;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// What a command is allowed to do, in rising order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandLevel {
    /// The command only reads.
    Read,
    /// The command prepares a change that takes effect when a person accepts it.
    Propose,
    /// The command changes the project or starts a job.
    Execute,
}

impl fmt::Display for CommandLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Read => "read",
            Self::Propose => "propose",
            Self::Execute => "execute",
        })
    }
}

/// Who asks for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Caller {
    /// A person, through the window or the command line. A person may run every command.
    Person,
    /// An agent, through the agent interface. An agent may read and propose; it may
    /// execute only where the project has switched that on.
    Agent {
        /// Whether the project allows agents to execute.
        may_execute: bool,
    },
}

impl Caller {
    /// Whether this caller may run a command of `level`.
    pub fn permits(self, level: CommandLevel) -> bool {
        match self {
            Self::Person => true,
            Self::Agent { may_execute } => level < CommandLevel::Execute || may_execute,
        }
    }
}

impl fmt::Display for Caller {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Person => "a person",
            Self::Agent { .. } => "an agent",
        })
    }
}

/// The kind of value an argument of a command takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArgumentKind {
    /// Text.
    Text,
    /// A whole number that is not negative.
    Count,
    /// A path to a file or folder.
    Path,
    /// A number, also one with a decimal point.
    Number,
    /// A switch: present or absent, without a value.
    Switch,
    /// Text the command is about. On the command line it has no name and stands on its own
    /// after every other argument, so a command has at most one and lists it last.
    Input,
}

/// One argument of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentSpec {
    /// The name, an identifier; on the command line it becomes `--<name>`, except for
    /// [`ArgumentKind::Input`].
    pub name: String,
    /// The kind of value.
    pub kind: ArgumentKind,
    /// Whether the command cannot run without it. A switch is never required.
    pub required: bool,
    /// One sentence for the help text.
    pub summary: String,
}

/// The description of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// The name, an identifier; on the command line it is the subcommand.
    pub id: String,
    /// What the command is allowed to do.
    pub level: CommandLevel,
    /// A short name for menus.
    pub title: String,
    /// One sentence for the help text.
    pub summary: String,
    /// The arguments, in the order the help text lists them.
    pub arguments: Vec<ArgumentSpec>,
}

/// A command with the handler that carries it out.
///
/// Only [`CommandRegistry::authorize`] hands one out, after it has checked the right of the
/// caller; there is no other way from outside the registry to the handler. A command can
/// neither be built nor taken apart outside this crate:
///
/// ```compile_fail
/// let command = easylabs_api::Command { spec: todo!(), handler: () };
/// ```
///
/// ```compile_fail
/// fn steal(command: &easylabs_api::Command<u8>) -> u8 {
///     command.handler
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command<Handler> {
    /// What the command is.
    pub spec: CommandSpec,
    /// What carries it out. The registry does not look inside.
    handler: Handler,
}

impl<Handler> Command<Handler> {
    /// What carries the command out.
    pub fn handler(&self) -> &Handler {
        &self.handler
    }
}

/// Why a command was not registered or not handed out. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// A command with this id is registered already.
    #[error("the command \"{command}\" is registered already")]
    Duplicate {
        /// The repeated id.
        command: String,
    },
    /// The description of the command breaks a rule.
    #[error("the description of the command \"{command}\" is not valid: {reason}")]
    InvalidSpec {
        /// The id of the command, as it was given.
        command: String,
        /// The rule that is broken.
        reason: String,
    },
    /// No command with this id is registered.
    #[error("the command \"{command}\" is not known")]
    Unknown {
        /// The id that was asked for.
        command: String,
    },
    /// The caller may not run a command of this level.
    #[error(
        "the command \"{command}\" needs the right to {level}, which {caller} does not have \
         in this project"
    )]
    NotPermitted {
        /// The command.
        command: String,
        /// The level of the command.
        level: CommandLevel,
        /// Who asked.
        caller: Caller,
    },
}

impl CommandError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Duplicate { .. } => "EL-API-501",
            Self::InvalidSpec { .. } => "EL-API-502",
            Self::Unknown { .. } => "EL-API-503",
            Self::NotPermitted { .. } => "EL-API-504",
        }
    }
}

/// Every command of a program, under its id.
///
/// The registry is generic over the handler, so that it does not depend on what a command
/// needs to run: the crate that owns the commands chooses that type.
#[derive(Debug)]
pub struct CommandRegistry<Handler> {
    commands: BTreeMap<String, Command<Handler>>,
}

impl<Handler> Default for CommandRegistry<Handler> {
    fn default() -> Self {
        Self {
            commands: BTreeMap::new(),
        }
    }
}

impl<Handler> CommandRegistry<Handler> {
    /// A registry without commands.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a command.
    ///
    /// Refused are an id that is taken, an id or argument name that is not an identifier,
    /// an empty title or summary, an argument listed twice, a required switch and an input
    /// that is not the last argument. A refused command changes nothing.
    pub fn register(&mut self, spec: CommandSpec, handler: Handler) -> Result<(), CommandError> {
        check_spec(&spec)?;
        if self.commands.contains_key(&spec.id) {
            return Err(CommandError::Duplicate { command: spec.id });
        }
        self.commands
            .insert(spec.id.clone(), Command { spec, handler });
        Ok(())
    }

    /// The description of the command with this id.
    ///
    /// It hands out no handler; that takes [`CommandRegistry::authorize`]:
    ///
    /// ```compile_fail
    /// let registry = easylabs_api::CommandRegistry::<u8>::new();
    /// let handler = registry.get("run").map(|command| command.handler());
    /// ```
    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.get(id).map(|command| &command.spec)
    }

    /// The description of every command, ordered by id.
    pub fn specs(&self) -> impl Iterator<Item = &CommandSpec> {
        self.commands.values().map(|command| &command.spec)
    }

    /// The description of every command `caller` may run, ordered by id.
    pub fn permitted(&self, caller: Caller) -> impl Iterator<Item = &CommandSpec> {
        self.specs().filter(move |spec| caller.permits(spec.level))
    }

    /// The number of commands.
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Whether no command is registered.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Hands out the command with this id if `caller` may run it. Every interface gets its
    /// commands through this method, so the rule is applied in one place.
    pub fn authorize(&self, id: &str, caller: Caller) -> Result<&Command<Handler>, CommandError> {
        let command = self.commands.get(id).ok_or_else(|| CommandError::Unknown {
            command: id.to_owned(),
        })?;
        if caller.permits(command.spec.level) {
            Ok(command)
        } else {
            Err(CommandError::NotPermitted {
                command: id.to_owned(),
                level: command.spec.level,
                caller,
            })
        }
    }
}

fn check_spec(spec: &CommandSpec) -> Result<(), CommandError> {
    let invalid = |reason: String| CommandError::InvalidSpec {
        command: spec.id.clone(),
        reason,
    };
    let identifier = |what: &str, name: &str| {
        check_identifier(name, usize::MAX).map_err(|fault| {
            invalid(format!(
                "the {what} \"{name}\" is not an identifier: {fault}"
            ))
        })
    };
    identifier("id", &spec.id)?;
    if spec.title.trim().is_empty() {
        return Err(invalid("the title is empty".to_owned()));
    }
    if spec.summary.trim().is_empty() {
        return Err(invalid("the summary is empty".to_owned()));
    }
    let mut names = BTreeSet::new();
    for (place, argument) in spec.arguments.iter().enumerate() {
        identifier("argument name", &argument.name)?;
        if !names.insert(argument.name.as_str()) {
            return Err(invalid(format!(
                "the argument \"{}\" is listed twice",
                argument.name
            )));
        }
        if argument.kind == ArgumentKind::Switch && argument.required {
            return Err(invalid(format!(
                "the argument \"{}\" is a switch and cannot be required",
                argument.name
            )));
        }
        if argument.kind == ArgumentKind::Input && place + 1 != spec.arguments.len() {
            return Err(invalid(format!(
                "the argument \"{}\" is an input and has to be the last one",
                argument.name
            )));
        }
    }
    Ok(())
}
