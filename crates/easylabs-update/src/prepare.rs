//! The two halves of an update. While the old window is open, the new version is got ready
//! beside the old one: everything that can stand against it is found out here, and nothing of
//! the old one is touched ([`Installation::prepare`]). Once that window is closed, the files are
//! exchanged and the new window opens, or the old version is back ([`Prepared::exchange`]).
//!
//! On a Mac the program is one folder and exchanged as a whole (`bundle.rs`).

use crate::{
    AFTER_UPDATE, InUse, InstallError, Installation, Machine, PackageList, Releases, Statement,
    UpdateError, Version,
    crash_points::reached,
    folder::{NEW, remove},
    lock::PAUSE,
    swap::Settled,
    unpack,
};
use easylabs_components::CancelSignal;
use std::{fs, thread, time::Duration};

/// How long another program of EasyLabs that is just ending is waited for.
const OTHERS: Duration = Duration::from_secs(1);

/// How long what an earlier update left may take to go.
const LEFT_OVER: Duration = Duration::from_secs(3);

/// What is being done to get a new version ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// It is looked whether a new version can take the place of this one.
    Looking,
    /// The package is being loaded.
    Loading {
        /// The bytes loaded so far.
        done: u64,
        /// The bytes of the whole package.
        total: u64,
    },
    /// The package is being unpacked and checked.
    Unpacking {
        /// The bytes unpacked so far.
        done: u64,
        /// The bytes of all its files.
        total: u64,
    },
    /// Each program of the new version is started once and asked for its version.
    Trying,
}

/// A new version that lies ready beside the old one, checked file by file.
#[derive(Debug, Clone)]
pub struct Prepared {
    installation: Installation,
    list: PackageList,
}

/// An exchange that did not happen.
#[derive(Debug)]
pub struct Failed {
    /// Why.
    pub why: InstallError,
    /// Whether the old version is whole again. If not, the error names the file that is still
    /// missing, and the next program of EasyLabs that starts goes on putting it back.
    pub back: Result<(), InstallError>,
}

impl Installation {
    /// Gets the version `statement` speaks of ready beside `current`, the version of this
    /// program: looks whether it can take its place here, loads its package, unpacks it, and
    /// starts each of its programs once to ask for its version. No file of `current` changes.
    ///
    /// `told` learns how far it is.
    ///
    /// # Errors
    ///
    /// Nothing of the new version stays then. After a stop it is [`UpdateError::Cancelled`].
    pub fn prepare(
        &self,
        in_use: &mut InUse,
        current: &Version,
        statement: &Statement,
        releases: &Releases<'_>,
        machine: &dyn Machine,
        told: &mut dyn FnMut(Progress),
    ) -> Result<Prepared, InstallError> {
        told(Progress::Looking);
        statement.fits(&statement.version, current, self.system())?;
        // Alone, because a program that begins now would tidy up what is tried out here.
        in_use.alone(OTHERS)?;
        let cleared = self
            .check(current, statement.bytes, machine)
            .and_then(|()| self.tidy(LEFT_OVER));
        in_use.shared()?;
        cleared?;
        let ready = self.get_ready(statement, releases, machine, told);
        if ready.is_err() {
            // What does not go now goes at the next start.
            let _ = remove(&self.package_file());
            let _ = fs::remove_dir_all(self.own_file(NEW));
            if self.system().is_bundle() {
                // Only while nothing else is in it.
                let _ = fs::remove_dir(self.own_folder());
            }
        }
        ready
    }

    /// Loads, unpacks and tries out what `statement` was signed for.
    fn get_ready(
        &self,
        statement: &Statement,
        releases: &Releases<'_>,
        machine: &dyn Machine,
        told: &mut dyn FnMut(Progress),
    ) -> Result<Prepared, InstallError> {
        let system = self.system();
        let (file, new) = (self.package_file(), self.new_folder());
        still_wanted(releases.stop)?;
        if system.is_bundle() {
            // Tidying up took it away.
            self.make_own_folder().map_err(InstallError::not_writable)?;
        }
        let package = releases.package(statement, system, &file, &mut |done, total| {
            told(Progress::Loading { done, total });
        })?;
        let mut unpacking = |done, total| told(Progress::Unpacking { done, total });
        let stop = releases.stop;
        let list = if system.is_bundle() {
            self.unpack_image(package, statement, machine, stop, &mut unpacking)?
        } else {
            unpack(package, statement, system, &new, stop, &mut unpacking)?
        };
        remove(&file).map_err(InstallError::disk)?;
        // Two whole programs have nothing in each other's way.
        if !system.is_bundle() {
            self.nothing_in_the_way(&self.ours()?, &list)?;
        }
        told(Progress::Trying);
        for program in system.programs() {
            still_wanted(releases.stop)?;
            // Held until it has answered: what runs is what was checked.
            let held = list.open_program(&new, program)?;
            let said = machine.version(&new.join(program), releases.stop);
            drop(held);
            still_wanted(releases.stop)?;
            let program = file_name_of(program);
            let name = program.strip_suffix(".exe").unwrap_or(program);
            let wanted = format!("{name} {}", list.version());
            match said {
                Ok(said) if said == wanted => {}
                Ok(said) => {
                    let why = format!("it says \"{said}\" and not \"{wanted}\"");
                    return Err(InstallError::silent(program, why));
                }
                Err(why) => return Err(InstallError::silent(program, why)),
            }
        }
        Ok(Prepared {
            installation: self.clone(),
            list,
        })
    }

    /// Opens the window of the version `list`, which is in place now, and waits until it says that
    /// it is open.
    fn open_window(
        &self,
        list: &PackageList,
        machine: &dyn Machine,
        patience: Duration,
    ) -> Result<(), InstallError> {
        let program = self.system().window();
        reached("opening the new window");
        // Held until it runs. From then on the system keeps its file as it is.
        let held = list.open_program(self.folder(), program)?;
        let program = file_name_of(program);
        let mut window = machine
            .start(&self.window(), &[AFTER_UPDATE.into()])
            .map_err(|error| InstallError::silent(program, error))?;
        drop(held);
        // Counted by the pauses: the clock goes on while the computer sleeps, and the window does
        // not.
        let mut waited = Duration::ZERO;
        let why = loop {
            if self.new_window_is_open() {
                return Ok(());
            }
            if window.has_ended() {
                break "it ended before its window was open";
            }
            if waited >= patience {
                // Ended before anybody decides: it cannot say anything any more.
                window.end();
                break "its window did not open in time";
            }
            thread::sleep(PAUSE);
            waited += PAUSE;
        };
        // It may have said so right before its end.
        if self.new_window_is_open() {
            Ok(())
        } else {
            Err(InstallError::silent(program, why))
        }
    }
}

/// The name of the file `path`, written with `/`.
pub(crate) fn file_name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Ends what is not wanted any more.
fn still_wanted(stop: &CancelSignal) -> Result<(), InstallError> {
    if stop.is_cancelled() {
        Err(UpdateError::Cancelled.into())
    } else {
        Ok(())
    }
}

impl Prepared {
    /// The folder it lies ready in.
    pub(crate) fn installation(&self) -> &Installation {
        &self.installation
    }

    /// The version that is ready.
    pub fn version(&self) -> &Version {
        self.list.version()
    }

    /// Exchanges the files and opens the window of the new version, which has `patience` to
    /// say that it is open ([`Installation::window_is_open`]). For the old program once its own
    /// window is closed and it holds the lock `in_use` alone; it ends afterwards.
    ///
    /// # Errors
    ///
    /// [`Failed`] with the reason. The old version is back then, or says what it lacks.
    pub fn exchange(
        &self,
        in_use: &InUse,
        machine: &dyn Machine,
        patience: Duration,
    ) -> Result<(), Box<Failed>> {
        let failed = |why, back| Err(Box::new(Failed { why, back }));
        if !in_use.is_alone() {
            return failed(InstallError::InUse, Ok(()));
        }
        let installation = &self.installation;
        // Held until it is decided which version counts.
        let _other = match installation.hold_other() {
            Ok(other) => other,
            Err(why) => return failed(why, Ok(())),
        };
        let exchanged = if installation.system().is_bundle() {
            installation.exchange_programs(&self.list, machine)
        } else {
            installation.exchange_files(&self.list)
        };
        let done = exchanged.and_then(|()| installation.open_window(&self.list, machine, patience));
        let Err(why) = done else {
            // The new version counts. If the journal does not go yet, the next start ends it.
            if installation.settle().is_ok() {
                installation.remove_itself();
            }
            return Ok(());
        };
        match installation.settle_within(patience) {
            Ok(Settled::Kept) => Ok(()),
            Ok(Settled::Nothing | Settled::PutBack) => failed(why, Ok(())),
            Err(error) => failed(why, Err(error)),
        }
    }
}
