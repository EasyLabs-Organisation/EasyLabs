//! How a program of EasyLabs begins: first it is made sure that the folder holds one whole
//! version, then the program holds the lock that keeps an update away for as long as it runs.
//!
//! The window and the command line begin like this before they do anything else, also where they
//! may only read the folder. The worker does not: only programs that hold the lock start it.

use crate::{
    InUse, InstallError, Installation, Version,
    lock::{self, Asked, PAUSE},
    swap::Settled,
};
use std::{
    thread,
    time::{Duration, Instant},
};

/// How long the window an exchange opened waits for the old program to end.
const OLD_PROGRAM: Duration = Duration::from_secs(3 * 60);

/// How long the file of the old program may take to go once that program has ended.
const OLD_FILE: Duration = Duration::from_secs(5);

/// How a program of EasyLabs may go on.
#[derive(Debug)]
pub enum Begun {
    /// It goes on.
    Go {
        /// Says for as long as it lives that a program of EasyLabs runs from the folder. Where
        /// there is nothing to hold, because no update can be made there, it says why, which
        /// keeps nobody from running EasyLabs.
        in_use: Result<InUse, InstallError>,
        /// Whether an update was cut short before, and its files were put back just now.
        interrupted: bool,
    },
    /// The file of this program is another version by now: that one has to be started, and this
    /// one ends.
    Again {
        /// Whether an update was cut short before, and its files were put back just now.
        interrupted: bool,
    },
}

impl Installation {
    /// Begins a program of the version `current`. An exchange that is not over, as a power cut
    /// leaves one, is settled first; one that another program is making is waited for, up to
    /// `patience`.
    ///
    /// # Errors
    ///
    /// The program must not go on: [`InstallError::BeingReplaced`] if the exchange is still
    /// being made, [`InstallError::NotUndone`] if a file cannot be put back, and
    /// [`InstallError::OtherAccount`] or [`InstallError::NotWritable`] if nobody can look whether
    /// one is over.
    pub fn begin(&self, current: &Version, patience: Duration) -> Result<Begun, InstallError> {
        self.begin_with(current, patience, Duration::ZERO, false)
    }

    /// Begins the window an exchange opened, after it said that it is open
    /// ([`Installation::window_is_open`]): waits until the old program has ended, and removes
    /// what is left of its version. That can take a while and belongs on a thread of its own.
    ///
    /// # Errors
    ///
    /// Those of [`Installation::begin`].
    pub fn begin_after_exchange(&self, current: &Version) -> Result<Begun, InstallError> {
        self.begin_with(current, OLD_PROGRAM, OLD_FILE, true)
    }

    /// Begins a program of `current`. What an update left has the time `tidying` to go.
    /// `changed` says that the folder may hold another version than when the program started.
    pub(crate) fn begin_with(
        &self,
        current: &Version,
        patience: Duration,
        tidying: Duration,
        mut changed: bool,
    ) -> Result<Begun, InstallError> {
        let go_without = |why| {
            let in_use = Err(why);
            let interrupted = false;
            Ok(Begun::Go {
                in_use,
                interrupted,
            })
        };
        if matches!(self.list(), Ok(None)) && !self.is_unsettled() {
            return go_without(InstallError::SelfBuilt);
        }
        let started = Instant::now();
        let asked = loop {
            match self.ask_for_the_lock() {
                Ok(Asked::Busy) if started.elapsed() < patience => {
                    changed = true;
                    thread::sleep(PAUSE);
                }
                asked => break asked,
            }
        };
        let (in_use, settled) = match asked {
            Ok(Asked::Alone(mut in_use)) => {
                let settled = match self.settle_within(patience) {
                    Err(_) if self.goes_on_whole() => Settled::Kept,
                    settled => settled?,
                };
                // What does not go now goes at a later start. All of it stays while another program
                // is here, which let go of the lock only to hold it alone: it may need what lies
                // ready.
                if !in_use.list_is_locked() {
                    let _ = self.tidy(tidying);
                }
                in_use.shared()?;
                (in_use, settled)
            }
            Ok(Asked::Together(in_use)) => (in_use, Settled::Nothing),
            Ok(Asked::Busy) => return Err(InstallError::BeingReplaced),
            // Without the lock nobody may put the files back, and nobody runs a mixture.
            Err(why) if self.is_unsettled() => {
                return Err(self.held_up_by(&why));
            }
            Err(why) => return go_without(why),
        };
        // It may only read: somebody who may write has to put the files back.
        if let Some(why) = in_use.hindrance()
            && self.is_unsettled()
        {
            return Err(self.held_up_by(why));
        }
        let interrupted = settled == Settled::PutBack;
        changed |= settled != Settled::Nothing;
        let list = self.list().ok().flatten();
        if changed && list.is_some_and(|list| list.version() != current) {
            return Ok(Begun::Again { interrupted });
        }
        Ok(Begun::Go {
            in_use: Ok(in_use),
            interrupted,
        })
    }

    /// Why no program begins while `why` keeps this one from looking whether an exchange is over, or
    /// from ending it.
    fn held_up_by(&self, why: &InstallError) -> InstallError {
        match why {
            // One command gives the folder back, and the next start goes on from there.
            InstallError::OtherAccount { .. } => why.clone(),
            // Nobody could look, so nobody can say that an update was cut short.
            why if self.is_closed() => why.clone(),
            why => InstallError::not_undone(&self.own_name(), why),
        }
    }

    /// Asks once for the lock. Holding it together with others counts only while nothing is
    /// left to settle, for which it has to be held alone. Who may only read the folder can never
    /// hold it like that ([`InUse::hindrance`]).
    fn ask_for_the_lock(&self) -> Result<Asked, InstallError> {
        if self.system().is_bundle() {
            return match lock::ask_on_list(self, self.hindrance_beside())? {
                Asked::Together(in_use) if in_use.hindrance().is_none() && self.is_unsettled() => {
                    Ok(Asked::Busy)
                }
                asked => Ok(asked),
            };
        }
        let file = match self.make_own_folder().and_then(|()| lock::open(self)) {
            Ok(file) => file,
            Err(error) => return lock::ask_to_read(self, self.kept_out_by(error)),
        };
        match lock::ask(self, file).map_err(InstallError::drive_cannot)? {
            Asked::Together(_) if self.is_unsettled() => Ok(Asked::Busy),
            asked => Ok(asked),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{InstallError, Installation, System};
    use std::{
        fs,
        io::{self, ErrorKind},
        path::Path,
    };

    /// A program is not told that an update was cut short when nobody could look whether one was:
    /// the folder of the update belongs to another account, and one command gives it back.
    #[test]
    fn a_folder_of_another_account_is_not_called_an_update_that_was_cut_short() {
        let installation = Installation::new(Path::new("EasyLabs"), System::LINUX);
        let foreign = InstallError::OtherAccount {
            folder: "easylabs-update".to_owned(),
            command: "sudo".to_owned(),
        };
        assert_eq!(installation.held_up_by(&foreign), foreign);
        let refused = InstallError::not_writable("no");
        let held_up = installation.held_up_by(&refused);
        assert_eq!(held_up.code(), "EL-UPDATE-081", "{held_up}");
    }

    /// What this account made itself, and a failure of another kind, are no reason for the command.
    #[test]
    fn only_what_belongs_to_another_account_is_said_to() {
        let folder = std::env::temp_dir().join(format!("easylabs-kept-out-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("easylabs-update")).unwrap();
        let installation = Installation::new(&folder, System::LINUX);
        let said = [ErrorKind::PermissionDenied, ErrorKind::StorageFull]
            .map(|kind| installation.kept_out_by(io::Error::from(kind)));
        fs::remove_dir_all(&folder).unwrap();
        for why in said {
            assert!(matches!(why, InstallError::NotWritable { .. }), "{why}");
        }
    }
}
