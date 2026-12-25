//! The blocks a project describes itself: a new one, where a fault of one is, how a variant
//! differs from its original, and sources changed in an editor.

use easylabs_api::BlockKind;
use easylabs_ir::{BlockId, Language};
use std::path::PathBuf;

/// What the user wants of a new block of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBlock {
    /// What it is called.
    pub name: String,
    /// What it does: one of [`KINDS`](Self::KINDS).
    pub kind: BlockKind,
    /// The language of its texts and of the comments in its source.
    pub language: Language,
}

impl NewBlock {
    /// What a new block can be, in the order the window lists it.
    pub const KINDS: [BlockKind; 4] = [
        BlockKind::Loss,
        BlockKind::Layer,
        BlockKind::Schedule,
        BlockKind::Optimizer,
    ];
}

/// A block that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMade {
    /// Its id.
    pub block: BlockId,
    /// The file of its source inside the project.
    pub file: PathBuf,
}

/// Where a fault is in a file of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePlace {
    /// The file, relative to the project folder and written with `/`.
    pub file: String,
    /// The line, counted from 1, if it is known.
    pub line: Option<u32>,
    /// The column, counted from 1, if it is known.
    pub column: Option<u32>,
}

/// What happened to a line of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceChange {
    /// It is in both sources.
    Same,
    /// It is only in the source of the original.
    Removed,
    /// It is only in the source of the variant.
    Added,
}

/// One line of the difference of two sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    /// What happened to it.
    pub change: SourceChange,
    /// Its number in the original, counted from 1; none for an added line.
    pub before: Option<usize>,
    /// Its number in the variant, counted from 1; none for a removed line.
    pub after: Option<usize>,
    /// Its text without the line break, as the file holds it: it is not cleaned.
    pub text: String,
}

/// What the variant was compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparedWith {
    /// The original, which is the same as when the variant was made.
    Original,
    /// The copy the variant keeps of its starting point: the original changed since.
    KeptCopy,
    /// The copy the variant keeps of its starting point: the original is not here any more.
    KeptCopyAlone,
    /// The original as it is now, although it changed since the variant was made: a variant
    /// in one file keeps no copy.
    ChangedOriginal,
}

/// How a variant differs from the block it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDifference {
    /// The block it was made from.
    pub origin: BlockId,
    /// What stands on the side of the original.
    pub with: ComparedWith,
    /// Every line of both sources in order, a removed line before the added one that
    /// replaces it.
    pub lines: Vec<SourceLine>,
    /// Whether both sources are the same bytes. The lines alone do not show a changed line
    /// break.
    pub same: bool,
}
