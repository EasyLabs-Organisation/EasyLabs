//! Why a check for a newer version gave no answer, or a release could not be loaded. Each
//! kind has a stable code; the explanations in both languages stand in the texts of
//! `easylabs-i18n`.

/// Why a check for a newer version gave no answer, or a release could not be loaded.
///
/// Every text a variant carries has been cleaned (see [`crate::clean_line`]): it holds no
/// hidden character and is short.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// The address of the public list of releases is still the placeholder; nothing was
    /// sent.
    #[error(
        "the check for updates is not set up yet: the address of the releases is a placeholder"
    )]
    NotSetUp,
    /// The address of the list of releases is not of the expected form; nothing was sent.
    #[error("the address of the releases is not usable: {reason}")]
    SourceInvalid {
        /// What is wrong with it.
        reason: String,
    },
    /// The server did not answer in time.
    #[error("the server did not answer in time")]
    TimedOut,
    /// The check was stopped before its answer came; what came was not used.
    #[error("the check was stopped before its answer came")]
    Cancelled,
    /// The server could not be reached: no network, or the name is not known.
    #[error("the server could not be reached: {detail}")]
    Offline {
        /// What the connection reported.
        detail: String,
    },
    /// The connection was not secure: the certificate or the encryption was refused.
    #[error("the connection was not secure: {detail}")]
    NotSecure {
        /// What the connection reported.
        detail: String,
    },
    /// The connection failed for another reason.
    #[error("the connection failed: {detail}")]
    ConnectionFailed {
        /// What the connection reported.
        detail: String,
    },
    /// The server sent the question on to another host.
    #[error("the server sent the question on to another host, {host}; it was not followed")]
    RedirectElsewhere {
        /// The other host.
        host: String,
    },
    /// The server sent the question on to an address without encryption.
    #[error("the server sent the question on to an address without https; it was not followed")]
    RedirectNotHttps,
    /// The server sent the question on too often.
    #[error("the server sent the question on more than {limit} times")]
    TooManyRedirects {
        /// The most redirects that are followed.
        limit: usize,
    },
    /// The server sent the question on to an address that is not allowed.
    #[error("the server sent the question on to an address that is not allowed: {reason}")]
    RedirectRefused {
        /// Why the address is not allowed.
        reason: String,
    },
    /// The server refused for now: too many questions (403 or 429).
    #[error("the server refuses questions for now (status {status})")]
    Busy {
        /// The status code.
        status: u16,
    },
    /// What was asked for was not found (404 or 410).
    #[error("the server did not find what was asked for (status {status})")]
    NotFound {
        /// The status code.
        status: u16,
    },
    /// The server has a problem of its own (5xx).
    #[error("the server has a problem (status {status})")]
    ServerTrouble {
        /// The status code.
        status: u16,
    },
    /// The server answered with a status that brings nothing.
    #[error("the server answered with status {status}")]
    UnexpectedStatus {
        /// The status code.
        status: u16,
    },
    /// The answer is larger than any list of releases needs to be.
    #[error("the answer is larger than {limit_kib} KiB")]
    TooLarge {
        /// The largest answer that is read, in KiB.
        limit_kib: u64,
    },
    /// The answer is not readable JSON.
    #[error("the answer is not readable: {detail}")]
    Unreadable {
        /// Where the reading stopped.
        detail: String,
    },
    /// The answer is JSON, but not a list.
    #[error("the answer is not a list of releases")]
    WrongShape,
    /// The answer broke off before it was complete.
    #[error("the answer broke off: {detail}")]
    BrokenOff {
        /// What the connection reported.
        detail: String,
    },
}

impl UpdateError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotSetUp => "EL-UPDATE-001",
            Self::SourceInvalid { .. } => "EL-UPDATE-002",
            Self::TimedOut => "EL-UPDATE-010",
            Self::Cancelled => "EL-UPDATE-014",
            Self::Offline { .. } => "EL-UPDATE-011",
            Self::NotSecure { .. } => "EL-UPDATE-012",
            Self::ConnectionFailed { .. } => "EL-UPDATE-013",
            Self::RedirectElsewhere { .. } => "EL-UPDATE-020",
            Self::RedirectNotHttps => "EL-UPDATE-021",
            Self::TooManyRedirects { .. } => "EL-UPDATE-022",
            Self::RedirectRefused { .. } => "EL-UPDATE-023",
            Self::Busy { .. } => "EL-UPDATE-030",
            Self::NotFound { .. } => "EL-UPDATE-031",
            Self::ServerTrouble { .. } => "EL-UPDATE-032",
            Self::UnexpectedStatus { .. } => "EL-UPDATE-033",
            Self::TooLarge { .. } => "EL-UPDATE-040",
            Self::Unreadable { .. } => "EL-UPDATE-041",
            Self::WrongShape => "EL-UPDATE-042",
            Self::BrokenOff { .. } => "EL-UPDATE-043",
        }
    }

    /// The values of the fields, by name, for the explanation of the code. The message behind an
    /// error stands at the end of its explanation, so it ends like a sentence.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::NotSetUp
            | Self::TimedOut
            | Self::Cancelled
            | Self::RedirectNotHttps
            | Self::WrongShape => Vec::new(),
            Self::SourceInvalid { reason } | Self::RedirectRefused { reason } => {
                vec![("reason", reason.clone())]
            }
            Self::Offline { detail }
            | Self::NotSecure { detail }
            | Self::ConnectionFailed { detail }
            | Self::Unreadable { detail }
            | Self::BrokenOff { detail } => vec![("detail", as_sentence(detail))],
            Self::RedirectElsewhere { host } => vec![("host", host.clone())],
            Self::TooManyRedirects { limit } => vec![("limit", limit.to_string())],
            Self::Busy { status }
            | Self::NotFound { status }
            | Self::ServerTrouble { status }
            | Self::UnexpectedStatus { status } => vec![("status", status.to_string())],
            Self::TooLarge { limit_kib } => vec![("limit_kib", limit_kib.to_string())],
        }
    }

    /// Whether trying again later may help (the network, the server, a time-out), as
    /// opposed to a fault of the set-up.
    pub fn may_pass(&self) -> bool {
        !matches!(self, Self::NotSetUp | Self::SourceInvalid { .. })
    }
}

/// `text` with a full stop behind it, unless it ends a sentence already.
pub(crate) fn as_sentence(text: &str) -> String {
    let text = text.trim_end();
    if text.is_empty() || text.ends_with(['.', '!', '?', '…']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}
