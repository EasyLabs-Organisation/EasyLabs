//! When to ask the core to check the graph: after a quiet moment, and only for the newest
//! revision.

/// How long the document has to stay unchanged before it is checked, in milliseconds, unless
/// the caller chooses otherwise.
pub const DEFAULT_QUIET_MS: u64 = 200;

/// Decides when the graph is checked in the background and whether an answer is still wanted.
///
/// Every edit moves the check back, so that a burst of edits (typing a number, dragging)
/// costs one check. The caller gives the time as milliseconds of its [`Clock`](crate::Clock);
/// the scheduler never reads a clock itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosisScheduler {
    quiet_ms: u64,
    latest: Option<u64>,
    last_edit_ms: u64,
    waiting: bool,
}

impl Default for DiagnosisScheduler {
    fn default() -> Self {
        Self::new(DEFAULT_QUIET_MS)
    }
}

impl DiagnosisScheduler {
    /// A scheduler that waits `quiet_ms` milliseconds after the last edit.
    pub fn new(quiet_ms: u64) -> Self {
        Self {
            quiet_ms,
            latest: None,
            last_edit_ms: 0,
            waiting: false,
        }
    }

    /// The quiet time after an edit, in milliseconds.
    pub fn quiet_ms(&self) -> u64 {
        self.quiet_ms
    }

    /// The document is at `revision` since the moment `now`; a check of it is wanted once
    /// things have been quiet for the quiet time. Also call it when a document is opened.
    pub fn on_edit(&mut self, revision: u64, now: u64) {
        self.latest = Some(revision);
        self.last_edit_ms = now;
        self.waiting = true;
    }

    /// The revision to check now, if a check is wanted and the quiet time has passed. Each
    /// edit gives out at most one check: asking again returns `None` until the next edit.
    pub fn due(&mut self, now: u64) -> Option<u64> {
        if !self.waiting || self.remaining(now) > 0 {
            return None;
        }
        self.waiting = false;
        self.latest
    }

    /// How many milliseconds until a check is due, if one is wanted; the window uses it to
    /// ask for a new frame at that moment and not before.
    pub fn wait_ms(&self, now: u64) -> Option<u64> {
        self.waiting.then(|| self.remaining(now))
    }

    /// Whether the answer of a check of `revision` may be used: only if no edit has come
    /// since. An older answer is shown dimmed and marked as out of date by the caller, or
    /// dropped.
    pub fn accept(&self, revision: u64) -> bool {
        self.latest == Some(revision)
    }

    fn remaining(&self, now: u64) -> u64 {
        self.quiet_ms
            .saturating_sub(now.saturating_sub(self.last_edit_ms))
    }
}
