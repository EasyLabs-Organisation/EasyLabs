//! Following a survey or a migration while it works, and stopping it.

use crate::LegacyError;
use std::ops::ControlFlow;

/// The part of its work a survey or a migration is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// The files of the old folder are looked for and recognized; how many there are is
    /// not known yet.
    Survey,
    /// Every old file is copied unchanged.
    Copy,
    /// New files are made of the old ones.
    Convert,
    /// The report and the project file are written.
    Finish,
}

/// How far a survey or a migration is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The part it is in.
    pub stage: Stage,
    /// The old files this part is done with.
    pub files: usize,
    /// All old files, or `None` while they are still looked for.
    pub all_files: Option<usize>,
}

/// Is told how far the work is, before each old file, and answers whether it goes on:
/// [`ControlFlow::Break`] stops it with [`LegacyError::Cancelled`].
pub type Watch<'a> = dyn FnMut(Progress) -> ControlFlow<()> + 'a;

/// The watch of work that nobody follows.
pub(crate) fn nobody(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Tells `watch` how far the work is; an error if it answers to stop.
pub(crate) fn tell(watch: &mut Watch<'_>, progress: Progress) -> Result<(), LegacyError> {
    match watch(progress) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(LegacyError::Cancelled),
    }
}
