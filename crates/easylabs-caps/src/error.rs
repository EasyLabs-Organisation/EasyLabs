//! The error type of the resource cap.

/// Why a resource cap could not be put in place. Each kind has a stable code for messages
/// and documentation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CapError {
    /// The requested processor share is not a percentage between 1 and 100.
    #[error("the processor share must be between 1 and 100 percent, not {value}")]
    CpuPercentOutOfRange {
        /// The refused value.
        value: u8,
    },
    /// The requested memory bound is zero or larger than a job can express.
    #[error("the memory bound must be between 1 and {maximum} MiB, not {value}")]
    MemoryOutOfRange {
        /// The refused value, in MiB.
        value: u32,
        /// The largest accepted value, in MiB.
        maximum: u32,
    },
    /// This operating system offers no resource cap that this crate can use.
    #[error("a resource cap is not supported on this operating system")]
    Unsupported,
    /// The operating system refused one of the calls that build the cap.
    #[error("the operating system refused {operation}: {detail}")]
    Os {
        /// Name of the refused system call.
        operation: &'static str,
        /// The message of the operating system.
        detail: String,
    },
    /// The operating system accepted the calls but did not report the requested state.
    #[error("the operating system did not confirm {what}")]
    NotConfirmed {
        /// The state that could not be read back.
        what: &'static str,
    },
}

impl CapError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::CpuPercentOutOfRange { .. } => "EL-CAPS-001",
            Self::MemoryOutOfRange { .. } => "EL-CAPS-002",
            Self::Unsupported => "EL-CAPS-003",
            Self::Os { .. } => "EL-CAPS-004",
            Self::NotConfirmed { .. } => "EL-CAPS-005",
        }
    }
}

/// Why a program could not be started under a resource cap.
#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    /// The operating system could not start the program, for example because it does not
    /// exist. Nothing was started.
    #[error("the program could not be started: {0}")]
    Start(#[source] std::io::Error),
    /// The cap could not be put in place. A program that had been started for it was ended
    /// before it ran its first instruction.
    #[error(transparent)]
    Cap(#[from] CapError),
}
