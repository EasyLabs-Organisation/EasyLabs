//! Why a tool call failed, and why a proposal was not stored or read. MCP reports these
//! inside the result of the call (`isError`), not as a JSON-RPC error.

use crate::{access::AccessError, error::ArgumentError};
use easylabs_ir::{LeftOver, PathError, ReadError};

/// Why a tool call failed. MCP reports these as a failed tool call (`isError`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    /// The command reports a failure in its own words.
    #[error("{message}")]
    Failed {
        /// What went wrong.
        message: String,
    },
    /// What the command was asked for does not exist.
    #[error("{what} was not found")]
    NotFound {
        /// What was asked for.
        what: String,
    },
    /// The command returned a report where a proposal was expected, or the other way.
    #[error("the command \"{tool}\" returned a {found} where a {expected} was expected")]
    WrongOutcome {
        /// The command.
        tool: String,
        /// What it returned.
        found: &'static str,
        /// What its level asks for.
        expected: &'static str,
    },
    /// The command returned a report with a member it does not declare
    /// ([`crate::ToolHandler::report_members`]); the report was not handed out. The member
    /// is not named, since its name may be data.
    #[error(
        "the command \"{tool}\" returned a report with a member it does not declare; the report \
         was not handed out"
    )]
    Undeclared {
        /// The command.
        tool: String,
    },
    /// The command broke off with a panic: a fault in the program, not in the call. What the
    /// panic said is not handed to the agent, since it may hold paths or data; the program
    /// finds it where its panics go.
    #[error("the command \"{tool}\" broke off with a fault in the program; nothing was stored")]
    Panicked {
        /// The command.
        tool: String,
    },
    /// The arguments were refused. The code is the code of the [`ArgumentError`].
    #[error(transparent)]
    Argument(#[from] ArgumentError),
    /// A file of the project could not be reached or read. The code is the code of the
    /// [`AccessError`].
    #[error(transparent)]
    Access(#[from] AccessError),
    /// A path was refused. The code is the code of the [`PathError`].
    #[error(transparent)]
    Path(#[from] PathError),
    /// A file could not be read. The code is the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The proposal could not be stored. The code is the code of the [`ProposalError`].
    #[error(transparent)]
    Proposal(#[from] ProposalError),
}

impl ToolError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Failed { .. } => "EL-MCP-301",
            Self::NotFound { .. } => "EL-MCP-302",
            Self::WrongOutcome { .. } => "EL-MCP-303",
            Self::Undeclared { .. } => "EL-MCP-304",
            Self::Panicked { .. } => "EL-MCP-305",
            Self::Argument(error) => error.code(),
            Self::Access(error) => error.code(),
            Self::Path(error) => error.code(),
            Self::Read(error) => error.code(),
            Self::Proposal(error) => error.code(),
        }
    }
}

/// Why a proposal was not stored, listed or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProposalError {
    /// The proposal breaks a rule of the format.
    #[error("the proposal is not valid: {reason}")]
    Invalid {
        /// The rule that is broken.
        reason: String,
    },
    /// A file the proposal refers to is no longer in the state the proposal expects.
    #[error("\"{path}\" has changed since the state the proposal refers to")]
    Stale {
        /// The file, inside the project folder.
        path: String,
    },
    /// The proposal is larger than the limit.
    #[error("the proposal is {found} bytes long, the limit is {limit}")]
    TooLarge {
        /// The size of the proposal.
        found: usize,
        /// The limit in bytes.
        limit: usize,
    },
    /// The proposal file has changed since the proposal was shown: it is not the one
    /// that was confirmed.
    #[error("the proposal \"{id}\" has changed since it was shown")]
    Changed {
        /// The id.
        id: String,
    },
    /// The proposal folder holds as many proposals or bytes as it may.
    #[error("the folder of the proposals is full: {detail}")]
    Full {
        /// Which limit is reached.
        detail: String,
    },
    /// No proposal with this id exists.
    #[error("there is no proposal \"{id}\"")]
    NotFound {
        /// The id, shortened.
        id: String,
    },
    /// The folder of the proposals could not be created or listed.
    #[error("the folder of the proposals cannot be used: {detail}")]
    Folder {
        /// What the operating system reported.
        detail: String,
    },
    /// The change of an accepted proposal tried to write a file the proposal does not refer
    /// to; nothing was written to it.
    #[error(
        "the change of the proposal tried to write \"{path}\", a file the proposal does not \
         refer to; nothing was written to it"
    )]
    NotATarget {
        /// The file, inside the project folder, shortened.
        path: String,
    },
    /// The change of an accepted proposal failed after it had written files, and these
    /// files could not be put back as they were: they hold what the change wrote, or what
    /// someone else wrote after it.
    #[error(
        "the change of the proposal failed, and these files it had written could not be put \
         back as they were: {}",
        paths.join(", ")
    )]
    NotRestored {
        /// The files, inside the project folder, shortened.
        paths: Vec<String>,
    },
    /// The change of an accepted proposal failed, and the proposal could not be put back
    /// into its folder: it cannot be accepted again.
    #[error(
        "the proposal \"{id}\" could not be put back after its change failed, so it cannot be \
         accepted again: {detail}"
    )]
    NotPutBack {
        /// The id.
        id: String,
        /// Why, naming files only inside the project folder.
        detail: String,
    },
    /// Another acceptance or storing of a proposal, or another program, kept the lock of
    /// the proposal folder for longer than this one waited; nothing was changed.
    #[error(
        "the folder of the proposals has been in use for more than {seconds} seconds; nothing \
         was changed"
    )]
    Busy {
        /// How long this one waited, in seconds.
        seconds: u64,
    },
    /// A path was refused. The code is the code of the [`PathError`].
    #[error(transparent)]
    Path(#[from] PathError),
    /// A file of the project could not be reached or read. The code is the code of the
    /// [`AccessError`].
    #[error(transparent)]
    Access(#[from] AccessError),
    /// A stored proposal is not valid JSON. The code is the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
}

impl ProposalError {
    /// The temporary file of the write of a proposal that failed, if the write could not
    /// remove it; [`easylabs_ir::remove_left_over`] removes it later.
    pub fn left_over(&self) -> Option<&LeftOver> {
        match self {
            Self::Path(PathError::Write(error)) => error.left_over(),
            _ => None,
        }
    }

    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid { .. } => "EL-MCP-401",
            Self::Stale { .. } => "EL-MCP-402",
            Self::TooLarge { .. } => "EL-MCP-403",
            Self::NotFound { .. } => "EL-MCP-404",
            Self::Folder { .. } => "EL-MCP-405",
            Self::Changed { .. } => "EL-MCP-406",
            Self::Full { .. } => "EL-MCP-407",
            Self::NotATarget { .. } => "EL-MCP-408",
            Self::NotRestored { .. } => "EL-MCP-409",
            Self::NotPutBack { .. } => "EL-MCP-410",
            Self::Busy { .. } => "EL-MCP-411",
            Self::Access(error) => error.code(),
            Self::Path(error) => error.code(),
            Self::Read(error) => error.code(),
        }
    }
}
