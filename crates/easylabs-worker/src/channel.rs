//! The two ends of the protocol on the worker's side: lines to the core, and the watch for
//! a cancel request while it trains or tries a model out.

use crate::Outcome;
use easylabs_core::{
    Failure,
    protocol::{WorkerMessage, read_line_bounded},
};
use easylabs_ir::MAX_JSON_BYTES;
use std::{
    io::{BufRead, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// The output of the worker: one JSON object per line, flushed after each.
pub(crate) struct Output<W: Write> {
    writer: W,
}

impl<W: Write> Output<W> {
    /// The output to `writer`.
    pub(crate) fn new(writer: W) -> Self {
        Self { writer }
    }

    /// Writes `message` as one line. Returns whether the core can still be reached.
    pub(crate) fn send(&mut self, message: &WorkerMessage) -> bool {
        let Ok(mut line) = serde_json::to_string(message) else {
            return false;
        };
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .and_then(|()| self.writer.flush())
            .is_ok()
    }

    /// Reports `failure` and returns how the worker ends.
    pub(crate) fn fail(&mut self, failure: &Failure) -> Outcome {
        let message = WorkerMessage::Failure {
            failure: failure.clone(),
        };
        if self.send(&message) {
            Outcome::Failed
        } else {
            Outcome::Broken
        }
    }
}

/// Whether the core asked the worker to stop.
#[derive(Debug, Clone, Default)]
pub(crate) struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    /// Whether a stop was asked for.
    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// The flag itself, for a computation that looks at it on its own.
    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.0
    }

    /// Asks for a stop.
    pub(crate) fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Reads the rest of the input on a thread of its own and returns the flag it sets.
///
/// After the order the core writes nothing but the cancel line, and it closes the input to
/// cancel as well; so whatever comes next (the cancel line, the end of the input, or
/// anything else) means stop. If no thread can be started the flag is set at once: a run
/// that could not be stopped is worse than one that stops.
pub(crate) fn watch_input<R: BufRead + Send + 'static>(mut reader: R) -> CancelFlag {
    let flag = CancelFlag::default();
    let watched = flag.clone();
    // The thread ends with the input; the process does not wait for it.
    let started = thread::Builder::new()
        .name("cancel-watch".to_owned())
        .spawn(move || {
            let _ = read_line_bounded(&mut reader, MAX_JSON_BYTES);
            watched.set();
        });
    if started.is_err() {
        flag.set();
    }
    flag
}
