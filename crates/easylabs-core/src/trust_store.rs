//! The decisions of the user on this machine: which project folders may run, and which
//! runs may use the free profile.
//!
//! They are kept in `trust.json` in the settings folder of the user, never in a project
//! folder. Every change is a read, change and write under the lock file `trust.lock`, so
//! two programs that decide at the same moment do not lose each other's decision. A lock
//! that another program holds for longer than [`LOCK_WAIT`] ends in an error, not in a wait
//! without end.
//!
//! Reading needs nothing a change needs: the file is always replaced as a whole
//! ([`write_atomic`]), so a reader sees one complete version without the lock, and it neither
//! waits for a program that holds the lock nor makes a folder or a file. A program that
//! hangs while it holds the lock, or a settings folder that cannot be written, keeps no
//! project from opening.
//!
//! While the file is replaced on Windows, a reader can be told for a moment that there is none,
//! and a virus scanner may hold a new file for a moment. Neither takes the approval away from a
//! project or stops a group of runs: the file is looked at again before the answer counts.

use crate::CoreError;
use easylabs_ir::{
    FreeConfirmation, MAX_JSON_BYTES, ProjectTrust, ReadError, RunIdentity, SCHEMA_VERSION,
    SafetyProfile, WriteOptions, command_to_take_back, is_missing, look_patiently, read_bounded,
    write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The name of the file of decisions in the settings folder.
const TRUST_FILE: &str = "trust.json";
/// The name of the lock file beside it.
const LOCK_FILE: &str = "trust.lock";
/// How long a change waits for the lock of the settings.
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// How often the lock is tried while it waits.
const LOCK_POLL: Duration = Duration::from_millis(20);
/// The pauses before a file of decisions that cannot be opened or read is tried again.
const READ_PAUSES: [Duration; 3] = [
    Duration::from_millis(25),
    Duration::from_millis(75),
    Duration::from_millis(200),
];

/// A project folder the user allows runs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedFolder {
    folder: PathBuf,
    up_to: SafetyProfile,
}

/// A run the user confirmed for the free profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmedRun {
    folder: PathBuf,
    run_id: String,
    recipe_sha256: String,
}

/// The content of `trust.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustFile {
    schema_version: u32,
    projects: Vec<ApprovedFolder>,
    free_runs: Vec<ConfirmedRun>,
}

impl Default for TrustFile {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            projects: Vec::new(),
            free_runs: Vec::new(),
        }
    }
}

/// The decisions in `bytes`, read the one way every reader of the settings reads them.
fn decode(bytes: &[u8]) -> Result<TrustFile, String> {
    let file: TrustFile = crate::protocol::decode_line(bytes)?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "it states schema version {}, this build reads version {SCHEMA_VERSION}",
            file.schema_version
        ));
    }
    Ok(file)
}

/// Whether `bytes` are a file of decisions this build reads; if not, why not.
pub(crate) fn check_decisions(bytes: &[u8]) -> Result<(), String> {
    decode(bytes).map(drop)
}

/// The decisions in the settings folder `folder`.
#[derive(Debug, Clone)]
pub(crate) struct TrustStore {
    folder: PathBuf,
}

impl TrustStore {
    /// The decisions kept in `folder`.
    pub(crate) fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
        }
    }

    /// What the user decided about the project folder `project` (a canonical path), read
    /// without the lock (see the module); nothing is read once `cancelled` says yes.
    pub(crate) fn trust_of(
        &self,
        project: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ProjectTrust, CoreError> {
        if cancelled() {
            return Err(CoreError::Settings {
                path: self.folder.join(TRUST_FILE).display().to_string(),
                detail: "the reading of them was cancelled".to_owned(),
            });
        }
        let file = self.read()?;
        Ok(file
            .projects
            .iter()
            .find(|entry| entry.folder == project)
            .map_or(ProjectTrust::ReadOnly, |entry| ProjectTrust::Approved {
                up_to: entry.up_to,
            }))
    }

    /// Records that the user allows runs in `project` up to the profile `up_to`.
    pub(crate) fn approve(&self, project: &Path, up_to: SafetyProfile) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        let mut file = self.read()?;
        file.projects.retain(|entry| entry.folder != project);
        file.projects.push(ApprovedFolder {
            folder: project.to_owned(),
            up_to,
        });
        self.write(&file)
    }

    /// Withdraws what the user decided about the folder `project` and its runs, before a
    /// project from elsewhere is put there: it opens for reading only then. Nothing is written
    /// if nothing was decided.
    pub(crate) fn withdraw(&self, project: &Path) -> Result<(), CoreError> {
        let before = self.read()?;
        let decided = before.projects.iter().any(|entry| entry.folder == project)
            || before.free_runs.iter().any(|entry| entry.folder == project);
        if !decided {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut file = self.read()?;
        file.projects.retain(|entry| entry.folder != project);
        file.free_runs.retain(|entry| entry.folder != project);
        self.write(&file)
    }

    /// Records the user's confirmation of the free profile for `run`.
    ///
    /// Only a request of the user calls this: the command line with `--confirm-free`, or
    /// the window after asking. The record says what the user confirmed; it grants no later
    /// start or continuation, each needs a confirmation of its own.
    pub(crate) fn confirm_free(&self, run: &RunIdentity) -> Result<FreeConfirmation, CoreError> {
        let _lock = self.lock()?;
        let mut file = self.read()?;
        let entry = ConfirmedRun {
            folder: run.project.clone(),
            run_id: run.run_id.clone(),
            recipe_sha256: run.recipe_sha256.clone(),
        };
        if !file.free_runs.contains(&entry) {
            file.free_runs.push(entry);
            self.write(&file)?;
        }
        Ok(FreeConfirmation::given_by_user(run.clone()))
    }

    /// Takes the lock file for a change. Once a change waits for it, it is not given up.
    fn lock(&self) -> Result<File, CoreError> {
        fs::create_dir_all(&self.folder)
            .map_err(|error| self.refused("creating the settings folder", &self.folder, &error))?;
        let path = self.folder.join(LOCK_FILE);
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|error| self.refused("opening the lock of the settings", &path, &error))?;
        let deadline = crate::deadline_after(LOCK_WAIT);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(error)) => {
                    return Err(CoreError::io("locking the settings", &path, &error));
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(CoreError::Settings {
                        path: path.display().to_string(),
                        detail: format!(
                            "another program has kept them in use for more than {} seconds",
                            LOCK_WAIT.as_secs()
                        ),
                    });
                }
            }
        }
    }

    /// The error for the step `operation` on `path`, which the system refused with `error`.
    fn refused(&self, operation: &'static str, path: &Path, error: &io::Error) -> CoreError {
        let given_back = (error.kind() == ErrorKind::PermissionDenied)
            .then(|| self.of_another_account())
            .flatten();
        given_back.unwrap_or_else(|| CoreError::io(operation, path, error))
    }

    /// The error for a settings folder that belongs to another account; `None` if it does not.
    fn of_another_account(&self) -> Option<CoreError> {
        let variable = |name: &str| std::env::var_os(name);
        command_to_take_back(&self.folder, &[LOCK_FILE, TRUST_FILE], &variable)
            .map(|command| CoreError::SettingsOfAnotherAccount { command })
    }

    /// Takes the lock of the settings for a change of their files that is not a decision of
    /// this store, such as taking over the decisions of an earlier version. It ends when the
    /// file is closed.
    pub(crate) fn lock_for_change(&self) -> Result<File, CoreError> {
        self.lock()
    }

    fn read(&self) -> Result<TrustFile, CoreError> {
        let path = self.folder.join(TRUST_FILE);
        let unusable = |detail: String| CoreError::Settings {
            path: path.display().to_string(),
            detail,
        };
        match self.read_patiently(&path) {
            Ok(Some(bytes)) => decode(&bytes).map_err(unusable),
            Ok(None) => Ok(TrustFile::default()),
            Err(error) => Err(self
                .of_another_account()
                .unwrap_or_else(|| unusable(error.to_string()))),
        }
    }

    /// The bytes of the file of decisions `path`; none only if there surely is no such file.
    fn read_patiently(&self, path: &Path) -> Result<Option<Vec<u8>>, ReadError> {
        let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
        let mut pauses = READ_PAUSES.iter();
        loop {
            let error = match read_bounded(path, limit) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error) => error,
            };
            if is_missing(path) {
                // Whoever writes decisions makes the lock file first: without it there never
                // were any, and nobody has to wait for them.
                let never_written = is_missing(&self.folder.join(LOCK_FILE));
                let gone =
                    || look_patiently(path).is_err_and(|look| look.kind() == ErrorKind::NotFound);
                if never_written || gone() {
                    return Ok(None);
                }
            }
            match pauses.next() {
                Some(pause) if matches!(error, ReadError::File { .. }) => thread::sleep(*pause),
                _ => return Err(error),
            }
        }
    }

    /// Replaces the settings file with `file`, unless it would be larger than the file may
    /// be read with: a decision that does not fit is refused, and the file stays readable.
    fn write(&self, file: &TrustFile) -> Result<(), CoreError> {
        let path = self.folder.join(TRUST_FILE);
        let unusable = |detail: String| CoreError::Settings {
            path: path.display().to_string(),
            detail,
        };
        let mut bytes =
            serde_json::to_vec_pretty(file).map_err(|error| unusable(error.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() > MAX_JSON_BYTES {
            return Err(unusable(format!(
                "with this decision it would hold {} bytes, more than the {MAX_JSON_BYTES} \
                 bytes it may hold; the decision was not recorded",
                bytes.len()
            )));
        }
        // The settings file is replaced as a whole on purpose; the lock keeps every other
        // writer out meanwhile.
        write_atomic(&path, &bytes, WriteOptions { overwrite: true })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{TRUST_FILE, TrustStore};
    use easylabs_ir::{ProjectTrust, SafetyProfile};
    use std::{
        fs, io,
        path::{Path, PathBuf},
        thread,
        time::Duration,
    };

    const APPROVED: ProjectTrust = ProjectTrust::Approved {
        up_to: SafetyProfile::Standard,
    };

    /// A settings folder for the test `name`, removed again when the test ends in any way.
    struct Settings(PathBuf);

    impl Settings {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("easylabs-trust-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Settings {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What a reader can see for a moment while another program replaces the file.
    #[test]
    fn a_project_stays_allowed_while_the_file_of_decisions_is_replaced() {
        let settings = Settings::new("replaced");
        let store = TrustStore::new(&settings.0);
        let project = Path::new("lab");
        store.approve(project, SafetyProfile::Standard).unwrap();
        let path = settings.0.join(TRUST_FILE);
        let aside = settings.0.join("aside");
        fs::rename(&path, &aside).unwrap();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            fs::rename(aside, path).unwrap();
        });
        let found = store.trust_of(project, &|| false);
        other.join().unwrap();
        assert_eq!(found.unwrap(), APPROVED);
    }

    #[test]
    fn a_folder_without_decisions_allows_nothing() {
        let settings = Settings::new("none");
        let store = TrustStore::new(&settings.0);
        let found = store.trust_of(Path::new("lab"), &|| false).unwrap();
        assert_eq!(found, ProjectTrust::ReadOnly);
        // Also once the file is gone for good.
        store
            .approve(Path::new("lab"), SafetyProfile::Standard)
            .unwrap();
        fs::remove_file(settings.0.join(TRUST_FILE)).unwrap();
        let found = store.trust_of(Path::new("lab"), &|| false).unwrap();
        assert_eq!(found, ProjectTrust::ReadOnly);
    }

    /// A folder this account made itself is not said to be somebody else's, whatever the system refuses.
    #[test]
    fn a_step_that_is_refused_in_the_own_folder_keeps_its_own_error() {
        let settings = Settings::new("refused");
        let store = TrustStore::new(&settings.0);
        assert_eq!(store.of_another_account(), None);
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::StorageFull] {
            let error = store.refused("a step", &settings.0, &kind.into());
            assert_eq!(error.code(), "EL-CORE-001", "{error}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_file_of_decisions_held_for_a_moment_is_read_all_the_same() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let settings = Settings::new("held");
        let store = TrustStore::new(&settings.0);
        let project = Path::new("lab");
        store.approve(project, SafetyProfile::Standard).unwrap();
        // As a virus scanner opens it: nobody else may read it meanwhile.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(settings.0.join(TRUST_FILE))
            .unwrap();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            drop(held);
        });
        let found = store.trust_of(project, &|| false);
        other.join().unwrap();
        assert_eq!(found.unwrap(), APPROVED);
    }
}
