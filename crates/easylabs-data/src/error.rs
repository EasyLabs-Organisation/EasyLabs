//! Why a step on a dataset failed. Each kind has a stable code.

use crate::FieldKind;
use easylabs_ir::{FormatError, LeftOver, MigrateError, ReadError, WriteError};

/// What is wrong with one entry of a dataset file. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryProblem {
    /// The line is not UTF-8 text. Nothing is replaced: such a line is refused.
    #[error("byte {column} of the line is not valid UTF-8 text")]
    NotUtf8 {
        /// The position of the first invalid byte in the line, counted in bytes from 1.
        column: u64,
    },
    /// A file starts with a byte order mark, which is neither text nor part of JSON.
    #[error("the file starts with a byte order mark; save it as UTF-8 without one")]
    ByteOrderMark,
    /// A line of a text file holds a zero character. No text needs one, and English text
    /// saved as UTF-16 without a byte order mark is valid UTF-8 with one after every letter.
    #[error(
        "byte {column} of the line is a zero character; the file is probably UTF-16 text or no \
         text at all"
    )]
    ZeroCharacter {
        /// The position of the character in the line, counted in bytes from 1.
        column: u64,
    },
    /// A line of a JSON Lines file holds nothing but spaces.
    #[error("the line is empty; every line of a JSON Lines file holds one object")]
    EmptyLine,
    /// The line is not one valid JSON document.
    #[error("the line is not valid JSON: {detail}")]
    Json {
        /// What the JSON reader found.
        detail: String,
    },
    /// The line is JSON, but not an object.
    #[error("the line is not a JSON object")]
    NotAnObject,
    /// A required field is missing.
    #[error("the field \"{field}\" is missing")]
    MissingField {
        /// The name of the field.
        field: String,
    },
    /// The entry has a field the rules do not allow.
    #[error("the field \"{field}\" is not expected")]
    UnknownField {
        /// The name of the field.
        field: String,
    },
    /// A field holds a value of the wrong kind.
    #[error("the field \"{field}\" is not {expected}")]
    FieldType {
        /// The name of the field.
        field: String,
        /// The kind of value the rules expect.
        expected: FieldKind,
    },
    /// A text field of a preference pair holds nothing but spaces.
    #[error("the field \"{field}\" is empty")]
    EmptyField {
        /// The name of the field.
        field: String,
    },
    /// The chosen and the rejected answer of a preference pair are the same text.
    #[error("the chosen and the rejected answer are the same")]
    SameAnswers,
    /// An earlier pair has the same prompt with the two answers the other way round.
    #[error("the pair contradicts the pair on line {earlier_line}, which prefers the other answer")]
    Contradiction {
        /// The line of the earlier pair.
        earlier_line: u64,
    },
}

impl EntryProblem {
    /// The stable code of this kind of problem.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotUtf8 { .. } => "EL-DATA-101",
            Self::ByteOrderMark => "EL-DATA-102",
            Self::EmptyLine => "EL-DATA-103",
            Self::Json { .. } => "EL-DATA-104",
            Self::NotAnObject => "EL-DATA-105",
            Self::MissingField { .. } => "EL-DATA-106",
            Self::UnknownField { .. } => "EL-DATA-107",
            Self::FieldType { .. } => "EL-DATA-108",
            Self::EmptyField { .. } => "EL-DATA-109",
            Self::SameAnswers => "EL-DATA-110",
            Self::Contradiction { .. } => "EL-DATA-111",
            Self::ZeroCharacter { .. } => "EL-DATA-112",
        }
    }
}

/// Why a step on a dataset failed. Each kind has a stable code.
///
/// `file` names a file of the project by its path inside the project folder (with `/`), and
/// a file outside the project, such as the source of an import, by its file name only, so
/// that no message shows the folders of the machine.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DataError {
    /// A value of [`DataLimits`](crate::DataLimits) cannot bound anything.
    #[error("the data limits are not valid: {field}: {reason}")]
    InvalidLimits {
        /// The field of the limits.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },
    /// A request names something that cannot be done, for example a dataset name that is
    /// not an identifier or a way of splitting that does not fit the format.
    #[error("the request is not valid: {field}: {reason}")]
    InvalidRequest {
        /// The part of the request.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },
    /// The caller cancelled the step. Nothing it started to write is left behind.
    #[error("the step was cancelled")]
    Cancelled,
    /// The operating system refused a step.
    #[error("\"{path}\" could not be used while {operation}: {detail}")]
    Io {
        /// The file or folder.
        path: String,
        /// The step that failed.
        operation: &'static str,
        /// What the operating system reported.
        detail: String,
    },
    /// A file was expected and something else was found, for example a folder.
    #[error("\"{path}\" is not a regular file")]
    NotAFile {
        /// The path.
        path: String,
    },
    /// A folder was expected and something else was found, for example a file named `data`.
    #[error("\"{path}\" is not a folder")]
    NotAFolder {
        /// The path inside the project folder.
        path: String,
    },
    /// A path of the project leads out of the project folder or passes through a symbolic
    /// link or junction, which EasyLabs does not follow inside a project folder.
    #[error("\"{path}\" leads out of the project folder or passes through a link")]
    OutsideProject {
        /// The path inside the project folder.
        path: String,
    },
    /// An import or a split of this name was stopped before it wrote the manifest, or a
    /// removal after it removed the manifest, for example because the program was ended. The
    /// journal names what is left; [`remove_unfinished`](crate::remove_unfinished) removes
    /// that.
    #[error(
        "the dataset \"{dataset}\" is not finished: an import, a split or a removal of this name was stopped before it was done"
    )]
    Unfinished {
        /// The name of the dataset.
        dataset: String,
    },
    /// An import, a split or a removal of this name still runs, in this program or another one.
    /// Nothing of it is left behind, and there is nothing to remove.
    #[error(
        "the dataset \"{dataset}\" is being made or removed: an import, a split or a removal of this name still runs, here or in another program"
    )]
    StillRuns {
        /// The name of the dataset.
        dataset: String,
    },
    /// Something that is to be removed is not proven to be what an import or a split of
    /// EasyLabs created: neither its journal nor the manifest of the dataset names it, or it
    /// changed since. Nothing is removed.
    #[error(
        "\"{path}\" is not proven to be a file EasyLabs wrote, or it changed since; nothing was removed"
    )]
    NotOwnFile {
        /// The path inside the project folder.
        path: String,
    },
    /// Something has the name a dataset needs, and no import or split of EasyLabs can be
    /// proven to have made it: there is no journal for it. It may hold files of the user,
    /// or be left by a version of EasyLabs before the journal. EasyLabs neither uses nor
    /// removes it.
    #[error(
        "\"{path}\" was not made by an import or split of EasyLabs; it is left alone, and no dataset can have this name while it is there"
    )]
    Foreign {
        /// The path inside the project folder.
        path: String,
    },
    /// The name of a dataset differs only in upper and lower case from a dataset, journal
    /// or folder in `data`. Names are compared without regard to case on every system,
    /// because on Windows and macOS such names are the same file.
    #[error(
        "the dataset name \"{name}\" and \"{path}\" differ only in upper and lower case, which EasyLabs takes for the same name"
    )]
    NameCase {
        /// The name the step was given.
        name: String,
        /// What has the name in other case, inside the project folder.
        path: String,
    },
    /// The journal of an unfinished import or split cannot be read as one, so it proves
    /// nothing. Nothing is removed.
    #[error("the journal \"{file}\" cannot be trusted: {reason}; nothing was removed")]
    Journal {
        /// The journal inside the project folder.
        file: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The dataset is a media dataset, and the step reads datasets of text or JSON Lines.
    #[error("the dataset \"{dataset}\" holds pictures, sounds or videos, not text")]
    NotText {
        /// The name of the dataset.
        dataset: String,
    },
    /// The dataset is a dataset of text or JSON Lines, and the step works on media datasets.
    #[error("the dataset \"{dataset}\" holds text, not pictures, sounds or videos")]
    NotMedia {
        /// The name of the dataset.
        dataset: String,
    },
    /// The manifest of a media dataset was refused: its form, its version or its values.
    #[error("the media manifest \"{file}\" was refused: {reason}")]
    MediaManifest {
        /// The manifest file inside the project folder.
        file: String,
        /// Why it was refused.
        reason: String,
    },
    /// A media dataset holds more than the limits in effect allow. Nothing is wrong with its
    /// manifest: under larger limits it is read, checked and removed like any other.
    #[error(
        "the media dataset \"{dataset}\" has {files} files with {bytes} bytes together; the limits in effect allow {max_files} files with {max_bytes} bytes"
    )]
    MediaBeyondLimits {
        /// The name of the dataset.
        dataset: String,
        /// The number of its files.
        files: u64,
        /// Their size together, in bytes.
        bytes: u64,
        /// The most files the limits allow.
        max_files: u64,
        /// The most bytes they allow all files together.
        max_bytes: u64,
    },
    /// A file the manifest of a media dataset names is missing.
    #[error("\"{file}\" is named in its manifest but is missing")]
    MediaMissing {
        /// The file inside the project folder.
        file: String,
    },
    /// The folder of a media dataset holds something its manifest does not name.
    #[error("\"{path}\" is in the folder of the dataset but not in its manifest")]
    MediaExtra {
        /// The file or folder inside the project folder.
        path: String,
    },
    /// The source folder holds more media files than the limit. Nothing was taken in, so
    /// that no dataset is silently cut short.
    #[error("the folder \"{folder}\" holds more than the limit of {limit} media files")]
    TooManyMediaFiles {
        /// The source folder, by its own name only.
        folder: String,
        /// The most files a media dataset may have.
        limit: usize,
    },
    /// The media files of the source folder are larger together than the limit. Nothing was
    /// taken in.
    #[error(
        "the media files of the folder \"{folder}\" have more than the limit of {limit} bytes together"
    )]
    MediaTooLarge {
        /// The source folder, by its own name only.
        folder: String,
        /// The most bytes all files of a media dataset may have together.
        limit: u64,
    },
    /// The source folder holds no file that could be taken in as media.
    #[error(
        "the folder \"{folder}\" holds no picture, sound or video that could be taken in ({skipped} skipped)"
    )]
    NoMedia {
        /// The source folder, by its own name only.
        folder: String,
        /// How many files and folders were skipped.
        skipped: u64,
    },
    /// The source folder is a link, a junction or another redirection, which EasyLabs does
    /// not follow.
    #[error("the folder \"{folder}\" is a link or a junction; choose the folder it points to")]
    LinkedFolder {
        /// The source folder, by its own name only.
        folder: String,
    },
    /// The source folder and its subfolders hold more entries than are looked at. Nothing
    /// was taken in.
    #[error(
        "the folder \"{folder}\" and its subfolders hold more than the limit of {limit} entries"
    )]
    TooManySourceEntries {
        /// The source folder, by its own name only.
        folder: String,
        /// The most entries that are looked at.
        limit: usize,
    },
    /// The target exists and is never replaced.
    #[error("\"{path}\" already exists and was not replaced")]
    Exists {
        /// The path inside the project folder.
        path: String,
    },
    /// The file is larger than the limit.
    #[error("\"{file}\" is larger than the limit of {limit} bytes")]
    TooLarge {
        /// The file.
        file: String,
        /// The largest accepted size in bytes.
        limit: u64,
    },
    /// The file has more entries than the limit.
    #[error("\"{file}\" has more than the limit of {limit} entries")]
    TooManyEntries {
        /// The file.
        file: String,
        /// The largest accepted number of entries.
        limit: u64,
    },
    /// A line is longer than the limit.
    #[error("\"{file}\", line {line}: the line is longer than the limit of {limit} bytes")]
    LineTooLong {
        /// The file.
        file: String,
        /// The number of the line, from 1.
        line: u64,
        /// The largest accepted length in bytes.
        limit: u64,
    },
    /// The file holds no entry, or only blank lines.
    #[error("\"{file}\" holds no entry")]
    NoEntries {
        /// The file.
        file: String,
    },
    /// The manifest of a dataset was refused. The code is the code of the [`FormatError`].
    #[error("the dataset manifest \"{file}\" was refused: {source}")]
    Manifest {
        /// The manifest file inside the project folder.
        file: String,
        /// Why it was refused.
        source: FormatError,
    },
    /// The manifest describes a dataset of another name than its file name says.
    #[error("the dataset manifest \"{file}\" names the dataset \"{found}\"")]
    ManifestName {
        /// The manifest file inside the project folder.
        file: String,
        /// The name the manifest states.
        found: String,
    },
    /// The dataset has no split of this name.
    #[error("the dataset \"{dataset}\" has no split \"{split}\"")]
    UnknownSplit {
        /// The dataset.
        dataset: String,
        /// The split that was asked for.
        split: String,
    },
    /// The file has another size than its manifest states.
    #[error("\"{file}\" has {found} bytes, its manifest states {expected}")]
    SizeMismatch {
        /// The file inside the project folder.
        file: String,
        /// The size the manifest states.
        expected: u64,
        /// The size found.
        found: u64,
    },
    /// The file has another checksum than its manifest states: it was changed.
    #[error("\"{file}\" was changed: its SHA-256 is {found}, its manifest states {expected}")]
    ChecksumMismatch {
        /// The file inside the project folder.
        file: String,
        /// The checksum the manifest states.
        expected: String,
        /// The checksum found.
        found: String,
    },
    /// A file outside the project changed between two readings of one import, so that its
    /// parts would not be parts of one file. Nothing was added.
    #[error("\"{file}\" changed while it was being read; nothing was added")]
    SourceChanged {
        /// The file, by its own name only.
        file: String,
    },
    /// A file could not be written. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
    /// One entry of a file is not valid. The code is the code of the [`EntryProblem`].
    #[error("\"{file}\", line {line}: {problem}")]
    Entry {
        /// The file.
        file: String,
        /// The number of the line, from 1.
        line: u64,
        /// What is wrong with the entry.
        problem: EntryProblem,
    },
    /// The file holds fewer groups of units than a split needs. Units that share a group key
    /// or a line form one group, which cannot be divided.
    #[error(
        "\"{file}\" holds {units} group(s) of units that can go to different parts; a split needs at least two"
    )]
    TooFewUnits {
        /// The file.
        file: String,
        /// The number of different units found.
        units: u64,
    },
    /// A saved reader state does not belong to this dataset or is out of range.
    #[error("the reader state does not fit the dataset: {reason}")]
    State {
        /// What does not fit.
        reason: String,
    },
    /// A saved reader state or description cannot be read.
    #[error("the {what} cannot be read: {detail}")]
    Unreadable {
        /// What was read, for example `reader state`.
        what: &'static str,
        /// What the reader found.
        detail: String,
    },
    /// A reader state or description cannot be written as JSON.
    #[error("the {what} cannot be written: {detail}")]
    Unwritable {
        /// What was written, for example `reader state`.
        what: &'static str,
        /// What the writer found.
        detail: String,
    },
    /// The encoder refused the text of an entry.
    #[error("line {line}: the text could not be encoded ({code}): {message}")]
    Encode {
        /// The line of the entry.
        line: u64,
        /// The code the encoder gave.
        code: &'static str,
        /// What the encoder reported.
        message: String,
    },
    /// The entry has no text where the caller asked for one.
    #[error("line {line}: the entry has no text at {source_name}")]
    NoText {
        /// The line of the entry.
        line: u64,
        /// Where the text was looked for.
        source_name: String,
    },
    /// `error`, after which temporary files of the step stay that could not be removed.
    /// The code is that of `error`.
    #[error("{error}{}", left_behind(left_over))]
    LeftBehind {
        /// What went wrong.
        error: Box<DataError>,
        /// The temporary files that stay, each with the reason, named by their paths inside
        /// the project. [`easylabs_ir::remove_left_over`] removes them later.
        left_over: Vec<LeftOver>,
    },
}

/// The sentences that name the temporary files `left_over`, each after a semicolon.
fn left_behind(left_over: &[LeftOver]) -> String {
    left_over.iter().map(|left| format!("; {left}")).collect()
}

impl DataError {
    /// The temporary files that stay after this error because they could not be removed,
    /// each with the reason; the message names them too. Usually empty.
    pub fn left_over(&self) -> &[LeftOver] {
        match self {
            Self::LeftBehind { left_over, .. } => left_over,
            _ => &[],
        }
    }

    /// Whether the manifest of a dataset of text was read and makes no sense: its form, its
    /// values or the name it states. Not one that cannot be opened right now, nor one that a newer
    /// EasyLabs wrote: that one reads it.
    pub fn is_damaged_manifest(&self) -> bool {
        match self {
            Self::ManifestName { .. } => true,
            Self::Manifest { source, .. } => !matches!(
                source,
                FormatError::Read(ReadError::File { .. })
                    | FormatError::Migrate(MigrateError::NewerThanProgram { .. })
            ),
            _ => false,
        }
    }

    /// This error, after which the temporary files `left_over` stay. The error itself if
    /// there are none.
    pub(crate) fn leaving(self, left_over: Vec<LeftOver>) -> Self {
        if left_over.is_empty() {
            return self;
        }
        Self::LeftBehind {
            error: Box::new(self),
            left_over,
        }
    }

    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidLimits { .. } => "EL-DATA-001",
            Self::InvalidRequest { .. } => "EL-DATA-002",
            Self::Cancelled => "EL-DATA-003",
            Self::Io { .. } => "EL-DATA-010",
            Self::NotAFile { .. } => "EL-DATA-011",
            Self::OutsideProject { .. } => "EL-DATA-012",
            Self::Exists { .. } => "EL-DATA-013",
            Self::NotText { .. } => "EL-DATA-029",
            Self::NotMedia { .. } => "EL-DATA-030",
            Self::MediaManifest { .. } => "EL-DATA-031",
            Self::MediaMissing { .. } => "EL-DATA-032",
            Self::MediaExtra { .. } => "EL-DATA-033",
            Self::TooManyMediaFiles { .. } => "EL-DATA-034",
            Self::MediaTooLarge { .. } => "EL-DATA-035",
            Self::NoMedia { .. } => "EL-DATA-036",
            Self::LinkedFolder { .. } => "EL-DATA-037",
            Self::TooManySourceEntries { .. } => "EL-DATA-038",
            Self::SourceChanged { .. } => "EL-DATA-039",
            Self::TooLarge { .. } => "EL-DATA-014",
            Self::TooManyEntries { .. } => "EL-DATA-015",
            Self::LineTooLong { .. } => "EL-DATA-016",
            Self::NoEntries { .. } => "EL-DATA-017",
            Self::NotAFolder { .. } => "EL-DATA-018",
            Self::Unfinished { .. } => "EL-DATA-019",
            Self::NotOwnFile { .. } => "EL-DATA-025",
            Self::Foreign { .. } => "EL-DATA-026",
            Self::NameCase { .. } => "EL-DATA-027",
            Self::Journal { .. } => "EL-DATA-028",
            Self::Manifest { source, .. } => source.code(),
            Self::ManifestName { .. } => "EL-DATA-021",
            Self::UnknownSplit { .. } => "EL-DATA-022",
            Self::SizeMismatch { .. } => "EL-DATA-023",
            Self::ChecksumMismatch { .. } => "EL-DATA-024",
            Self::Write(error) => error.code(),
            Self::Entry { problem, .. } => problem.code(),
            Self::TooFewUnits { .. } => "EL-DATA-040",
            Self::StillRuns { .. } => "EL-DATA-041",
            Self::MediaBeyondLimits { .. } => "EL-DATA-042",
            Self::State { .. } => "EL-DATA-050",
            Self::Unreadable { .. } => "EL-DATA-051",
            Self::Unwritable { .. } => "EL-DATA-052",
            Self::Encode { .. } => "EL-DATA-060",
            Self::NoText { .. } => "EL-DATA-061",
            Self::LeftBehind { error, .. } => error.code(),
        }
    }

    /// An [`DataError::Io`] for the file shown as `shown`.
    pub(crate) fn io_at(shown: &str, operation: &'static str, error: &std::io::Error) -> Self {
        Self::Io {
            path: shown.to_owned(),
            operation,
            detail: error.to_string(),
        }
    }

    /// An [`DataError::InvalidRequest`].
    pub(crate) fn request(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidRequest {
            field,
            reason: reason.into(),
        }
    }
}
