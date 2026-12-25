//! The stable codes of [`RemoteError`] and small helpers to make errors.

use crate::RemoteError;
use std::{fmt, io::ErrorKind};

/// The reasons of a download that gave up because the connection broke again and again. The
/// partial copy stays, so the download can go on later: a run that is followed treats them
/// like any other broken connection.
pub(crate) const DOWNLOAD_BROKE_TOO_OFTEN: &str = "the download broke off more often than allowed";
pub(crate) const DOWNLOAD_WITHOUT_PROGRESS: &str =
    "the download stopped without progress as often as the retry policy allows";

/// The reason of a download that was refused before its first byte, because the file is larger
/// than [`RemoteRuntime::limit_downloads`](crate::RemoteRuntime::limit_downloads) allows.
pub(crate) const DOWNLOAD_TOO_LARGE: &str = "the file on the machine is larger than a file of \
                                             this run can be, or than the free space of this \
                                             computer";

impl RemoteError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ClientNotConfigured { .. } => "EL-REMOTE-001",
            Self::NotSignedIn => "EL-REMOTE-002",
            Self::ConsentDenied => "EL-REMOTE-003",
            Self::SignInExpired => "EL-REMOTE-004",
            Self::SignInFailed { .. } => "EL-REMOTE-005",
            Self::SignInTimedOut => "EL-REMOTE-006",
            Self::TokenStore { .. } => "EL-REMOTE-007",
            Self::NotEligible => "EL-REMOTE-010",
            Self::NoCapacity { .. } => "EL-REMOTE-011",
            Self::QuotaExhausted { .. } => "EL-REMOTE-012",
            Self::TooManyMachines { .. } => "EL-REMOTE-013",
            Self::RuntimeRefused { .. } => "EL-REMOTE-014",
            Self::RateLimited { .. } => "EL-REMOTE-015",
            Self::MachineGone => "EL-REMOTE-016",
            Self::PermissionDenied { .. } => "EL-REMOTE-017",
            Self::Unavailable { .. } => "EL-REMOTE-018",
            Self::Api { .. } => "EL-REMOTE-019",
            Self::Network { .. } => "EL-REMOTE-020",
            Self::TimedOut { .. } => "EL-REMOTE-021",
            Self::Cancelled => "EL-REMOTE-022",
            Self::Insecure { .. } => "EL-REMOTE-023",
            Self::Limits { .. } => "EL-REMOTE-024",
            Self::RemoteFileMissing => "EL-REMOTE-030",
            Self::Transfer { .. } => "EL-REMOTE-031",
            Self::ChecksumMismatch => "EL-REMOTE-032",
            Self::LocalFile { .. } => "EL-REMOTE-033",
            Self::InvalidRemotePath { .. } => "EL-REMOTE-034",
            Self::InvalidArgument { .. } => "EL-REMOTE-040",
            Self::CommandFailed { .. } => "EL-REMOTE-041",
            Self::KernelGone => "EL-REMOTE-042",
            Self::Protocol { .. } => "EL-REMOTE-043",
            Self::Disconnected { .. } => "EL-REMOTE-044",
            Self::Worker { .. } => "EL-REMOTE-050",
            Self::Events { .. } => "EL-REMOTE-051",
            Self::GaveUp { .. } => "EL-REMOTE-052",
            Self::RunStopped { .. } => "EL-REMOTE-053",
            Self::RunMayBeActive { .. } => "EL-REMOTE-054",
            Self::MachineRequestWithdrawn { .. } => "EL-REMOTE-055",
            Self::MachineMayExist { .. } => "EL-REMOTE-056",
            Self::SignedOutLocallyOnly { .. } => "EL-REMOTE-057",
            Self::EventsContradict { .. } => "EL-REMOTE-058",
            Self::RunFilesLeft { .. } => "EL-REMOTE-059",
            Self::SshClientUnavailable { .. } => "EL-REMOTE-100",
            Self::InvalidTarget { .. } => "EL-REMOTE-101",
            Self::HostKeyUnknown => "EL-REMOTE-102",
            Self::HostKeyChanged => "EL-REMOTE-103",
            Self::AuthRejected { .. } => "EL-REMOTE-104",
            Self::PasswordRequired => "EL-REMOTE-105",
            Self::WorkDirNotWritable => "EL-REMOTE-106",
            Self::UnsupportedSystem { .. } => "EL-REMOTE-107",
            Self::SshConfigFileRefused => "EL-REMOTE-108",
            Self::SshClientRefused { .. } => "EL-REMOTE-109",
            Self::SshClientUnproven { .. } => "EL-REMOTE-110",
            Self::LetGo => "EL-REMOTE-111",
        }
    }

    /// Whether a new connection may help: the network or the connection to a command broke,
    /// or a time limit was reached while waiting for an answer.
    pub fn is_connection_problem(&self) -> bool {
        matches!(
            self,
            Self::Network { .. } | Self::Disconnected { .. } | Self::TimedOut { .. }
        )
    }

    /// Whether this computer could not get into the machine: its key or the login was not
    /// accepted, the key file is gone, or the client could not be started.
    fn is_login_problem(&self) -> bool {
        matches!(
            self,
            Self::HostKeyUnknown
                | Self::HostKeyChanged
                | Self::AuthRejected { .. }
                | Self::PasswordRequired
                | Self::InvalidTarget { .. }
                | Self::SshClientUnavailable { .. }
        )
    }

    /// Whether a run that is followed was only lost from sight: the connection broke, the
    /// machine did not let this computer in again, or a download gave up after breaks. Such
    /// an error says nothing about the run, which goes on without a connection.
    pub(crate) fn is_break(&self) -> bool {
        self.is_connection_problem()
            || self.is_login_problem()
            || match self {
                Self::KernelGone => true,
                Self::Transfer { reason } => {
                    *reason == DOWNLOAD_BROKE_TOO_OFTEN || *reason == DOWNLOAD_WITHOUT_PROGRESS
                }
                _ => false,
            }
    }

    /// Whether this computer failed: a file here could not be read or written, for example
    /// because the disk is full. Such an error says nothing about a run on the machine.
    pub(crate) fn is_failure_here(&self) -> bool {
        matches!(self, Self::LocalFile { .. })
    }

    /// Whether the call ended because it was cancelled: [`RemoteError::Cancelled`], or one
    /// of the kinds that say what a cancelled call left behind (a machine request given up,
    /// a run stopped or maybe still going, a sign-out only on this computer) with the
    /// cancel as their cause.
    pub fn is_cancelled(&self) -> bool {
        match self {
            Self::Cancelled => true,
            Self::RunStopped { cause }
            | Self::RunMayBeActive { cause, .. }
            | Self::MachineRequestWithdrawn { cause, .. }
            | Self::MachineMayExist { cause, .. }
            | Self::SignedOutLocallyOnly { cause } => **cause == Self::Cancelled,
            // The cause may itself say that the run was stopped because of the cancel.
            Self::RunFilesLeft { cause } => cause.is_cancelled(),
            _ => false,
        }
    }

    /// This error as the end of a call that was cancelled: [`RemoteError::Cancelled`],
    /// unless it says what the call left behind (see [`RemoteError::is_cancelled`]); then
    /// it keeps its kind, with the cancel as its cause.
    pub(crate) fn after_cancel(self) -> Self {
        let cancelled = || Box::new(Self::Cancelled);
        match self {
            Self::RunStopped { .. } => Self::RunStopped { cause: cancelled() },
            Self::RunMayBeActive { stop, .. } => Self::RunMayBeActive {
                cause: cancelled(),
                stop,
            },
            Self::MachineRequestWithdrawn { machine, .. } => Self::MachineRequestWithdrawn {
                cause: cancelled(),
                machine,
            },
            Self::MachineMayExist {
                machine, release, ..
            } => Self::MachineMayExist {
                cause: cancelled(),
                machine,
                release,
            },
            Self::SignedOutLocallyOnly { .. } => Self::SignedOutLocallyOnly { cause: cancelled() },
            Self::RunFilesLeft { cause } => Self::RunFilesLeft {
                cause: Box::new(cause.after_cancel()),
            },
            _ => Self::Cancelled,
        }
    }

    /// A local file could not be used: `reason`, and the kind of the system error.
    pub(crate) fn local(reason: &'static str, error: &std::io::Error) -> Self {
        Self::LocalFile {
            reason,
            kind: Some(error.kind()),
        }
    }

    /// The other side sent something unexpected: `what`.
    pub(crate) fn protocol(what: &'static str) -> Self {
        Self::Protocol { what }
    }
}

/// The debug output: code and message. Both hold no free text.
impl fmt::Debug for RemoteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "RemoteError({}: {self})", self.code())
    }
}

/// ` (the system reports: <kind>)`, or nothing.
pub(crate) fn io_kind(kind: &Option<ErrorKind>) -> String {
    kind.map(|kind| format!(" (the system reports: {kind})"))
        .unwrap_or_default()
}

/// The last secured state of a run in words, for [`RemoteError::EventsContradict`].
pub(crate) fn secured(last_step: Option<u64>, last_checkpoint_step: Option<u64>) -> String {
    match (last_step, last_checkpoint_step) {
        (None, _) => "no event of the run is secured yet".to_owned(),
        (Some(step), None) => format!("secured are the events up to step {step}, no checkpoint"),
        (Some(step), Some(checkpoint)) => {
            format!(
                "secured are the events up to step {step} and the checkpoint of step {checkpoint}"
            )
        }
    }
}
