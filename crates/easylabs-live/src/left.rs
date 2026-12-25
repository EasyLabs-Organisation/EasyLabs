//! The temporary files the core could not remove, kept until the window asks for them.
//!
//! Every call of the core that writes, and every job, hands on what it could not remove.
//! The window tells the user once; a file is never passed over in silence.

use crate::shown::Shown;
use easylabs_ir::LeftOver;
use easylabs_workbench::LeftBehind;
use std::sync::{Mutex, PoisonError};

/// The most files that wait for the window. It asks in every frame, so more than a few only
/// wait while no window looks; the first ones are kept.
const MOST: usize = 256;

/// The files that wait for the window.
#[derive(Debug, Default)]
pub(crate) struct LeftBoard {
    waiting: Mutex<Vec<LeftBehind>>,
}

impl LeftBoard {
    /// Notes `left`, named as `shown` shows it; a file that waits already is noted once.
    pub(crate) fn note<'a>(&self, left: impl IntoIterator<Item = &'a LeftOver>, shown: &Shown) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        for left in left {
            let noted = LeftBehind {
                file: shown.text(&left.shown),
                reason: shown.text(&left.reason),
            };
            if waiting.len() < MOST && !waiting.contains(&noted) {
                waiting.push(noted);
            }
        }
    }

    /// Everything that waits; afterwards nothing does.
    pub(crate) fn take(&self) -> Vec<LeftBehind> {
        std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::LeftBoard;
    use crate::shown::Shown;
    use easylabs_ir::LeftOver;
    use std::io::ErrorKind;

    #[test]
    fn a_file_that_stays_is_handed_to_the_window_once() {
        let left = LeftOver {
            path: r"C:\Users\someone\lab\graphs\.main.json.7.1.tmp".to_owned(),
            shown: "graphs/.main.json.7.1.tmp".to_owned(),
            reason: "held open".to_owned(),
            kind: ErrorKind::PermissionDenied,
            os_code: None,
        };
        let board = LeftBoard::default();
        board.note([&left, &left], &Shown::default());
        let taken = board.take();
        assert_eq!(taken.len(), 1, "{taken:?}");
        assert_eq!(taken[0].file, "graphs/.main.json.7.1.tmp");
        assert_eq!(taken[0].reason, "held open");
        assert!(board.take().is_empty());
    }
}
