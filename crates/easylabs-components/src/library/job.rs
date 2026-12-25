//! A load that runs on a thread of its own, so that the window never waits for it.

use super::{Agreement, FreeSpace, Library, LibraryError, Loaded, Transport};
use crate::CancelSignal;
use std::{
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
};

/// A load running in the background, started with [`Library::start_load`].
///
/// Its progress shows in the state of its entry ([`Library::view`]); `notify` is called when
/// there is something new to show. Dropping the handle lets the load run on to its end.
#[derive(Debug)]
pub struct LoadJob {
    id: String,
    cancel: CancelSignal,
    result: Arc<Mutex<Option<Result<Loaded, LibraryError>>>>,
    thread: Option<JoinHandle<()>>,
}

impl LoadJob {
    /// The id of the entry being loaded.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Asks the load to stop. What came stays for the next load.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Whether the load has ended.
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// The result, once the load has ended; it is handed out once.
    pub fn take_result(&mut self) -> Option<Result<Loaded, LibraryError>> {
        if !self.is_finished() {
            return None;
        }
        self.join();
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Waits for the end of the load and returns its result.
    pub fn wait(mut self) -> Result<Loaded, LibraryError> {
        self.join();
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| Err(stopped(&self.id)))
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            // A panic of the thread leaves no result; `wait` reports it.
            let _ = thread.join();
        }
    }
}

fn stopped(id: &str) -> LibraryError {
    LibraryError::Io {
        operation: "loading",
        path: id.to_owned(),
        detail: "the load stopped without a result".to_owned(),
    }
}

impl Library {
    /// Starts [`Library::load`] of the entry of `agreement` on a thread of its own and
    /// returns at once. `notify` is called whenever the shown progress changes (at most
    /// about a thousand times per load) and once at the end; a window asks for a new frame
    /// there.
    pub fn start_load(
        self: &Arc<Self>,
        agreement: Agreement,
        transport: Arc<dyn Transport>,
        space: Arc<dyn FreeSpace>,
        notify: Box<dyn Fn() + Send>,
    ) -> LoadJob {
        let id = agreement.id().to_owned();
        let cancel = CancelSignal::new();
        let result = Arc::new(Mutex::new(None));
        let library = Arc::clone(self);
        let job_cancel = cancel.clone();
        let job_result = Arc::clone(&result);
        let spawned = std::thread::Builder::new()
            .name(format!("easylabs-library-{id}"))
            .spawn(move || {
                let mut shown: Option<(u8, usize, u64)> = None;
                let mut progress = |report: &super::LoadProgress| {
                    let step = (
                        report.phase as u8,
                        report.progress.file_index,
                        permille(report.progress.bytes_done, report.progress.bytes_total),
                    );
                    if shown != Some(step) {
                        shown = Some(step);
                        notify();
                    }
                };
                let outcome = library.load(
                    &agreement,
                    transport.as_ref(),
                    space.as_ref(),
                    &mut progress,
                    &job_cancel,
                );
                *job_result.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
                notify();
            });
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(error) => {
                *result.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(Err(LibraryError::Io {
                        operation: "starting a thread for",
                        path: id.clone(),
                        detail: error.to_string(),
                    }));
                None
            }
        };
        LoadJob {
            id,
            cancel,
            result,
            thread,
        }
    }
}

fn permille(done: u64, total: u64) -> u64 {
    if total == 0 {
        return 1000;
    }
    u64::try_from(u128::from(done.min(total)) * 1000 / u128::from(total)).unwrap_or(1000)
}
