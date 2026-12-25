//! Why something that comes with EasyLabs could not be used. Each kind has a stable code.

/// Why a template, a text or the sample data of a template could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StdError {
    /// No template has this id.
    #[error("there is no template \"{id}\"")]
    UnknownTemplate {
        /// The id that was asked for.
        id: String,
    },
    /// A file that is built into this program cannot be read. This is a fault of the
    /// build, not of the user; the tests of this crate read every such file.
    #[error("the built-in file \"{file}\" cannot be read: {detail}")]
    BuiltIn {
        /// The file, by the folder it is built in from and its path in that folder or in a
        /// project made from the template.
        file: String,
        /// What is wrong with it.
        detail: String,
    },
    /// A line of sample data is not an example this crate can read.
    #[error("line {line} of the sample data {reason}")]
    SampleLine {
        /// The line, counted from 1.
        line: usize,
        /// What is wrong with it, as the rest of the sentence.
        reason: String,
    },
    /// No batch can be made from the sample data as asked.
    #[error("no batch can be made: {reason}")]
    Batch {
        /// Why not.
        reason: String,
    },
    /// An example formula cannot be read or registered.
    #[error("the example formula \"{id}\" cannot be used: {detail}")]
    Formula {
        /// The id of the formula block.
        id: String,
        /// What went wrong, with the code of the inner error.
        detail: String,
    },
}

impl StdError {
    /// The stable code of this kind of error. The numbers 003 to 006 are not in use.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownTemplate { .. } => "EL-STD-001",
            Self::BuiltIn { .. } => "EL-STD-002",
            Self::SampleLine { .. } => "EL-STD-007",
            Self::Batch { .. } => "EL-STD-008",
            Self::Formula { .. } => "EL-STD-009",
        }
    }

    /// The error for the built-in file `file`.
    pub(crate) fn built_in(file: &str, detail: impl ToString) -> Self {
        Self::BuiltIn {
            file: file.to_owned(),
            detail: detail.to_string(),
        }
    }
}
