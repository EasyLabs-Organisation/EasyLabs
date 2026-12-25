//! The errors of the weights crate.

use easylabs_ir::WriteError;

/// How many characters of a name or a text from a file an error message shows.
pub const PREVIEW_CHARACTERS: usize = 64;

/// Why a weight file was refused, or a tensor not read or written. Each kind has a stable
/// code `EL-WEIGHTS-<NNN>`; a [`WriteError`] keeps its own `EL-IR-<NNN>` code.
///
/// Names and texts that come from a file are shortened to [`PREVIEW_CHARACTERS`]
/// characters, with control characters escaped, so that a message stays short and
/// printable whatever the file holds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WeightsError {
    /// The file could not be read: the operating system refused a step.
    #[error("the weight file could not be read while {operation}: {detail}")]
    Io {
        /// The step that failed.
        operation: &'static str,
        /// What the operating system reported.
        detail: String,
    },
    /// The file is shorter than the 8 bytes that state the length of the header.
    #[error("the file has {bytes} bytes, fewer than the 8 that state the header length")]
    FileTooShort {
        /// The size of the file.
        bytes: u64,
    },
    /// The header is longer than the caller allows.
    #[error("the header has {bytes} bytes, the limit is {limit}")]
    HeaderTooLarge {
        /// The length the file states, or the length the writer would need.
        bytes: u64,
        /// The bound of the caller.
        limit: u64,
    },
    /// The header is longer than the rest of the file.
    #[error(
        "the header is said to have {header_bytes} bytes, the file has {available} after the length"
    )]
    HeaderBeyondFile {
        /// The length the file states.
        header_bytes: u64,
        /// The bytes after the 8-byte length.
        available: u64,
    },
    /// The tensor data is larger than the caller allows.
    #[error("the tensor data has {bytes} bytes, the limit is {limit}")]
    DataTooLarge {
        /// The bytes after the header.
        bytes: u64,
        /// The bound of the caller.
        limit: u64,
    },
    /// The header is not valid UTF-8.
    #[error("the header is not valid UTF-8 (the first {valid_up_to} bytes are)")]
    HeaderNotUtf8 {
        /// How many bytes at the start are valid.
        valid_up_to: usize,
    },
    /// The header does not begin with `{`, as the format demands.
    #[error("the header does not begin with '{{'")]
    HeaderNotObject,
    /// The header is not the JSON the format describes.
    #[error("the header is not valid: {detail}")]
    HeaderSyntax {
        /// What the JSON reader said, shortened.
        detail: String,
    },
    /// A key appears twice: a tensor name, `__metadata__`, a metadata key or a field of a
    /// tensor entry. The format forbids it, and a reader that keeps the last one would read
    /// other data than a reader that keeps the first.
    #[error("the key \"{key}\" appears twice")]
    DuplicateKey {
        /// The key, shortened.
        key: String,
    },
    /// The header lists more tensors than the caller allows.
    #[error("the file has more than {limit} tensors")]
    TooManyTensors {
        /// The bound of the caller.
        limit: usize,
    },
    /// `__metadata__` holds more entries than the caller allows.
    #[error("the metadata has more than {limit} entries")]
    TooManyMetadataEntries {
        /// The bound of the caller.
        limit: usize,
    },
    /// A tensor name or metadata key is longer than the caller allows.
    #[error("the name \"{name}\" has {bytes} bytes, the limit is {limit}")]
    NameTooLong {
        /// The name, shortened.
        name: String,
        /// Its length.
        bytes: usize,
        /// The bound of the caller.
        limit: usize,
    },
    /// A tensor name is empty, holds a control character or is `__metadata__`.
    #[error("the name \"{name}\" is not allowed: {reason}")]
    InvalidName {
        /// The name, shortened.
        name: String,
        /// Why it is refused.
        reason: &'static str,
    },
    /// A tensor has more axes than the caller allows.
    #[error("the tensor \"{name}\" has more than {limit} axes")]
    RankTooLarge {
        /// The tensor, shortened.
        name: String,
        /// The bound of the caller.
        limit: usize,
    },
    /// A tensor entry lacks a field, has an unknown one, or holds a number that is not a
    /// whole number from 0 to 2^64 - 1.
    #[error("the entry of the tensor \"{name}\" is not valid: {reason}")]
    InvalidEntry {
        /// The tensor, shortened.
        name: String,
        /// What is wrong.
        reason: String,
    },
    /// A tensor has a dtype the format does not define.
    #[error("the tensor \"{name}\" has the unknown dtype \"{dtype}\"")]
    UnknownDtype {
        /// The tensor, shortened.
        name: String,
        /// The dtype as written, shortened.
        dtype: String,
    },
    /// The size of a tensor, in elements or in bits, does not fit in 64 bits.
    #[error("the size of the tensor \"{name}\" does not fit in 64 bits")]
    ShapeOverflow {
        /// The tensor, shortened.
        name: String,
    },
    /// A tensor of a type smaller than a byte does not fill whole bytes.
    #[error("the tensor \"{name}\" has {bits} bits, which are not whole bytes")]
    PartialByte {
        /// The tensor, shortened.
        name: String,
        /// Its size in bits.
        bits: u64,
    },
    /// The range of a tensor ends before it begins.
    #[error("the range of the tensor \"{name}\" ends at {end}, before it begins at {begin}")]
    OffsetsReversed {
        /// The tensor, shortened.
        name: String,
        /// Where the range begins.
        begin: u64,
        /// Where the range ends.
        end: u64,
    },
    /// The range of a tensor, or the data given for it, does not have the size its shape
    /// and dtype demand.
    #[error("the tensor \"{name}\" needs {expected} bytes, it has {found}")]
    SizeMismatch {
        /// The tensor, shortened.
        name: String,
        /// The bytes the shape and dtype demand.
        expected: u64,
        /// The bytes of the range or of the given data.
        found: u64,
    },
    /// The range of a tensor ends after the data: the file is cut off or the range wrong.
    #[error("the tensor \"{name}\" ends at {end}, the data has {data_bytes} bytes")]
    RangeBeyondData {
        /// The tensor, shortened.
        name: String,
        /// Where its range ends.
        end: u64,
        /// The bytes of the data.
        data_bytes: u64,
    },
    /// The ranges of two tensors overlap.
    #[error("the tensors \"{name}\" and \"{other}\" overlap")]
    Overlap {
        /// The tensor that begins first, shortened.
        name: String,
        /// The tensor that begins inside it, shortened.
        other: String,
    },
    /// Bytes between two ranges, or before the first, belong to no tensor.
    #[error("the bytes {offset} to {next} belong to no tensor (before \"{name}\")")]
    Gap {
        /// Where the hole begins.
        offset: u64,
        /// Where the next tensor begins.
        next: u64,
        /// The next tensor, shortened.
        name: String,
    },
    /// Bytes after the last range belong to no tensor.
    #[error("the tensors cover {indexed} bytes, the data has {data_bytes}")]
    UnindexedBytes {
        /// Where the last range ends.
        indexed: u64,
        /// The bytes of the data.
        data_bytes: u64,
    },
    /// The file has no tensor of that name.
    #[error("the file has no tensor \"{name}\"")]
    TensorNotFound {
        /// The name asked for, shortened.
        name: String,
    },
    /// The tensor cannot be read as typed values of the kind asked for.
    #[error("the tensor \"{name}\" has the dtype {dtype}, which cannot be read as {wanted}")]
    UnsupportedDtype {
        /// The tensor, shortened.
        name: String,
        /// Its dtype.
        dtype: &'static str,
        /// What was asked for.
        wanted: &'static str,
    },
    /// A BOOL tensor holds a byte other than 0 or 1.
    #[error("the BOOL tensor \"{name}\" holds the byte {byte} at element {index}")]
    InvalidBool {
        /// The tensor, shortened.
        name: String,
        /// The position of the element.
        index: u64,
        /// The byte found.
        byte: u8,
    },
    /// Memory for the bytes or values could not be reserved.
    #[error("{bytes} bytes could not be reserved")]
    OutOfMemory {
        /// The bytes asked for.
        bytes: u64,
    },
    /// The file is no longer the file whose header was read: it is shorter or longer.
    #[error("the file changed after it was opened: {detail}")]
    FileChanged {
        /// What was found.
        detail: String,
    },
    /// The file could not be written. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl WeightsError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "EL-WEIGHTS-001",
            Self::FileTooShort { .. } => "EL-WEIGHTS-002",
            Self::HeaderTooLarge { .. } => "EL-WEIGHTS-003",
            Self::HeaderBeyondFile { .. } => "EL-WEIGHTS-004",
            Self::DataTooLarge { .. } => "EL-WEIGHTS-005",
            Self::HeaderNotUtf8 { .. } => "EL-WEIGHTS-006",
            Self::HeaderNotObject => "EL-WEIGHTS-007",
            Self::HeaderSyntax { .. } => "EL-WEIGHTS-008",
            Self::DuplicateKey { .. } => "EL-WEIGHTS-009",
            Self::TooManyTensors { .. } => "EL-WEIGHTS-010",
            Self::TooManyMetadataEntries { .. } => "EL-WEIGHTS-011",
            Self::NameTooLong { .. } => "EL-WEIGHTS-012",
            Self::InvalidName { .. } => "EL-WEIGHTS-013",
            Self::RankTooLarge { .. } => "EL-WEIGHTS-014",
            Self::InvalidEntry { .. } => "EL-WEIGHTS-015",
            Self::UnknownDtype { .. } => "EL-WEIGHTS-016",
            Self::ShapeOverflow { .. } => "EL-WEIGHTS-017",
            Self::PartialByte { .. } => "EL-WEIGHTS-018",
            Self::OffsetsReversed { .. } => "EL-WEIGHTS-019",
            Self::SizeMismatch { .. } => "EL-WEIGHTS-020",
            Self::RangeBeyondData { .. } => "EL-WEIGHTS-021",
            Self::Overlap { .. } => "EL-WEIGHTS-022",
            Self::Gap { .. } => "EL-WEIGHTS-023",
            Self::UnindexedBytes { .. } => "EL-WEIGHTS-024",
            Self::TensorNotFound { .. } => "EL-WEIGHTS-025",
            Self::UnsupportedDtype { .. } => "EL-WEIGHTS-026",
            Self::InvalidBool { .. } => "EL-WEIGHTS-027",
            Self::OutOfMemory { .. } => "EL-WEIGHTS-028",
            Self::FileChanged { .. } => "EL-WEIGHTS-029",
            Self::Write(error) => error.code(),
        }
    }

    /// An error of the operating system during `operation`.
    pub(crate) fn io(operation: &'static str, error: &std::io::Error) -> Self {
        Self::Io {
            operation,
            detail: error.to_string(),
        }
    }
}

/// `text` shortened to [`PREVIEW_CHARACTERS`] characters, with control characters and
/// quotes escaped.
pub(crate) fn preview(text: &str) -> String {
    let mut shown: String = text
        .chars()
        .take(PREVIEW_CHARACTERS)
        .flat_map(char::escape_debug)
        .collect();
    if text.chars().nth(PREVIEW_CHARACTERS).is_some() {
        shown.push('…');
    }
    shown
}

/// Reserves room for `count` more items in `items`, or says why not.
pub(crate) fn reserve<T>(items: &mut Vec<T>, count: usize) -> Result<(), WeightsError> {
    items
        .try_reserve_exact(count)
        .map_err(|_| WeightsError::OutOfMemory {
            bytes: (count as u64).saturating_mul(std::mem::size_of::<T>() as u64),
        })
}

#[cfg(test)]
mod tests {
    use super::{PREVIEW_CHARACTERS, preview};

    #[test]
    fn previews_are_short_and_printable() {
        assert_eq!(preview("a\nb\"c"), "a\\nb\\\"c");
        let long = "x".repeat(PREVIEW_CHARACTERS + 10);
        let shown = preview(&long);
        assert_eq!(shown.chars().count(), PREVIEW_CHARACTERS + 1);
        assert!(shown.ends_with('…'));
        assert_eq!(
            preview(&"y".repeat(PREVIEW_CHARACTERS)).len(),
            PREVIEW_CHARACTERS
        );
    }
}
