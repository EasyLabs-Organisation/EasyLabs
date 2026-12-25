//! Why a release cannot take the place of this program, or a program cannot begin. Each kind
//! has a stable code; the explanations in both languages stand in the texts of
//! `easylabs-i18n`.

use crate::{StatementFault, UpdateError, Version, clean_line, error::as_sentence};

/// Why a release cannot take the place of this program, or a program cannot begin.
///
/// After each of them the version that was there is as it was, with one exception:
/// [`InstallError::NotUndone`] says that its files are not all back yet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    /// The network, with the errors of the question for a newer version. A stop on request
    /// is [`UpdateError::Cancelled`].
    #[error(transparent)]
    Net(#[from] UpdateError),
    /// EasyLabs did not come from a package for this system: somebody built it.
    #[error("this version came from no package for this system")]
    SelfBuilt,
    /// The folder of the program takes no file of ours.
    #[error("the folder of the program cannot be written to: {detail}")]
    NotWritable {
        /// What the system reported.
        detail: String,
    },
    /// The drive cannot do what an exchange needs: locks, a second name for a file, and a file
    /// that takes the place of another one in one step.
    #[error("the drive of the program cannot do what an update needs: {detail}")]
    DriveCannot {
        /// What the system reported.
        detail: String,
    },
    /// There is not enough space.
    #[error("an update needs {needed_mib} MiB, {free_mib} MiB are free")]
    NoSpace {
        /// The space an update needs, in MiB.
        needed_mib: u64,
        /// The space that is free, in MiB.
        free_mib: u64,
    },
    /// Something of the person has the name of a file of the new version.
    #[error("\"{path}\" is in the way of a file of the new version")]
    InTheWay {
        /// Where it is in the folder of the program.
        path: String,
    },
    /// The release is ours, but made for a later way to update.
    #[error("the release is ours, but this version does not know its form")]
    NewerForm,
    /// On a Mac: EasyLabs runs where nobody can put anything, from its open disk image or from a
    /// place of macOS for programs from the internet that nobody has moved yet.
    #[error("this version runs from its disk image, or from a place macOS runs it from")]
    NotInPlace,
    /// The folder of the update in the folder of the program belongs to the administrator, since
    /// EasyLabs was started with `sudo` once.
    #[error("the folder \"{folder}\" belongs to another account; this gives it back: {command}")]
    OtherAccount {
        /// The name of the folder.
        folder: String,
        /// The command that gives it back to the person, for a terminal.
        command: String,
    },
    /// The release carries no valid signature of ours: it may come from anybody.
    #[error("the release carries no valid signature of ours")]
    NotOurs,
    /// What was loaded is not the file the release was signed for: it was cut short, changed
    /// on its way or replaced.
    #[error("what was loaded is not the file the release was signed for")]
    OtherFile,
    /// The release is ours, but another one than it was offered as.
    #[error("the release is ours, but not the one it was offered as")]
    OtherRelease,
    /// The package is the one we signed, and cannot be used all the same.
    #[error("the package cannot be used: {detail}")]
    Damaged {
        /// What is wrong with it.
        detail: String,
    },
    /// On a Mac: the disk image of the new version is the one we signed, and macOS did not open it.
    #[error("the disk image did not open: {detail}")]
    ImageClosed {
        /// What the system reported.
        detail: String,
    },
    /// Something could not be read from the disk or written to it.
    #[error("the disk failed: {detail}")]
    Disk {
        /// What the system reported.
        detail: String,
    },
    /// Another program of EasyLabs runs from the same folder.
    #[error("another program of EasyLabs runs from the same folder")]
    InUse,
    /// A program of the new version did not answer or did not open its window.
    #[error("{program} of the new version does not run: {detail}")]
    Silent {
        /// The name of the program.
        program: String,
        /// What it did instead.
        detail: String,
    },
    /// Another program of EasyLabs is exchanging the files right now.
    #[error("the files of EasyLabs are being exchanged right now")]
    BeingReplaced,
    /// A file could not be exchanged.
    #[error("\"{path}\" could not be exchanged: {detail}")]
    Held {
        /// Where it is in the folder of the program.
        path: String,
        /// What the system reported.
        detail: String,
    },
    /// On a Mac: the system keeps EasyLabs from replacing itself. A person can allow it.
    #[error("macOS does not let EasyLabs replace itself: {detail}")]
    NotAllowed {
        /// What the system reported.
        detail: String,
    },
    /// An update was cut short, and the version from before is back.
    #[error("an update was cut short; the version from before is back")]
    Interrupted,
    /// An update was cut short, and a file of the version from before could not be put back
    /// yet. No program of EasyLabs begins until it is.
    #[error("\"{path}\" could not be put back after an update that was cut short: {detail}")]
    NotUndone {
        /// Where it is in the folder of the program.
        path: String,
        /// What the system reported.
        detail: String,
    },
    /// The files in the folder are those of another version than this program.
    #[error("the folder of the program holds the files of version {version}")]
    Mixed {
        /// The version its list of files names.
        version: Version,
    },
}

/// The most characters of a technical detail that are kept.
const MAX_DETAIL_CHARS: usize = 300;

/// `why` as one clean line.
fn line(why: &impl ToString) -> String {
    clean_line(&why.to_string(), MAX_DETAIL_CHARS).text
}

impl From<StatementFault> for InstallError {
    fn from(fault: StatementFault) -> Self {
        match fault {
            StatementFault::NotSigned => Self::NotOurs,
            StatementFault::OtherForm => Self::NewerForm,
            StatementFault::OtherVersion
            | StatementFault::OtherSystem
            | StatementFault::NotNewer => Self::OtherRelease,
        }
    }
}

impl InstallError {
    /// A package of ours that cannot be used.
    pub(crate) fn damaged(why: impl ToString) -> Self {
        Self::Damaged { detail: line(&why) }
    }

    /// A failure of the disk.
    pub(crate) fn disk(why: impl ToString) -> Self {
        Self::Disk { detail: line(&why) }
    }

    /// A folder that takes no file of ours.
    pub(crate) fn not_writable(why: impl ToString) -> Self {
        Self::NotWritable { detail: line(&why) }
    }

    /// A drive that cannot do what an exchange needs.
    pub(crate) fn drive_cannot(why: impl ToString) -> Self {
        Self::DriveCannot { detail: line(&why) }
    }

    /// A disk image of ours that did not open.
    pub(crate) fn image_closed(why: impl ToString) -> Self {
        Self::ImageClosed { detail: line(&why) }
    }

    /// A system that keeps EasyLabs from replacing itself.
    pub(crate) fn not_allowed(why: impl ToString) -> Self {
        Self::NotAllowed { detail: line(&why) }
    }

    /// The program `program` of the new version that does not run.
    pub(crate) fn silent(program: &str, why: impl ToString) -> Self {
        Self::Silent {
            program: program.to_owned(),
            detail: line(&why),
        }
    }

    /// The file `path` that could not be exchanged.
    pub(crate) fn held(path: &str, why: impl ToString) -> Self {
        Self::Held {
            path: path.to_owned(),
            detail: line(&why),
        }
    }

    /// The file `path` that could not be put back.
    pub(crate) fn not_undone(path: &str, why: impl ToString) -> Self {
        Self::NotUndone {
            path: path.to_owned(),
            detail: line(&why),
        }
    }

    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Net(error) => error.code(),
            Self::SelfBuilt => "EL-UPDATE-050",
            Self::NotWritable { .. } => "EL-UPDATE-051",
            Self::DriveCannot { .. } => "EL-UPDATE-052",
            Self::NoSpace { .. } => "EL-UPDATE-053",
            Self::InTheWay { .. } => "EL-UPDATE-054",
            Self::NewerForm => "EL-UPDATE-055",
            Self::NotInPlace => "EL-UPDATE-056",
            Self::OtherAccount { .. } => "EL-UPDATE-057",
            Self::NotOurs => "EL-UPDATE-060",
            Self::OtherFile => "EL-UPDATE-061",
            Self::OtherRelease => "EL-UPDATE-062",
            Self::Damaged { .. } => "EL-UPDATE-063",
            Self::ImageClosed { .. } => "EL-UPDATE-064",
            Self::Disk { .. } => "EL-UPDATE-070",
            Self::InUse => "EL-UPDATE-071",
            Self::Silent { .. } => "EL-UPDATE-072",
            Self::BeingReplaced => "EL-UPDATE-073",
            Self::Held { .. } => "EL-UPDATE-074",
            Self::NotAllowed { .. } => "EL-UPDATE-075",
            Self::Interrupted => "EL-UPDATE-080",
            Self::NotUndone { .. } => "EL-UPDATE-081",
            Self::Mixed { .. } => "EL-UPDATE-082",
        }
    }

    /// The values of the fields, by name, for the explanation of the code.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::Net(error) => error.fields(),
            Self::SelfBuilt
            | Self::NewerForm
            | Self::NotInPlace
            | Self::NotOurs
            | Self::OtherFile
            | Self::OtherRelease
            | Self::InUse
            | Self::BeingReplaced
            | Self::Interrupted => Vec::new(),
            Self::NotWritable { detail }
            | Self::DriveCannot { detail }
            | Self::Damaged { detail }
            | Self::ImageClosed { detail }
            | Self::Disk { detail }
            | Self::NotAllowed { detail } => vec![("detail", as_sentence(detail))],
            Self::NoSpace {
                needed_mib,
                free_mib,
            } => vec![
                ("needed_mib", needed_mib.to_string()),
                ("free_mib", free_mib.to_string()),
            ],
            Self::InTheWay { path } => vec![("path", path.clone())],
            Self::OtherAccount { folder, command } => {
                vec![("folder", folder.clone()), ("command", command.clone())]
            }
            Self::Silent { program, detail } => vec![
                ("program", program.clone()),
                ("detail", as_sentence(detail)),
            ],
            Self::Held { path, detail } | Self::NotUndone { path, detail } => {
                vec![("path", path.clone()), ("detail", as_sentence(detail))]
            }
            Self::Mixed { version } => vec![("version", version.to_string())],
        }
    }
}
