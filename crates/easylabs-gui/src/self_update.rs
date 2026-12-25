//! How EasyLabs puts a newer version in its own place, as far as the program with the window
//! has a part in it.
//!
//! [`SelfUpdate`] holds what that takes for as long as the program runs. The window "Updates"
//! gets a newer version ready with it while the person goes on working. The files are exchanged
//! once the window is closed ([`SelfUpdate::finish`]), and only if it said until then that this
//! would happen.

use easylabs_components::{CancelSignal, library::Transport};
use easylabs_update::{
    Begun, InUse, InstallError, Installation, Keys, Machine, Note, Prepared, Progress,
    ReleaseSource, Releases, Signatures, Statement, SystemClock, ThisMachine, Version,
    package_transport,
};
use std::{
    mem,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long another program of EasyLabs, for example a command of an agent, has to end once the
/// window is closed.
const OTHERS: Duration = Duration::from_secs(10);

/// How long the new window may take to open. A virus scanner may read all of its program first.
const NEW_WINDOW: Duration = Duration::from_secs(2 * 60);

/// What an update of this EasyLabs takes.
pub struct SelfUpdate {
    installation: Installation,
    /// Whose releases count; `None` while the project has no keys.
    signatures: Option<Arc<dyn Signatures>>,
    /// Loads the files of a release.
    files: Arc<dyn Transport>,
    machine: Arc<dyn Machine>,
    /// Keeps an update of another program away, or why EasyLabs cannot replace itself here. Held
    /// by the task that gets a version ready, so no frame ever asks for it.
    in_use: Mutex<Result<InUse, InstallError>>,
    /// Why an update did not happen, if this window is to say so.
    note: Option<Note>,
    /// Whether the program that made an update waits for this window.
    awaited: Arc<AtomicBool>,
    /// The version that takes the place of this one once the window is closed.
    agreed: Mutex<Option<Prepared>>,
}

/// A newer version that is ours.
#[derive(Debug)]
pub(crate) struct Offer {
    /// What was signed about it.
    pub(crate) statement: Statement,
    /// Why EasyLabs cannot put it in its own place here; `None` if it can.
    pub(crate) by_hand: Option<InstallError>,
}

impl SelfUpdate {
    /// For the EasyLabs of `installation`, with what its start brought
    /// ([`easylabs_update::Open::Now`]).
    pub fn new(
        installation: Installation,
        in_use: Result<InUse, InstallError>,
        note: Option<Note>,
    ) -> Self {
        let keys = Keys::project();
        let is_set_up = keys.are_set_up();
        let signatures = is_set_up.then(|| Arc::new(keys) as Arc<dyn Signatures>);
        Self {
            installation,
            signatures,
            files: Arc::new(package_transport()),
            machine: Arc::new(ThisMachine),
            in_use: Mutex::new(in_use),
            note,
            awaited: Arc::default(),
            agreed: Mutex::default(),
        }
    }

    /// For the window an update opened, whose old program waits for it
    /// ([`easylabs_update::Open::Awaited`]). `awaited` says so until that program knows that the
    /// window is open. Nothing may hold up the end of this program for as long.
    pub fn awaited(installation: Installation, awaited: Arc<AtomicBool>) -> Self {
        awaited.store(true, Ordering::SeqCst);
        Self {
            awaited,
            ..Self::new(installation, Err(InstallError::BeingReplaced), None)
        }
    }

    /// The same with `signatures` that count, with `files` as the way to a release, and on the
    /// computer `machine`.
    #[must_use]
    pub fn with(
        mut self,
        signatures: Arc<dyn Signatures>,
        files: Arc<dyn Transport>,
        machine: Arc<dyn Machine>,
    ) -> Self {
        self.signatures = Some(signatures);
        self.files = files;
        self.machine = machine;
        self
    }

    /// Why an update did not happen, if this window is to say so.
    pub(crate) fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    /// Whether the program that made an update waits for this window.
    pub(crate) fn is_awaited(&self) -> bool {
        self.awaited.load(Ordering::SeqCst)
    }

    /// What the release `asked` says about itself, for the person to read before they agree;
    /// `None` while EasyLabs knows no signature. Sends one request, and those it is sent on to.
    pub(crate) fn offer(
        &self,
        asked: &Version,
        current: &Version,
        source: &ReleaseSource,
        stop: &CancelSignal,
    ) -> Option<Result<Offer, InstallError>> {
        let signatures = self.signatures.as_deref()?;
        let system = self.installation.system();
        let statement = self
            .releases(source, stop)
            .statement(asked, current, system, signatures);
        Some(statement.map(|statement| Offer {
            statement,
            by_hand: match &*lock(&self.in_use) {
                Ok(in_use) => in_use.hindrance().cloned(),
                Err(why) => Some(why.clone()),
            },
        }))
    }

    /// Gets the version `statement` speaks of ready beside this one, see
    /// [`Installation::prepare`].
    pub(crate) fn prepare(
        &self,
        current: &Version,
        statement: &Statement,
        source: &ReleaseSource,
        stop: &CancelSignal,
        told: &mut dyn FnMut(Progress),
    ) -> Result<Prepared, InstallError> {
        let mut in_use = lock(&self.in_use);
        let in_use = in_use.as_mut().map_err(|why| why.clone())?;
        self.installation.prepare(
            in_use,
            current,
            statement,
            &self.releases(source, stop),
            self.machine.as_ref(),
            told,
        )
    }

    fn releases<'a>(&'a self, source: &'a ReleaseSource, stop: &'a CancelSignal) -> Releases<'a> {
        Releases {
            source,
            transport: self.files.as_ref(),
            clock: &SystemClock,
            stop,
        }
    }

    /// Tells the program that made an update that this window is open, so that the version
    /// `current` counts, waits for its end and begins like every program then. `false` if this
    /// window has to close, because the old version is back.
    pub(crate) fn arrive(&self, current: &Version) -> bool {
        if self.installation.window_is_open().is_err() {
            return false;
        }
        self.awaited.store(false, Ordering::SeqCst);
        let in_use = match self.installation.begin_after_exchange(current) {
            Ok(Begun::Go { in_use, .. }) => in_use,
            Ok(Begun::Again { .. }) => return false,
            // This version counts, and cannot be replaced before its next start.
            Err(why) => Err(why),
        };
        *lock(&self.in_use) = in_use;
        true
    }

    /// `prepared` takes the place of this version once the window is closed.
    pub(crate) fn agree(&self, prepared: Prepared) {
        *lock(&self.agreed) = Some(prepared);
    }

    /// Exchanges the files and opens the new window, if the person left the last one with that.
    /// For the very end of the program, when its own window is closed. If the update does not
    /// happen, the old window opens again and says why.
    ///
    /// # Errors
    ///
    /// Not even the old window opens again.
    pub fn finish(&self) -> Result<(), InstallError> {
        let Some(prepared) = lock(&self.agreed).take() else {
            return Ok(());
        };
        let mut in_use = mem::replace(&mut *lock(&self.in_use), Err(InstallError::BeingReplaced))?;
        // Beside another program the exchange does not happen, and the reason is told there.
        let _ = in_use.alone(OTHERS);
        prepared.replace(in_use, self.machine.as_ref(), NEW_WINDOW)
    }
}

impl std::fmt::Debug for SelfUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SelfUpdate")
            .field("installation", &self.installation)
            .field("note", &self.note)
            .field("awaited", &self.is_awaited())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
