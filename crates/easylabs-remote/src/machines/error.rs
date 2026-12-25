//! What can go wrong with the machines of the list, besides the way to them.

use crate::{PlainCode, RemoteError};
use easylabs_core::Failure;

/// Why something with a machine of the list did not work. Each kind has a stable code
/// `EL-REMOTE-<NNN>`; those of [`RemoteError`] keep theirs.
///
/// No message names a machine, an address, an account or a folder of this computer: the
/// interface shows those from its own values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MachineError {
    /// The way to the machine, or something on it.
    #[error(transparent)]
    Remote(#[from] RemoteError),
    /// The name for a machine cannot be used.
    #[error("the name of the machine cannot be used: {reason}")]
    Name {
        /// Why.
        reason: &'static str,
    },
    /// The list has a machine of this name.
    #[error("there is a machine of this name already")]
    Exists,
    /// The list has no machine of this name.
    #[error("there is no machine of this name in the settings")]
    Unknown,
    /// The machine was not checked since its connection was entered or changed.
    #[error("the machine has not been checked yet; check it first")]
    NotChecked,
    /// The machine has a system the worker is not made for.
    #[error(
        "the machine runs {} on {}; the worker for other machines is made for Linux on x86_64",
        .system.as_str(),
        .architecture.as_str()
    )]
    Unfit {
        /// The system it reported.
        system: PlainCode,
        /// The processor it reported.
        architecture: PlainCode,
    },
    /// The worker for other machines is not there.
    #[error("the worker for other machines is missing beside the program")]
    WorkerMissing,
    /// A file of the project has a name that cannot be used on the machine.
    #[error(
        "the file \"{file}\" of the project cannot go to another machine: a name there may hold \
         only the letters a to z and A to Z, digits, '.', '_' and '-'"
    )]
    FileName {
        /// The file, inside the project.
        file: String,
    },
    /// The run is not on the machine: it was let go of before it could begin.
    #[error("the run never began on the machine")]
    NeverBegan,
    /// The machine does not run the worker, so no run began.
    #[error(
        "the machine does not run the worker, so the run did not begin; its folder there may lie \
         on a disk that starts no programs, or the system there may be too old for the worker"
    )]
    WorkerDoesNotRun,
    /// The folder of the run is not on the machine, or the worker in it is not, and no event
    /// says that the run ended.
    #[error(
        "the folder of the run, or the worker in it, is not on the machine, and nothing says how \
         the run ended; the machine may have been set up again, a disk may be missing there, or \
         somebody removed the folder or files in it"
    )]
    FolderMissing,
    /// The folder of a run that is over was to be removed, and it is not on the machine.
    #[error(
        "the folder of the run is not on the machine, so nothing was removed; files of the run \
         may still lie there"
    )]
    NothingRemoved,
    /// Only the user says that the run was sent to this machine, and the folder of the run is not
    /// there.
    #[error(
        "the folder of the run is not on the machine, so nobody can say that it is the one the \
         run was sent to; nothing was changed, here or there"
    )]
    Unproven,
    /// The list cannot be read or written.
    #[error("the list of machines cannot be used: {detail}")]
    List {
        /// What is wrong with it.
        detail: String,
    },
}

impl MachineError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Remote(error) => error.code(),
            Self::Name { .. } => "EL-REMOTE-112",
            Self::Exists => "EL-REMOTE-113",
            Self::Unknown => "EL-REMOTE-114",
            Self::NotChecked => "EL-REMOTE-115",
            Self::Unfit { .. } => "EL-REMOTE-116",
            Self::WorkerMissing => "EL-REMOTE-117",
            Self::FileName { .. } => "EL-REMOTE-118",
            Self::NeverBegan => "EL-REMOTE-119",
            Self::List { .. } => "EL-REMOTE-120",
            Self::FolderMissing => "EL-REMOTE-121",
            Self::WorkerDoesNotRun => "EL-REMOTE-122",
            Self::NothingRemoved => "EL-REMOTE-123",
            Self::Unproven => "EL-REMOTE-124",
        }
    }
}

impl From<&MachineError> for Failure {
    fn from(error: &MachineError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}
