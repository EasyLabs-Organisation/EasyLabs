//! The errors of this crate. Every kind has a stable code `EL-MCP-<NNN>`; an error that
//! wraps an error of another crate reports the code of the inner error.

use crate::text::is_deceptive;
use easylabs_ir::{PREVIEW_CHARACTERS, PathError, ReadError};
use std::time::Duration;

/// Text from a message, shortened to [`PREVIEW_CHARACTERS`] characters and with every
/// character that deceives a display ([`crate::text`]) written as an escape, so that it can
/// be shown in an error.
pub(crate) fn shorten(text: &str) -> String {
    let mut shown = String::new();
    for (index, character) in text.chars().enumerate() {
        if index == PREVIEW_CHARACTERS {
            shown.push('…');
            break;
        }
        if is_deceptive(character) {
            shown.extend(character.escape_default());
        } else {
            shown.push(character);
        }
    }
    shown
}

/// Why a server could not be set up.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SetupError {
    /// The settings break a rule.
    #[error("the settings of the server are not valid: {reason}")]
    Settings {
        /// The rule that is broken.
        reason: String,
    },
    /// The project folder cannot be opened.
    #[error("the project folder cannot be opened: {detail}")]
    ProjectFolder {
        /// What the operating system reported.
        detail: String,
    },
}

impl SetupError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Settings { .. } => "EL-MCP-001",
            Self::ProjectFolder { .. } => "EL-MCP-002",
        }
    }
}

/// Why the transport stopped: reading the input or writing the output failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// The input could not be read.
    #[error("the input could not be read: {detail}")]
    Read {
        /// What the operating system reported.
        detail: String,
    },
    /// The output could not be written.
    #[error("the output could not be written: {detail}")]
    Write {
        /// What the operating system reported.
        detail: String,
    },
    /// A step of the session took longer than its deadline, so the session was stopped
    /// ([`crate::Server::serve_within`]).
    #[error(
        "the session was stopped: {step} took longer than {} ms{}",
        limit.as_millis(),
        after.as_ref().map(|after| format!("; when it returned, it reported: {after}")).unwrap_or_default()
    )]
    Overdue {
        /// The step that took too long.
        step: SessionStep,
        /// Its deadline.
        limit: Duration,
        /// What the step reported when it returned after the deadline, if it failed: as a
        /// rule a consequence of the stop.
        after: Option<String>,
    },
}

impl TransportError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "EL-MCP-011",
            Self::Write { .. } => "EL-MCP-012",
            Self::Overdue { .. } => "EL-MCP-013",
        }
    }
}

/// A step of a session, each with a deadline of its own ([`crate::Deadlines`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionStep {
    /// Waiting until the next message is complete, or the input ends.
    Waiting,
    /// Handling one message, the command it calls included.
    Handling,
    /// Writing one answer.
    Writing,
}

impl std::fmt::Display for SessionStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Waiting => "waiting for a message",
            Self::Handling => "handling a message",
            Self::Writing => "writing an answer",
        })
    }
}

/// Why a message was answered with a JSON-RPC error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// The line is longer than the limit.
    #[error("the message is longer than {limit} bytes")]
    LineTooLong {
        /// The limit in bytes.
        limit: usize,
    },
    /// The line is not UTF-8.
    #[error("the message is not UTF-8")]
    NotUtf8,
    /// Arrays and objects are nested deeper than the limit.
    #[error("the message is nested deeper than {limit} levels")]
    TooDeep {
        /// The limit in levels.
        limit: usize,
    },
    /// The line is not one valid JSON document. The code is the code of the
    /// [`ReadError`].
    #[error(transparent)]
    Json(#[from] ReadError),
    /// The message is a JSON array: a batch, which this protocol does not have.
    #[error("batches are not supported; send one message per line")]
    Batch,
    /// The message is not a request or a notification.
    #[error("the message is not a valid request: {reason}")]
    InvalidRequest {
        /// The rule that is broken.
        reason: String,
    },
    /// The method is not known.
    #[error("the method \"{method}\" is not known")]
    UnknownMethod {
        /// The method, shortened.
        method: String,
    },
    /// The parameters of the method are not valid.
    #[error("the parameters are not valid: {reason}")]
    InvalidParams {
        /// The rule that is broken.
        reason: String,
    },
    /// A method other than `initialize` or `ping` came before `initialize`.
    #[error("the session is not initialized; send \"initialize\" first")]
    NotInitialized,
    /// `initialize` came a second time.
    #[error("the session is initialized already")]
    AlreadyInitialized,
    /// No tool of this name is offered.
    #[error("unknown tool: {name}")]
    UnknownTool {
        /// The name, shortened.
        name: String,
    },
    /// The session has used all the tool calls it may make.
    #[error("the session may make at most {limit} tool calls")]
    CallLimit {
        /// The limit.
        limit: u64,
    },
    /// The session has sent all the messages it may send; the server ends the session.
    #[error("the session may send at most {limit} messages; the session ends")]
    MessageLimit {
        /// The limit.
        limit: u64,
    },
    /// The audit log holds as many entries as it may; the call is refused unrecorded,
    /// until the program takes the entries out ([`crate::Server::take_audit`]).
    #[error("the audit log is full with {limit} entries; the call is refused")]
    AuditFull {
        /// The limit.
        limit: usize,
    },
    /// The answer would be longer than the limit. The error has a fixed form, so that it
    /// fits the limit itself; the audit log records the size of the answer.
    #[error("the answer would be longer than the limit of {limit} bytes")]
    ResponseTooLarge {
        /// The limit in bytes.
        limit: usize,
    },
    /// The server could not write its answer.
    #[error("the server could not write its answer: {detail}")]
    Internal {
        /// What went wrong.
        detail: String,
    },
}

impl ProtocolError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::LineTooLong { .. } => "EL-MCP-101",
            Self::NotUtf8 => "EL-MCP-102",
            Self::TooDeep { .. } => "EL-MCP-103",
            Self::Json(error) => error.code(),
            Self::Batch => "EL-MCP-104",
            Self::InvalidRequest { .. } => "EL-MCP-105",
            Self::UnknownMethod { .. } => "EL-MCP-106",
            Self::InvalidParams { .. } => "EL-MCP-107",
            Self::NotInitialized => "EL-MCP-108",
            Self::AlreadyInitialized => "EL-MCP-109",
            Self::UnknownTool { .. } => "EL-MCP-110",
            Self::CallLimit { .. } => "EL-MCP-111",
            Self::MessageLimit { .. } => "EL-MCP-112",
            Self::ResponseTooLarge { .. } => "EL-MCP-113",
            Self::Internal { .. } => "EL-MCP-114",
            Self::AuditFull { .. } => "EL-MCP-115",
        }
    }

    /// The JSON-RPC error code the answer carries.
    ///
    /// `-32700` parse error, `-32600` invalid request, `-32601` method not found, `-32602`
    /// invalid params (also an unknown tool, as MCP asks), `-32603` internal error, and
    /// `-32000` for a limit of the session.
    pub fn rpc_code(&self) -> i64 {
        match self {
            Self::LineTooLong { .. } | Self::NotUtf8 | Self::TooDeep { .. } | Self::Json(_) => {
                -32700
            }
            Self::Batch
            | Self::InvalidRequest { .. }
            | Self::NotInitialized
            | Self::AlreadyInitialized => -32600,
            Self::UnknownMethod { .. } => -32601,
            Self::InvalidParams { .. } | Self::UnknownTool { .. } => -32602,
            Self::CallLimit { .. } | Self::MessageLimit { .. } | Self::AuditFull { .. } => -32000,
            Self::ResponseTooLarge { .. } | Self::Internal { .. } => -32603,
        }
    }
}

/// Why the arguments of a tool call were refused. MCP reports these as a failed tool
/// call (`isError`), not as a JSON-RPC error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// `arguments` is not a JSON object.
    #[error("the arguments are not a JSON object")]
    NotAnObject,
    /// An argument the tool does not have.
    #[error("the tool has no argument \"{name}\"")]
    UnknownField {
        /// The name, shortened.
        name: String,
    },
    /// A required argument is missing.
    #[error("the argument \"{name}\" is required")]
    Missing {
        /// The name of the argument.
        name: String,
    },
    /// An argument has the wrong kind of value.
    #[error("the argument \"{name}\" has to be {expected}")]
    WrongType {
        /// The name of the argument.
        name: String,
        /// What it has to be.
        expected: &'static str,
    },
    /// A text argument is longer than the limit.
    #[error("the argument \"{name}\" is longer than {limit} bytes")]
    TextTooLong {
        /// The name of the argument.
        name: String,
        /// The limit in bytes.
        limit: usize,
    },
    /// A path names a hidden file or folder (a part that starts with `.`), which is not
    /// released in the settings.
    #[error("the argument \"{name}\" names a hidden file or folder, which is not released")]
    HiddenPath {
        /// The name of the argument.
        name: String,
    },
    /// A path is not a path inside the project folder. The code is the code of the
    /// [`PathError`].
    #[error("the argument \"{name}\": {source}")]
    Path {
        /// The name of the argument.
        name: String,
        /// Why the path was refused. Boxed, so that every `Result` with this error stays
        /// small.
        source: Box<PathError>,
    },
}

impl ArgumentError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAnObject => "EL-MCP-201",
            Self::UnknownField { .. } => "EL-MCP-202",
            Self::Missing { .. } => "EL-MCP-203",
            Self::WrongType { .. } => "EL-MCP-204",
            Self::TextTooLong { .. } => "EL-MCP-205",
            Self::HiddenPath { .. } => "EL-MCP-206",
            Self::Path { source, .. } => source.code(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::failure::{ProposalError, ToolError};

    #[test]
    fn shorten_cuts_long_text_and_escapes_control_characters() {
        let long = "a".repeat(PREVIEW_CHARACTERS + 10);
        assert_eq!(shorten(&long).chars().count(), PREVIEW_CHARACTERS + 1);
        assert_eq!(shorten("a\nb"), "a\\nb");
    }

    #[test]
    fn wrapped_errors_report_the_inner_code() {
        let inner = ReadError::Syntax {
            detail: String::new(),
        };
        assert_eq!(ProtocolError::Json(inner.clone()).code(), inner.code());
        assert_eq!(ToolError::Read(inner.clone()).code(), inner.code());
        assert_eq!(ProposalError::Read(inner.clone()).code(), inner.code());
    }
}
