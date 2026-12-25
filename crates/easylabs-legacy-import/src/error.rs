//! The errors of the importer.
//!
//! **Rule.** No error of this crate names a place of this machine (a folder it reads from or
//! writes into, the home folder, the folders for temporary files and for the data of
//! programs) or the name of its user or of the computer. The rule holds where an error is
//! built, here: every text of an error is a [`Shown`], every place a [`Place`], and both are
//! made only in this module. A [`Place`] is a path inside the folder that is read or
//! written, or the name of a file alone; a path from the root of a drive cannot become one.
//! A [`Shown`] passes the redaction of the module `redact` (which always replaces the places
//! and names of this machine, and the folders an entry point names while it runs) and has
//! its control characters escaped.

use std::fmt;
use std::path::{Component, Path};

/// A text of an error, cleaned where it is made: the places and names of this machine
/// replaced by labels such as `<home>` and `<user>`, control characters escaped. It can only
/// be made inside this crate.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shown(String);

impl Shown {
    /// `text`, cleaned.
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        Self(crate::report::shorten_reason(text.as_ref()))
    }

    /// `field`, the place of a field of an old file, cleaned but for the fixed names of fields.
    pub(crate) fn field(field: &str) -> Self {
        Self(crate::report::clean_field(field))
    }

    /// `text`, cleaned and shortened to
    /// [`PREVIEW_CHARACTERS`](easylabs_ir::PREVIEW_CHARACTERS) characters.
    pub(crate) fn short(text: &str) -> Self {
        Self(crate::report::shorten(text))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for Shown {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&str> for Shown {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for Shown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}

impl AsRef<str> for Shown {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Shown {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Shown {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// The place of a file in an error: a path inside the folder that is read or written
/// (written with `/`), the name of a file alone, or a place described in words such as
/// `(the old folder)`. Never a path from the root of a drive: such a path becomes the name of
/// its file. Cleaned as a [`Shown`] and shortened. It can only be made inside this crate.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place(String);

impl Place {
    /// The path `relative` inside the folder that is read or written. A path that is not
    /// relative is cut to the name of its file.
    pub(crate) fn inside(relative: &str) -> Self {
        let path = Path::new(relative);
        let rooted = path.has_root()
            || path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::Prefix(_)))
            || relative.starts_with(['\\', '/'])
            || relative.get(1..2) == Some(":");
        if rooted {
            return Self::file(path);
        }
        Self(crate::report::shorten(relative))
    }

    /// The name of the file at `path`, without the folders it lies in: what follows the
    /// last `/` or `\` and a drive, on every system.
    pub(crate) fn file(path: &Path) -> Self {
        let text = path.to_string_lossy();
        let last = text.rsplit(['/', '\\']).next().unwrap_or_default();
        let name = match last.get(1..2) {
            Some(":") => last.get(2..).unwrap_or_default(),
            _ => last,
        };
        Self(crate::report::shorten(name))
    }

    /// A place described in words, such as `(the old folder)`.
    pub(crate) fn described(words: &'static str) -> Self {
        Self(words.to_owned())
    }

    /// The place as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}

impl AsRef<str> for Place {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Place {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Place {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

use easylabs_ir::LeftOver;

/// Why a file of the earlier application was not read or not carried over. Each kind has a
/// stable code.
///
/// Every text is a [`Shown`] and every place a [`Place`] (see the module documentation):
/// texts that come from a refused file are shortened, quoted as JSON or with their control
/// characters escaped, and no text names a place or a name of this machine.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LegacyError {
    /// The file could not be opened or read.
    #[error("\"{path}\" could not be read: {detail}")]
    Read {
        /// The file: its path inside the folder that is read, or its name.
        path: Place,
        /// What the operating system reported.
        detail: Shown,
    },
    /// The file is larger than the bound the caller set for this kind of read.
    #[error("\"{path}\" is larger than {limit} bytes, the bound for this read")]
    TooLarge {
        /// The file: its path inside the folder that is read, or its name.
        path: Place,
        /// The bound in bytes.
        limit: u64,
    },
    /// The file is not one JSON document the strict reader accepts.
    #[error("the file is not valid JSON: {detail}")]
    Json {
        /// What the reader found, with the code of the reader.
        detail: Shown,
    },
    /// The file is of no format of the earlier application that this function reads.
    #[error("the file is of no format this function reads: {found}")]
    UnknownFormat {
        /// What the file states about itself, or that it states nothing.
        found: Shown,
    },
    /// A field is missing, of the wrong kind or holds a value the earlier application never
    /// wrote.
    #[error("the {format} file is damaged: {field}: {detail}")]
    Malformed {
        /// The format of the file.
        format: Shown,
        /// The field, for example `training.steps` or `nodes[2].id`.
        field: Shown,
        /// What was found and what was expected.
        detail: Shown,
    },
    /// A checksum the file carries does not match what it covers.
    #[error("the {format} file is damaged: the checksum in {field} does not match its content")]
    Checksum {
        /// The format of the file.
        format: Shown,
        /// The field that holds the checksum.
        field: Shown,
    },
    /// The format is known, but this function cannot carry it over.
    #[error("a {format} file cannot be carried over: {reason}")]
    Unsupported {
        /// The format of the file.
        format: Shown,
        /// Why not.
        reason: Shown,
    },
    /// The graph importer of `easylabs-ir` refused the file, or the graph made of it is one
    /// that EasyLabs itself would refuse.
    #[error("the graph importer refused the file ({code}): {detail}")]
    Graph {
        /// The code of the error of `easylabs-ir`.
        code: &'static str,
        /// Its message.
        detail: Shown,
    },
    /// A file of weights is damaged or holds what cannot be carried over.
    #[error("the weights are damaged or cannot be carried over: tensor {tensor}: {detail}")]
    Tensor {
        /// The tensor, or `header` for the header of the file.
        tensor: Shown,
        /// What was found.
        detail: Shown,
    },
    /// A path leaves the folder it has to stay in, passes through a link, or cannot be a
    /// path of a project folder.
    #[error("\"{path}\" is refused: {reason}")]
    Path {
        /// The path, relative to its folder, or the name of the file.
        path: Place,
        /// Why it is refused.
        reason: Shown,
    },
    /// A file in the target folder has the name a new file would get; it is not replaced. Or
    /// the folder holds something else than a migration that stopped, and none goes into it.
    #[error("\"{path}\" already exists in the target folder and is not replaced")]
    Exists {
        /// The path inside the target folder.
        path: Place,
    },
    /// A file of the target folder could not be written.
    #[error("\"{path}\" could not be written: {detail}")]
    Write {
        /// The path inside the target folder.
        path: Place,
        /// What went wrong, with the code of `easylabs-ir` where there is one.
        detail: Shown,
    },
    /// A folder holds more entries or is deeper than the bound the caller set.
    #[error("the folder has more than {limit} {what}")]
    Limit {
        /// What was counted: `entries` or `levels`.
        what: &'static str,
        /// The bound.
        limit: u64,
    },
    /// Another migration is writing into the same folder now.
    #[error("another window is taking a project over into this folder now")]
    Busy,
    /// A new file would name another file that this migration did not write with the
    /// content meant, so it is not written.
    #[error("\"{path}\" is not written: {reason}")]
    Reference {
        /// The path the file would have had inside the target folder.
        path: Place,
        /// Which file it would name, and what is wrong with it.
        reason: Shown,
    },
    /// The caller stopped the survey or the migration. A migration leaves what it wrote so
    /// far in the new folder, which stays incomplete; the next one starts again there.
    #[error("the work was stopped as asked")]
    Cancelled,
    /// The drive of the new folder has no room left. The migration stops there, as every
    /// further file would fail the same way; the next one starts again in the same folder.
    #[error("the drive is full: \"{path}\" could not be written")]
    DriveFull {
        /// The path inside the target folder.
        path: Place,
    },
    /// The folder of a migration that stopped part way holds a file that is not provably one of
    /// that migration: it did not write it, or the file was changed since.
    #[error(
        "\"{path}\" in the new folder is not a file of the migration that stopped there, or it was \
         changed since"
    )]
    NotOurs {
        /// The path inside the new folder.
        path: Place,
    },
    /// `error`, after which part files of the migration stay that could not be removed.
    /// The code is that of `error`.
    #[error("{error}{}", left_behind(left_over))]
    LeftBehind {
        /// What went wrong.
        error: Box<LegacyError>,
        /// The part files that stay, each with the reason, named by their paths inside the
        /// new folder, also in `path` (written with `/`; join it to the new folder to remove
        /// the file). They hold nothing the project needs.
        left_over: Vec<LeftOver>,
    },
}

/// The part file `left` as an error or a migration names it: by its path inside the new
/// folder only, also in `path`, which inside this crate holds the full path, and with the
/// reason cleaned as every text of an error is. So no place of this machine leaves the
/// crate with it, not even in a debug output.
pub(crate) fn named_inside(left: LeftOver) -> LeftOver {
    LeftOver {
        path: left.shown.clone(),
        reason: Shown::new(&left.reason).0,
        ..left
    }
}

/// The sentences that name the part files `left_over`, each after a semicolon.
fn left_behind(left_over: &[LeftOver]) -> String {
    left_over.iter().map(|left| format!("; {left}")).collect()
}

impl LegacyError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "EL-LEGACY-001",
            Self::TooLarge { .. } => "EL-LEGACY-002",
            Self::Json { .. } => "EL-LEGACY-003",
            Self::UnknownFormat { .. } => "EL-LEGACY-004",
            Self::Malformed { .. } => "EL-LEGACY-005",
            Self::Checksum { .. } => "EL-LEGACY-006",
            Self::Unsupported { .. } => "EL-LEGACY-007",
            Self::Graph { .. } => "EL-LEGACY-008",
            Self::Tensor { .. } => "EL-LEGACY-009",
            Self::Path { .. } => "EL-LEGACY-010",
            Self::Exists { .. } => "EL-LEGACY-011",
            Self::Write { .. } => "EL-LEGACY-012",
            Self::Limit { .. } => "EL-LEGACY-013",
            Self::Reference { .. } => "EL-LEGACY-014",
            Self::Busy => "EL-LEGACY-015",
            Self::Cancelled => "EL-LEGACY-016",
            Self::DriveFull { .. } => "EL-LEGACY-017",
            Self::NotOurs { .. } => "EL-LEGACY-018",
            Self::LeftBehind { error, .. } => error.code(),
        }
    }

    /// The part files that stay after this error because they could not be removed, each
    /// with the reason; the message names them too. Usually empty.
    pub fn left_over(&self) -> &[LeftOver] {
        match self {
            Self::LeftBehind { left_over, .. } => left_over,
            _ => &[],
        }
    }

    /// This error, after which the part files `left_over` stay. The error itself if there
    /// are none.
    pub(crate) fn leaving(self, left_over: Vec<LeftOver>) -> Self {
        if left_over.is_empty() {
            return self;
        }
        Self::LeftBehind {
            error: Box::new(self),
            left_over: left_over.into_iter().map(named_inside).collect(),
        }
    }

    /// A [`LegacyError::Malformed`] for `field` of a `format` file.
    pub(crate) fn malformed(format: &str, field: &str, detail: impl AsRef<str>) -> Self {
        Self::Malformed {
            format: Shown::new(format),
            field: Shown::field(field),
            detail: Shown::new(detail),
        }
    }
}

impl From<easylabs_ir::GraphError> for LegacyError {
    fn from(error: easylabs_ir::GraphError) -> Self {
        Self::Graph {
            code: error.code(),
            detail: Shown::new(error.to_string()),
        }
    }
}

impl From<easylabs_ir::ImportError> for LegacyError {
    fn from(error: easylabs_ir::ImportError) -> Self {
        Self::Graph {
            code: error.code(),
            detail: Shown::new(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_never_a_path_from_the_root_of_a_drive() {
        for (given, shown) in [
            (r"C:\Users\Someone\old\a.json", "a.json"),
            (r"\\?\C:\Users\Someone\old\b.json", "b.json"),
            ("/home/someone/old/c.json", "c.json"),
            (r"\\server\share\d.json", "d.json"),
            ("C:e.json", "e.json"),
            (r"D:\", ""),
            ("sub/f.json", "sub/f.json"),
            ("legacy-import/report.json", "legacy-import/report.json"),
        ] {
            assert_eq!(Place::inside(given).as_str(), shown, "{given}");
        }
        assert_eq!(
            Place::file(Path::new(r"C:\Users\Someone\old\g.json")).as_str(),
            "g.json"
        );
    }

    #[test]
    fn a_text_of_an_error_has_no_control_character() {
        let shown = Shown::new("line\nbreak\u{1b}[31m");
        assert!(!shown.as_str().chars().any(char::is_control), "{shown:?}");
    }
}
