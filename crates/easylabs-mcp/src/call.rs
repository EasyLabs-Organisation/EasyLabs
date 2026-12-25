//! One tool call: its parameters, the run of the handler and the result MCP expects.

use crate::{
    answer::PROJECT_DATA,
    arguments::check_arguments,
    error::{ProtocolError, shorten},
    failure::ToolError,
    project::Project,
    settings::Settings,
    store::{Prepared, prepare},
    tools::{ToolHandler, ToolOutcome, ToolRequest, declared_only},
};
use easylabs_api::{CommandLevel, CommandSpec};
use serde_json::{Map, Value, json};

pub(crate) fn invalid_params(reason: &str) -> ProtocolError {
    ProtocolError::InvalidParams {
        reason: reason.to_owned(),
    }
}

/// Refuses a member of `params` that is not in `allowed`.
pub(crate) fn only_members(
    params: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), ProtocolError> {
    match params.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(member) => Err(invalid_params(&format!(
            "the member \"{}\" is not known",
            shorten(member)
        ))),
        None => Ok(()),
    }
}

/// The name and the raw arguments of a `tools/call`.
pub(crate) fn call_params(
    params: Option<Map<String, Value>>,
) -> Result<(String, Option<Value>), ProtocolError> {
    let params = params.ok_or_else(|| invalid_params("tools/call needs parameters"))?;
    only_members(&params, &["name", "arguments", "_meta"])?;
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_params("\"name\" has to be a string"))?
        .to_owned();
    let arguments = params.get("arguments").cloned();
    if arguments.as_ref().is_some_and(|value| !value.is_object()) {
        return Err(invalid_params("\"arguments\" has to be an object"));
    }
    Ok((name, arguments))
}

/// What a command delivered, once its kind is checked against its level.
pub(crate) enum Ran {
    /// The report of a command of the level read.
    Report(Map<String, Value>),
    /// The proposal of a command of the level propose, prepared but not stored yet.
    Proposal(Box<Prepared>),
}

/// Checks the arguments and runs the handler on the view of the project its declared kinds
/// allow ([`Project`]). A proposal is prepared through the same view, not stored: the
/// server stores it only once its answer is known to fit.
pub(crate) fn run_tool<H: ToolHandler>(
    spec: &CommandSpec,
    handler: &H,
    arguments: Option<&Value>,
    project: &Project,
    settings: &Settings,
    time: &str,
) -> Result<Ran, ToolError> {
    let arguments = check_arguments(spec, arguments, settings)?;
    let view = project.for_tool(handler.reveals(), settings);
    let request = ToolRequest {
        spec,
        arguments: &arguments,
        project: &view,
    };
    let outcome = handler.call(&request)?;
    match (spec.level, outcome) {
        (CommandLevel::Read, ToolOutcome::Report(report)) => {
            declared_only(spec, handler, &report)?;
            Ok(Ran::Report(report))
        }
        (CommandLevel::Propose, ToolOutcome::Proposal(draft)) => {
            let prepared = prepare(&view, settings, time.to_owned(), &spec.id, draft)?;
            Ok(Ran::Proposal(Box::new(prepared)))
        }
        (level, outcome) => Err(ToolError::WrongOutcome {
            tool: spec.id.clone(),
            found: outcome.kind(),
            expected: if level == CommandLevel::Propose {
                "proposal"
            } else {
                "report"
            },
        }),
    }
}

/// The result of a successful tool call, as structured content and as text: `said`, the
/// words of the server, and under [`PROJECT_DATA`] `data`, everything that comes from the
/// project or from a command that read it.
pub(crate) fn tool_success(said: Map<String, Value>, data: Map<String, Value>) -> Value {
    let mut report = said;
    report.insert(PROJECT_DATA.to_owned(), Value::Object(data));
    let report = Value::Object(report);
    json!({
        "content": [{"type": "text", "text": report.to_string()}],
        "structuredContent": report,
        "isError": false,
    })
}

/// The result of a failed tool call, which MCP reports inside the result. The message is of
/// the server or the command and may quote names of the project; the greeting says so.
pub(crate) fn tool_failure(error: &ToolError) -> Value {
    let message = error.to_string();
    json!({
        "content": [{"type": "text", "text": format!("{}: {message}", error.code())}],
        "structuredContent": {"code": error.code(), "message": message},
        "isError": true,
    })
}
