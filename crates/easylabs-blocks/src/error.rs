//! Why a block of a project was refused, and the same as data for a user interface.

use easylabs_api::{CheckError, RegistryError, SourceFault};
use easylabs_formula::FormulaError;
use easylabs_ir::{BlockId, WriteError};
use easylabs_script::ScriptError;

/// Why a block of a project was refused or an action on one failed. Each kind has a stable
/// code `EL-BLOCKS-<NNN>`; where an error of another crate is the cause, its code stands at
/// the start of the message.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BlocksError {
    /// A file or folder could not be read, listed or removed.
    #[error("\"{path}\" could not be {operation}: {detail}")]
    Io {
        /// The file or folder, relative to the project folder.
        path: String,
        /// What was being done, as a past participle: `read`, `listed`, `removed`.
        operation: &'static str,
        /// What the operating system reported.
        detail: String,
    },
    /// A description file is not JSON this crate reads, or a field is missing, unknown or
    /// of the wrong kind.
    #[error("the description \"{file}\" cannot be read: {detail}")]
    Manifest {
        /// The description file, relative to the project folder.
        file: String,
        /// The line of the fault, if it is known.
        line: Option<u32>,
        /// The column of the fault, if it is known.
        column: Option<u32>,
        /// What is wrong, with the code of the reader that found it.
        detail: String,
    },
    /// A description file states a schema version this build cannot read.
    #[error("the description \"{file}\" cannot be read: {detail}")]
    Version {
        /// The description file.
        file: String,
        /// What the migration found, with its code.
        detail: String,
    },
    /// A value in a description breaks a rule.
    #[error("the description \"{file}\" is not valid: {field}: {reason}")]
    Invalid {
        /// The description file, or the id of the block where there is no file yet.
        file: String,
        /// The field that holds the value, for example `params[0].default`.
        field: String,
        /// What is wrong with the value.
        reason: String,
    },
    /// A path in a description does not name a file directly inside the folder `blocks`.
    #[error(
        "the description \"{file}\" names the source \"{path}\", which is not a file inside the folder \"blocks\": {reason}"
    )]
    OutsideProject {
        /// The description file.
        file: String,
        /// The path as the description states it.
        path: String,
        /// Which rule it breaks.
        reason: String,
    },
    /// The source file a description names does not exist.
    #[error("the source \"{file}\" of the block \"{block}\" is missing")]
    SourceMissing {
        /// The block.
        block: BlockId,
        /// The source file, relative to the project folder.
        file: String,
    },
    /// The source file does not have the checksum its description states: it was changed
    /// outside EasyLabs, or the description belongs to another source.
    #[error(
        "the source \"{file}\" of the block \"{block}\" has the SHA-256 {found}, its description \
         states {expected}; it was changed outside EasyLabs; take the change over there to use \
         it"
    )]
    SourceChanged {
        /// The block.
        block: BlockId,
        /// The source file, relative to the project folder.
        file: String,
        /// The checksum the description states.
        expected: String,
        /// The checksum of the file.
        found: String,
    },
    /// The formula of a block cannot be read.
    #[error("the formula of the block \"{block}\" is refused: {} {error}", error.code())]
    Formula {
        /// The block.
        block: BlockId,
        /// The source file, relative to the project folder.
        file: String,
        /// What the formula reader found.
        error: Box<FormulaError>,
    },
    /// The script of a block cannot be compiled.
    #[error("the script of the block \"{block}\" is refused: {} {}", error.code(), error.report())]
    Script {
        /// The block.
        block: BlockId,
        /// The source file, relative to the project folder.
        file: String,
        /// What the script host found.
        error: Box<ScriptError>,
    },
    /// The description does not fit what the source defines.
    #[error("the description of the block \"{block}\" does not fit its source: {reason}")]
    Mismatch {
        /// The block.
        block: BlockId,
        /// What differs.
        reason: String,
    },
    /// The block failed its acceptance check.
    #[error("the block \"{block}\" fails its acceptance check: {} {error}", error.code())]
    Check {
        /// The block.
        block: BlockId,
        /// The source file, relative to the project folder.
        file: String,
        /// What the check found.
        error: Box<CheckError>,
    },
    /// The folder `blocks` holds more descriptions than the limits allow.
    #[error(
        "the folder \"blocks\" holds at least {found} block descriptions, the limit is {limit}"
    )]
    TooManyBlocks {
        /// How many descriptions were counted; counting stops one above the limit.
        found: usize,
        /// The limit.
        limit: usize,
    },
    /// A block of the project has the id of a block that is registered already, for example
    /// a built-in one.
    #[error(
        "the block \"{block}\" of the project has the id of a block that is registered already; \
         give it another id"
    )]
    Conflict {
        /// The id.
        block: BlockId,
    },
    /// The registry refused the block.
    #[error("the block \"{block}\" was not registered: {} {error}", error.code())]
    Registry {
        /// The block.
        block: BlockId,
        /// What the registry reported.
        error: Box<RegistryError>,
    },
    /// The project has no block with this id.
    #[error("the project has no block \"{block}\"")]
    UnknownBlock {
        /// The id.
        block: BlockId,
    },
    /// The block is compiled Rust; there is no source to copy into the project.
    #[error(
        "the block \"{block}\" is written in Rust and has no source that can be changed here{}",
        if *replica_available {
            "; a script that behaves like it can be used as the starting point instead"
        } else {
            "; a changed version needs a Rust crate of its own"
        }
    )]
    NoEditableSource {
        /// The block.
        block: BlockId,
        /// Whether a script replica of the block is known.
        replica_available: bool,
    },
    /// The action needs a variant, and the block is none.
    #[error("the block \"{block}\" is not a variant of another block")]
    NotAVariant {
        /// The block.
        block: BlockId,
    },
    /// The copy of the starting point of a variant no longer has its checksum.
    #[error(
        "the copy of the original \"{file}\" of the variant \"{block}\" has the SHA-256 {found}, \
         {expected} was recorded; it was changed, so it cannot be compared with"
    )]
    StartChanged {
        /// The variant.
        block: BlockId,
        /// The copy, relative to the project folder.
        file: String,
        /// The recorded checksum.
        expected: String,
        /// The checksum of the file.
        found: String,
    },
    /// The id for a new block is used already.
    #[error("the id \"{block}\" is used already by {place}")]
    IdTaken {
        /// The id.
        block: BlockId,
        /// Who uses it: the project or the registry.
        place: &'static str,
    },
    /// The block is not accepted, so a run cannot use it.
    #[error("the block \"{block}\" cannot be used in a run: it is {state}")]
    NotUsable {
        /// The block.
        block: BlockId,
        /// The state it is in, in words.
        state: String,
    },
    /// The formula cannot be turned into a script with the same behaviour.
    #[error("the formula cannot be turned into a script: {reason}; for example: {example}")]
    Conversion {
        /// Why.
        reason: String,
        /// A formula or script that shows it.
        example: String,
    },
    /// A file of the project could not be written.
    #[error("a file of the block \"{block}\" could not be written: {} {error}", error.code())]
    Write {
        /// The block.
        block: BlockId,
        /// What the writer reported.
        error: Box<WriteError>,
    },
    /// The converter cannot vouch that a script computes what the formula computes and
    /// refuses what it refuses, so it makes none.
    #[error(
        "the formula is not turned into a script, because the script could compute something else: {reason}"
    )]
    NotEquivalent {
        /// Why.
        reason: String,
    },
    /// A file with the name of a file of the new block is there, but no description names
    /// it: it is left from a save that was interrupted, or was written by hand. It is not
    /// replaced, because it could be someone's work.
    #[error(
        "the file \"{file}\" is in the way of the new block \"{block}\": no description names \
         it; it may be left from an interrupted save or written by hand. Move or remove it, then \
         try again"
    )]
    FileInTheWay {
        /// The block.
        block: BlockId,
        /// The file, relative to the project folder.
        file: String,
    },
    /// The description of the block was removed, so the block is gone, but some of its
    /// files could not be removed. They belong to no block and can be deleted.
    #[error(
        "the block \"{block}\" was removed, but these of its files could not be removed and \
         can be deleted: {}",
        files.join(", ")
    )]
    LeftOver {
        /// The block.
        block: BlockId,
        /// The files, relative to the project folder.
        files: Vec<String>,
    },
    /// A run uses a block of the project, but the registry it is built from holds another
    /// block under this id, or none, so the run would not use the source of the project.
    #[error(
        "the registry of the run holds another block under the id \"{block}\" than the \
         project, or none, so the run cannot name its source; enter the blocks of the project \
         into the registry, or give the block of the project another id"
    )]
    RegistryDiffers {
        /// The id.
        block: BlockId,
    },
    /// Loading the project would read more bytes than the limits allow for all its
    /// descriptions and sources together; this file and the blocks after it are not read.
    #[error(
        "\"{file}\" is not read: the descriptions and sources of the project take more than \
         the {limit} bytes that loading it may read"
    )]
    LoadBudget {
        /// The file, relative to the project folder.
        file: String,
        /// The bytes loading may read in all.
        limit: u64,
    },
    /// A change was not made, because afterwards a load of the project would not read and
    /// check a block that it reads and checks now, or the changed block itself, within the
    /// bytes it may read and the work its acceptance checks may do.
    #[error(
        "the change of the block \"{block}\" was not made: afterwards loading the project would \
         not read and check \"{file}\" within the {limit} bytes it may read and the work its \
         checks may do; nothing was written"
    )]
    OverLoadBudget {
        /// The block that was to be changed.
        block: BlockId,
        /// The description of the first block a load would no longer read and check,
        /// relative to the project folder.
        file: String,
        /// The bytes loading may read in all.
        limit: u64,
    },
    /// The acceptance checks of one load have done as much work as they may; this block is
    /// not checked, or its check was not finished.
    #[error(
        "the block \"{block}\" is not checked: the acceptance checks of this load would do more \
         than the {limit} units of work they may do together"
    )]
    CheckBudget {
        /// The block.
        block: BlockId,
        /// The work all checks of one load may do.
        limit: u64,
    },
    /// A change names a version of the block it is based on, and the block has another
    /// version now: it was changed since, by EasyLabs or by another program.
    #[error(
        "the block \"{block}\" was changed after the state this change is based on; nothing \
         was written"
    )]
    Outdated {
        /// The block.
        block: BlockId,
    },
    /// Two blocks have ids that differ in case only. On Windows and macOS, where file names do
    /// not differ by case, their files would be the same files.
    #[error(
        "the id \"{block}\" differs from the id \"{other}\" of another block of the project in \
         case only; on Windows and macOS both would have the same files, so give one of them \
         another id"
    )]
    IdCollides {
        /// The block.
        block: BlockId,
        /// The other block.
        other: BlockId,
    },
    /// A file of the folder `blocks` has another name too (a hard link): it may be a file of
    /// someone else, so it is not read. Writing the block through EasyLabs gives the file
    /// a content of its own and leaves the other name as it was.
    #[error(
        "\"{file}\" is not read: it has another name too (a hard link), so it may be a file \
         outside the project; write the block again through EasyLabs to give it a file of its \
         own"
    )]
    OtherNames {
        /// The file, relative to the project folder.
        file: String,
    },
    /// A block of a project has an id of the family of the blocks that ship with EasyLabs.
    #[error(
        "the id \"{block}\" starts with \"std.\", as only the ids of the blocks that ship with \
         EasyLabs do; give the block of the project an id with another start, for example \
         \"my.\""
    )]
    ReservedId {
        /// The id.
        block: BlockId,
    },
    /// The time one load of the project may take was over before this block was checked.
    #[error(
        "the block \"{block}\" is not checked: loading the project takes longer than the \
         {limit_millis} ms it may take"
    )]
    LoadTime {
        /// The block.
        block: BlockId,
        /// The time one load may take, in milliseconds.
        limit_millis: u64,
    },
    /// The caller ended the load.
    #[error("loading the blocks of the project was cancelled")]
    LoadCancelled,
    /// A change was not made, because another change of the blocks did not end.
    #[error(
        "another change has kept the folder \"blocks\" in use for more than {seconds} seconds; \
         nothing was written"
    )]
    Busy {
        /// How long this change waited, in seconds.
        seconds: u64,
    },
}

impl BlocksError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "EL-BLOCKS-001",
            Self::Manifest { .. } => "EL-BLOCKS-002",
            Self::Version { .. } => "EL-BLOCKS-003",
            Self::Invalid { .. } => "EL-BLOCKS-004",
            Self::OutsideProject { .. } => "EL-BLOCKS-005",
            Self::SourceMissing { .. } => "EL-BLOCKS-006",
            Self::SourceChanged { .. } => "EL-BLOCKS-007",
            Self::Formula { .. } => "EL-BLOCKS-008",
            Self::Script { .. } => "EL-BLOCKS-009",
            Self::Mismatch { .. } => "EL-BLOCKS-010",
            Self::Check { .. } => "EL-BLOCKS-011",
            Self::TooManyBlocks { .. } => "EL-BLOCKS-012",
            Self::Conflict { .. } => "EL-BLOCKS-013",
            Self::Registry { .. } => "EL-BLOCKS-014",
            Self::UnknownBlock { .. } => "EL-BLOCKS-015",
            Self::NoEditableSource { .. } => "EL-BLOCKS-016",
            Self::NotAVariant { .. } => "EL-BLOCKS-017",
            Self::StartChanged { .. } => "EL-BLOCKS-018",
            Self::IdTaken { .. } => "EL-BLOCKS-019",
            Self::NotUsable { .. } => "EL-BLOCKS-020",
            Self::Conversion { .. } => "EL-BLOCKS-021",
            Self::Write { .. } => "EL-BLOCKS-022",
            Self::NotEquivalent { .. } => "EL-BLOCKS-023",
            Self::FileInTheWay { .. } => "EL-BLOCKS-024",
            Self::LeftOver { .. } => "EL-BLOCKS-025",
            Self::RegistryDiffers { .. } => "EL-BLOCKS-026",
            Self::LoadBudget { .. } => "EL-BLOCKS-027",
            Self::OverLoadBudget { .. } => "EL-BLOCKS-028",
            Self::Outdated { .. } => "EL-BLOCKS-029",
            Self::IdCollides { .. } => "EL-BLOCKS-030",
            Self::CheckBudget { .. } => "EL-BLOCKS-031",
            Self::OtherNames { .. } => "EL-BLOCKS-032",
            Self::ReservedId { .. } => "EL-BLOCKS-033",
            Self::LoadTime { .. } => "EL-BLOCKS-034",
            Self::LoadCancelled => "EL-BLOCKS-035",
            Self::Busy { .. } => "EL-BLOCKS-036",
        }
    }

    /// The file the error belongs to, relative to the project folder, if there is one.
    pub fn file(&self) -> Option<&str> {
        match self {
            Self::Io { path: file, .. }
            | Self::Manifest { file, .. }
            | Self::Version { file, .. }
            | Self::Invalid { file, .. }
            | Self::OutsideProject { file, .. }
            | Self::SourceMissing { file, .. }
            | Self::SourceChanged { file, .. }
            | Self::Formula { file, .. }
            | Self::Script { file, .. }
            | Self::Check { file, .. }
            | Self::FileInTheWay { file, .. }
            | Self::LoadBudget { file, .. }
            | Self::OverLoadBudget { file, .. }
            | Self::OtherNames { file }
            | Self::StartChanged { file, .. } => Some(file),
            _ => None,
        }
    }

    /// The line and column in [`BlocksError::file`] the error belongs to, as far as known.
    pub fn position(&self) -> (Option<u32>, Option<u32>) {
        match self {
            Self::Manifest { line, column, .. } => (*line, *column),
            Self::Formula { error, .. } => match error.position() {
                Some(position) => (Some(position.line), Some(position.column)),
                None => (None, None),
            },
            Self::Script { error, .. } => (error.report().line, error.report().column),
            Self::Check { error, .. } => error.position(),
            _ => (None, None),
        }
    }

    /// What is wrong in the source of the block, as data, where the reader of the source or the
    /// acceptance check found it. It says more than the code of this error, which only tells
    /// who refused the block.
    pub fn fault(&self) -> Option<SourceFault> {
        match self {
            Self::Formula { error, .. } => Some(error.fault()),
            Self::Script { error, .. } => Some(error.fault()),
            Self::Check { error, .. } => Some(error.fault()),
            _ => None,
        }
    }
}

/// Why a block was rejected, as data for a user interface: the code, the message, and
/// where the fault is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    /// The stable code, `EL-BLOCKS-<NNN>`.
    pub code: String,
    /// The message, in English.
    pub message: String,
    /// The file the fault is in, relative to the project folder, written with `/`.
    pub file: Option<String>,
    /// The line of the fault, counted from 1.
    pub line: Option<u32>,
    /// The column of the fault, counted from 1.
    pub column: Option<u32>,
    /// What is wrong in the source, as data ([`BlocksError::fault`]).
    pub fault: Option<SourceFault>,
}

impl From<&BlocksError> for Rejection {
    fn from(error: &BlocksError) -> Self {
        let (line, column) = error.position();
        Self {
            code: error.code().to_owned(),
            message: error.to_string(),
            file: error.file().map(str::to_owned),
            line,
            column,
            fault: error.fault(),
        }
    }
}
