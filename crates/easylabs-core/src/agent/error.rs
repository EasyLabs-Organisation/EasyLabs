//! Why agents cannot work with a project, or a proposal of one was not carried out.

use crate::CoreError;
use easylabs_ir::LeftOver;
use easylabs_mcp::{ProposalError, SetupError, TransportError};

/// Why agents cannot work with a project, or a proposal of one was not carried out. An error
/// of `easylabs-mcp` keeps its code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    /// The person has not opened the project to agents, or has closed it again.
    #[error(
        "this project is not open to agents: nobody on this computer has allowed it. It is \
         opened in the window, in the settings under \"Agents\", or with \"easylabs \
         open-to-agents --project <folder>\""
    )]
    Closed,
    /// The change of an accepted proposal could not be made. What it had written was undone;
    /// `after` says what of that failed too.
    #[error(
        "the change of the proposal could not be made: {reason}{}",
        undone(after)
    )]
    ChangeFailed {
        /// Why, with the code of the reason.
        reason: String,
        /// What could not be put back as it was: the files, the proposal. Usually empty.
        after: Vec<ProposalError>,
    },
    /// The proposal asks for something EasyLabs does not do for a proposal.
    #[error("the proposal asks for a change EasyLabs does not make: {reason}")]
    OtherChange {
        /// What is wrong with the change.
        reason: String,
    },
    /// What agents may see was changed since it was shown to the person who now changes it.
    #[error(
        "what agents may see of this project was changed meanwhile, in another window or on the \
         command line; nothing was changed now"
    )]
    AccessChanged,
    /// The server could not be set up. The code is the server's.
    #[error(transparent)]
    Setup(#[from] SetupError),
    /// The session with the agent broke off. The code is the server's.
    #[error(transparent)]
    Session(#[from] TransportError),
    /// A proposal could not be read, accepted or rejected. The code is that of the reason.
    /// Boxed, so that every `Result` with an error stays small.
    #[error(transparent)]
    Proposal(Box<ProposalError>),
}

/// How the undoing of a change ended, as the rest of a sentence.
fn undone(after: &[ProposalError]) -> String {
    if after.is_empty() {
        return "; every file is as it was, and the proposal can be decided on again".to_owned();
    }
    after.iter().map(|error| format!("; {error}")).collect()
}

impl From<ProposalError> for AgentError {
    fn from(error: ProposalError) -> Self {
        Self::Proposal(Box::new(error))
    }
}

impl From<ProposalError> for CoreError {
    fn from(error: ProposalError) -> Self {
        Self::Agent(error.into())
    }
}

impl AgentError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Closed => "EL-CORE-161",
            // What could not be put back matters more than why the change failed.
            Self::ChangeFailed { after, .. } => {
                after.first().map_or("EL-CORE-162", ProposalError::code)
            }
            Self::OtherChange { .. } => "EL-CORE-163",
            Self::AccessChanged => "EL-CORE-164",
            Self::Setup(error) => error.code(),
            Self::Session(error) => error.code(),
            Self::Proposal(error) => error.code(),
        }
    }

    /// The temporary file that stays after this error, if one does.
    pub(crate) fn left_over(&self) -> Option<&LeftOver> {
        match self {
            Self::Proposal(error) => error.left_over(),
            _ => None,
        }
    }

    /// Every text of the error that may hold a path of the machine. An error about a
    /// proposal names files by their path inside the project only.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::ChangeFailed { reason, .. } | Self::OtherChange { reason } => vec![reason],
            Self::Setup(SetupError::ProjectFolder { detail })
            | Self::Session(TransportError::Read { detail } | TransportError::Write { detail }) => {
                vec![detail]
            }
            Self::Closed
            | Self::AccessChanged
            | Self::Setup(SetupError::Settings { .. })
            | Self::Session(TransportError::Overdue { .. })
            | Self::Proposal(_) => Vec::new(),
        }
    }
}
