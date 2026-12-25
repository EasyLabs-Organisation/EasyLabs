//! Why a file of the source folder was not taken into a media dataset.

/// Why a file or folder of the source folder was not taken into a media dataset. It is
/// named in the report of the import with this reason; nothing is skipped without a word.
/// Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaSkip {
    /// A symbolic link, a junction or another redirection, also a file that lives only in
    /// the cloud on Windows. EasyLabs never follows one.
    #[error("it is a link, a junction or another redirection, which EasyLabs does not follow")]
    Link,
    /// The name is not valid Unicode.
    #[error("its name is not valid Unicode")]
    NameNotUnicode,
    /// The name breaks the rules for paths, for example the name of a Windows device.
    #[error("its name cannot be used: {reason}")]
    InvalidName {
        /// Which rule it breaks.
        reason: String,
    },
    /// The name holds a character that looks like another one or like nothing at all.
    #[error(
        "its name holds the character {character}, which looks like another one or like nothing"
    )]
    DeceptiveName {
        /// The character, written `U+XXXX`.
        character: String,
    },
    /// The name differs only in upper and lower case from a file taken before.
    #[error("its name differs only in upper and lower case from \"{other}\"")]
    NameCase {
        /// The file taken before.
        other: String,
    },
    /// The file or folder lies deeper than the limit.
    #[error("it lies more than {limit} folders deep")]
    TooDeep {
        /// The deepest level allowed.
        limit: usize,
    },
    /// The name, with its folders, is longer than the limit.
    #[error("its name is longer than {limit} bytes")]
    NameTooLong {
        /// The limit in bytes.
        limit: usize,
    },
    /// The file is larger than the limit for one file.
    #[error("it is larger than {limit} bytes")]
    TooLarge {
        /// The limit in bytes.
        limit: u64,
    },
    /// The file is empty.
    #[error("it is empty")]
    Empty,
    /// The file is a program or a script.
    #[error("it is a program or a script")]
    Executable,
    /// The content is no picture, sound or video EasyLabs knows, whatever its name says.
    #[error("its content is no picture, sound or video that EasyLabs knows")]
    Unknown,
    /// The file starts like a known format but is cut short or damaged.
    #[error("it starts like a {format} file but is cut short or damaged")]
    Damaged {
        /// The format it starts like.
        format: String,
    },
    /// The folder the label would be taken from cannot be a label.
    #[error("its folder cannot be its label: {reason}")]
    InvalidLabel {
        /// Why not.
        reason: String,
    },
    /// The file could not be read.
    #[error("it could not be read: {detail}")]
    Unreadable {
        /// What the operating system reported.
        detail: String,
    },
    /// Neither a regular file nor a folder, for example a device or a pipe.
    #[error("it is neither a file nor a folder")]
    NotAFile,
    /// The file changed between the moment it was looked at and the moment it was copied.
    #[error("it changed while it was being taken in")]
    Changed,
}

impl MediaSkip {
    /// The stable code of this kind of reason.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Link => "EL-DATA-201",
            Self::NameNotUnicode => "EL-DATA-202",
            Self::InvalidName { .. } => "EL-DATA-203",
            Self::DeceptiveName { .. } => "EL-DATA-204",
            Self::NameCase { .. } => "EL-DATA-205",
            Self::TooDeep { .. } => "EL-DATA-206",
            Self::NameTooLong { .. } => "EL-DATA-207",
            Self::TooLarge { .. } => "EL-DATA-208",
            Self::Empty => "EL-DATA-209",
            Self::Executable => "EL-DATA-210",
            Self::Unknown => "EL-DATA-211",
            Self::Damaged { .. } => "EL-DATA-212",
            Self::InvalidLabel { .. } => "EL-DATA-213",
            Self::Unreadable { .. } => "EL-DATA-214",
            Self::NotAFile => "EL-DATA-215",
            Self::Changed => "EL-DATA-216",
        }
    }
}
