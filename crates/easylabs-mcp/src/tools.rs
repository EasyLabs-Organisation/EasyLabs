//! Tools come from the commands of a [`CommandRegistry`]: what a command handler has to
//! provide, and which commands an agent is offered.

use crate::{
    arguments::{Arguments, input_schema},
    failure::ToolError,
    project::Project,
    proposal::ProposalDraft,
    settings::{Disclosure, Settings},
};
use easylabs_api::{Caller, CommandLevel, CommandRegistry, CommandSpec};
use serde_json::{Map, Value, json};

/// The caller of every command the server hands out. It is the only caller the server
/// knows: an agent that may not execute.
pub(crate) const AGENT: Caller = Caller::Agent { may_execute: false };

/// What a command gets when an agent calls it.
#[derive(Debug, Clone, Copy)]
pub struct ToolRequest<'a> {
    /// The description of the command.
    pub spec: &'a CommandSpec,
    /// The checked arguments.
    pub arguments: &'a Arguments,
    /// The view of the project folder this command may read: no hidden entry unless it is
    /// released, no area of a kind the command does not declare. It only reads.
    pub project: &'a Project,
}

/// What a command returns.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    /// A description or figures, for a command of the level [`CommandLevel::Read`]. The
    /// server hands it out under [`crate::PROJECT_DATA`], since names and texts in it may
    /// be of anyone who wrote in the project.
    Report(Map<String, Value>),
    /// A proposed change, for a command of the level [`CommandLevel::Propose`]. The
    /// server stores it in the proposal folder; nothing else changes.
    Proposal(ProposalDraft),
}

impl ToolOutcome {
    /// The name of the kind, for messages.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Report(_) => "report",
            Self::Proposal(_) => "proposal",
        }
    }
}

/// What carries out a command for an agent: the handler type of the [`CommandRegistry`]
/// the server is built from.
///
/// A handler is code of the program, not of the agent. It decides what it reads through
/// the [`Project`] it is given, and it declares in [`ToolHandler::reveals`] every kind of
/// content beyond descriptions and figures it may return; the server offers it only when
/// all of these kinds are released.
///
/// A command of the level read also declares the members its report may hold
/// ([`ToolHandler::report_members`]). One that declares none is not offered, since what it
/// would show is not known; a report with a member it does not declare is not handed out.
pub trait ToolHandler {
    /// The kinds of content the command may return beyond descriptions and figures.
    fn reveals(&self) -> &[Disclosure] {
        &[]
    }

    /// The names of the members a report of the command may hold, every one of them; a
    /// checksum, a size or a flag that a file exists is a member like any other. `None`
    /// (the default) declares nothing: a command of the level read is then not offered.
    fn report_members(&self) -> Option<&[&str]> {
        None
    }

    /// Carries out the command.
    ///
    /// A panic fails this call with [`ToolError::Panicked`], and the session goes on with
    /// the same handler: what the handler shares with other calls has to stay usable, as
    /// with a lock that a panic poisons.
    fn call(&self, request: &ToolRequest<'_>) -> Result<ToolOutcome, ToolError>;
}

impl<T: ToolHandler + ?Sized> ToolHandler for Box<T> {
    fn reveals(&self) -> &[Disclosure] {
        (**self).reveals()
    }

    fn report_members(&self) -> Option<&[&str]> {
        (**self).report_members()
    }

    fn call(&self, request: &ToolRequest<'_>) -> Result<ToolOutcome, ToolError> {
        (**self).call(request)
    }
}

/// Refuses a report of the command `spec` with a member `handler` does not declare. The
/// refusal does not name the member: its name may be data.
pub(crate) fn declared_only<H: ToolHandler>(
    spec: &CommandSpec,
    handler: &H,
    report: &Map<String, Value>,
) -> Result<(), ToolError> {
    let members = handler.report_members().unwrap_or_default();
    if report.keys().all(|key| members.contains(&key.as_str())) {
        Ok(())
    } else {
        Err(ToolError::Undeclared {
            tool: spec.id.clone(),
        })
    }
}

/// The handler of the tool `name` if it is offered to an agent: the command exists, has
/// the level read or propose, the registry hands it to [`AGENT`] through `authorize`, every
/// kind of content it reveals is released, and a command of the level read declares the
/// members of its report.
pub(crate) fn offered_tool<'r, H: ToolHandler>(
    registry: &'r CommandRegistry<H>,
    settings: &Settings,
    name: &str,
) -> Option<(&'r CommandSpec, &'r H)> {
    let command = registry.authorize(name, AGENT).ok()?;
    let handler = command.handler();
    let level_ok = match command.spec.level {
        CommandLevel::Read => handler.report_members().is_some(),
        CommandLevel::Propose => true,
        _ => false,
    };
    let released = handler
        .reveals()
        .iter()
        .all(|kind| settings.is_released(*kind));
    (level_ok && released).then_some((&command.spec, handler))
}

/// The descriptions of every offered tool, ordered by name.
pub(crate) fn offered_specs<'r, H: ToolHandler>(
    registry: &'r CommandRegistry<H>,
    settings: &Settings,
) -> Vec<&'r CommandSpec> {
    registry
        .permitted(AGENT)
        .filter_map(|spec| offered_tool(registry, settings, &spec.id).map(|(spec, _)| spec))
        .collect()
}

/// The entry of a tool in the answer to `tools/list`.
pub(crate) fn tool_entry(spec: &CommandSpec) -> Value {
    let read = spec.level == CommandLevel::Read;
    json!({
        "name": spec.id,
        "title": spec.title,
        "description": if read {
            spec.summary.clone()
        } else {
            format!(
                "{} Stores a proposal for a person to review; it changes nothing in the project.",
                spec.summary
            )
        },
        "inputSchema": input_schema(spec),
        "annotations": {
            "readOnlyHint": read,
            "destructiveHint": false,
            "idempotentHint": read,
            "openWorldHint": false,
        },
    })
}
