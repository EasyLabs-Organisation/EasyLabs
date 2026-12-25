//! Places where a test can make the server fail on purpose, to show that a failure at any
//! step leaves no trace, or change the file system at the worst moment. Outside of the
//! tests of this crate, [`hit`] never fails and [`meddle`] does nothing.

use std::io;

/// A step of the work of the server at which a test can force a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Deciding whether an answer fits the answer limit: forced, the answer counts as too
    /// large.
    Answer,
    /// Reading a file a proposal refers to.
    Fingerprint,
    /// Counting what the proposal folder holds, before a proposal is stored.
    Budget,
    /// Right after a missing part of the proposal folder was created.
    Folder,
    /// Writing the proposal file.
    Write,
    /// Right after the proposal file was written, as if the write had then reported an
    /// error.
    AfterWrite,
    /// Moving a proposal aside before its change begins.
    Take,
    /// Keeping what a file held before the change of a proposal writes it.
    Keep,
    /// Recording that the change of a proposal is complete.
    Conclude,
    /// Putting a proposal back into its folder after its change failed.
    PutBack,
}

#[cfg(test)]
thread_local! {
    static FAILING: std::cell::Cell<Option<Step>> = const { std::cell::Cell::new(None) };
}

/// Makes `step` fail on this thread until [`clear`] is called.
#[cfg(test)]
pub(crate) fn fail_at(step: Step) {
    FAILING.with(|failing| failing.set(Some(step)));
}

/// Makes no step fail on this thread.
#[cfg(test)]
pub(crate) fn clear() {
    FAILING.with(|failing| failing.set(None));
}

/// Fails if a test asked `step` to fail.
#[cfg(test)]
pub(crate) fn hit(step: Step) -> io::Result<()> {
    if FAILING.with(std::cell::Cell::get) == Some(step) {
        return Err(io::Error::other(format!("forced failure at {step:?}")));
    }
    Ok(())
}

/// Never fails outside of the tests of this crate.
#[cfg(not(test))]
#[inline]
pub(crate) fn hit(_step: Step) -> io::Result<()> {
    Ok(())
}

/// What a test does to the file system between checking a part of a path and opening it.
#[cfg(test)]
type Meddler = Box<dyn FnMut(&std::path::Path)>;

#[cfg(test)]
thread_local! {
    static MEDDLER: std::cell::RefCell<Option<Meddler>> = const { std::cell::RefCell::new(None) };
}

/// Lets `meddler` change the file system on this thread each time a part of a path has
/// been checked and is about to be opened; `None` stops it.
#[cfg(test)]
pub(crate) fn meddle_with(meddler: Option<Meddler>) {
    MEDDLER.with(|cell| *cell.borrow_mut() = meddler);
}

/// Called between checking the part `path` and opening it: a test can swap it here.
#[cfg(test)]
pub(crate) fn meddle(path: &std::path::Path) {
    MEDDLER.with(|cell| {
        if let Some(meddler) = cell.borrow_mut().as_mut() {
            meddler(path);
        }
    });
}

/// Does nothing outside of the tests of this crate.
#[cfg(not(test))]
#[inline]
pub(crate) fn meddle(_path: &std::path::Path) {}
