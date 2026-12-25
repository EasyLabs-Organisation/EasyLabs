//! What the area Data refuses before it hands a file to the core, each with a stable code.

use easylabs_workbench::CoreFailure;

/// Why the area Data did not hand a file to the core.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DataAreaError {
    /// The path chosen is not a file: it is missing, a folder or something else.
    #[error("{path} is not a file")]
    NotAFile {
        /// The path, as chosen.
        path: String,
    },
    /// The file is larger than the area takes in.
    #[error("the file has {bytes} bytes; at most {limit} are taken in")]
    FileTooLarge {
        /// The size of the file.
        bytes: u64,
        /// The largest size taken in.
        limit: u64,
    },
    /// The size of the file could not be read.
    #[error("the file could not be looked at: {reason}")]
    Unreadable {
        /// What the system said.
        reason: String,
    },
}

impl DataAreaError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAFile { .. } => "EL-GUI-101",
            Self::FileTooLarge { .. } => "EL-GUI-102",
            Self::Unreadable { .. } => "EL-GUI-103",
        }
    }
}

impl From<DataAreaError> for CoreFailure {
    fn from(error: DataAreaError) -> Self {
        CoreFailure::other(error.code(), error.to_string())
    }
}
