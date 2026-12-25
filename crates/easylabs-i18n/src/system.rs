//! The systems an explanation can have words of its own for.

/// A system EasyLabs runs on. Why an error happened and what helps can differ from one to the
/// other ([`Translator::explain_on`](crate::Translator::explain_on)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum System {
    /// Windows.
    Windows,
    /// Linux, and what is closer to it than to the two others.
    Linux,
    /// macOS.
    MacOs,
}

impl System {
    /// Every system.
    pub const ALL: [Self; 3] = [Self::Windows, Self::Linux, Self::MacOs];

    /// The system this program runs on.
    pub const fn here() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// The name of the section with its words, inside that of an explanation. Windows has none:
    /// where the systems differ, the general words are written for it.
    pub(crate) const fn section(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::MacOs => "macos",
        }
    }
}
