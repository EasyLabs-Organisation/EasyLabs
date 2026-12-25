//! Taking a project folder of the earlier application over into a new project.
//!
//! The work is that of `easylabs-legacy-import`, and so is the rule which folder the new
//! project may go into. The core sees to it that there is room for it, and that nobody has
//! approved it: the old folder may come from someone else, so the new project opens for
//! reading only until the user approves it as any other project from elsewhere
//! ([`Core::trust_project`]).

use crate::{Core, CoreError, PROJECT_FILE, Project, project_new::first_missing};
use easylabs_ir::{LeftOver, ProjectFile, opening_limits};
pub use easylabs_legacy_import::NewFolder;
use easylabs_legacy_import::{
    CopyPlan, LegacyError, LegacyLimits, Migration, MigrationOptions, MigrationState, Survey,
    Watch, check_apart, check_new_folder, migrate_watched, migration_state, recognize,
    survey_watched,
};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
};

/// How many entries of a folder that is no project are looked at to tell whether it is an old
/// project: enough for the files at the top of any old project, and quickly done in a folder
/// that has nothing to do with EasyLabs.
const HINT_ENTRIES: usize = 1_000;
/// How many folders deep that look goes.
const HINT_DEPTH: usize = 3;
/// How many bytes of a file it reads; the format stands at the start of most.
const HINT_BYTES: u64 = 1 << 20;

/// Why an old project cannot be taken over. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OldProjectError {
    /// No file of the folder shows that the earlier application wrote into it.
    #[error("\"{folder}\" holds no file that only the earlier application wrote")]
    NotRecognized {
        /// The folder as the caller gave it.
        folder: String,
    },
    /// The copies of the old files do not fit on the drive of the new folder.
    #[error(
        "the copies of the old files take {needed} bytes, but the drive of the new folder has \
         only {free} bytes left"
    )]
    NotEnoughRoom {
        /// The bytes of the copies.
        needed: u64,
        /// The bytes left on the drive.
        free: u64,
    },
    /// The folder is a project of EasyLabs already.
    #[error("\"{folder}\" is a project of EasyLabs already and can be opened as it is")]
    AlreadyAProject {
        /// The folder as the caller gave it.
        folder: String,
    },
    /// The folder is the new folder of a take-over that stopped part way. The copies in it are
    /// not all files of the old one.
    #[error("\"{folder}\" is the new folder of a take-over that was stopped, not the old one")]
    IsTheNewFolder {
        /// The folder as the caller gave it.
        folder: String,
    },
    /// The project was taken over to the end, and opening it failed after that. The new
    /// folder holds the whole project.
    #[error("\"{folder}\" is taken over completely, but it cannot be opened: {reason}")]
    TakenNotOpened {
        /// The new folder as the caller gave it.
        folder: String,
        /// Why it does not open.
        reason: String,
        /// The temporary files of the take-over and of the opening that stay.
        left_over: Vec<LeftOver>,
    },
    /// The import refused, failed or was stopped. The code is the one of the import. Boxed,
    /// so that every `Result` with an error stays small.
    #[error(transparent)]
    Import(Box<LegacyError>),
}

impl From<LegacyError> for OldProjectError {
    fn from(error: LegacyError) -> Self {
        Self::Import(Box::new(error))
    }
}

impl From<LegacyError> for CoreError {
    fn from(error: LegacyError) -> Self {
        Self::OldProject(error.into())
    }
}

impl OldProjectError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotRecognized { .. } => "EL-CORE-171",
            Self::NotEnoughRoom { .. } => "EL-CORE-172",
            Self::AlreadyAProject { .. } => "EL-CORE-173",
            Self::IsTheNewFolder { .. } => "EL-CORE-174",
            Self::TakenNotOpened { .. } => "EL-CORE-175",
            Self::Import(error) => error.code(),
        }
    }

    /// Every text of the error that may hold a path. The texts of the import name no place of
    /// this machine.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::NotRecognized { folder }
            | Self::AlreadyAProject { folder }
            | Self::IsTheNewFolder { folder } => vec![folder],
            Self::TakenNotOpened { folder, reason, .. } => vec![folder, reason],
            Self::NotEnoughRoom { .. } | Self::Import(_) => Vec::new(),
        }
    }

    /// The part files that stay after the error because they could not be removed.
    pub(crate) fn left_over(&self) -> &[LeftOver] {
        match self {
            Self::Import(error) => error.left_over(),
            Self::TakenNotOpened { left_over, .. } => left_over,
            _ => &[],
        }
    }
}

/// What a folder of the earlier application holds and what becomes of it: what the user sees
/// before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldProject {
    /// The old folder as the caller gave it.
    pub folder: PathBuf,
    /// Every file with its format and what is lost of it, and what was left out.
    pub survey: Survey,
    /// Which files are copied, and which are too large for it.
    pub plan: CopyPlan,
}

/// An old project that was taken over.
#[derive(Debug, Clone, PartialEq)]
pub struct OldProjectTaken {
    /// What became of every old file. The same stands in the file `legacy-import/report.json`
    /// of the new project.
    pub migration: Migration,
    /// The new project, open for reading only: nobody has approved it yet.
    pub project: Project,
}

/// What a folder that does not open as a project may be instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoProject {
    /// A folder of the earlier application.
    OldProject,
    /// A new project whose take-over stopped part way.
    Unfinished,
    /// The new folder of a take-over that runs now, in another window or on the command line.
    Running,
    /// None of these, as far as a quick look tells.
    Unknown,
}

impl Core {
    /// Looks at the folder `old` of the earlier application: every file, its format and what
    /// EasyLabs makes of it. Nothing is written and nothing in the folder is changed.
    ///
    /// `watch` is told how many files were seen and can stop the look. A folder without any
    /// file that only the earlier application wrote is [`OldProjectError::NotRecognized`]; a
    /// project of EasyLabs and a half-finished one are refused too, as both hold copies of old
    /// files that are easily taken for the old project.
    pub fn look_at_old_project(
        &self,
        old: &Path,
        watch: &mut Watch<'_>,
    ) -> Result<OldProject, CoreError> {
        self.look_at_old_project_in(old, watch)
            .map_err(self.as_given(old))
    }

    fn look_at_old_project_in(
        &self,
        old: &Path,
        watch: &mut Watch<'_>,
    ) -> Result<OldProject, CoreError> {
        let folder = || old.display().to_string();
        if old.join(PROJECT_FILE).symlink_metadata().is_ok() {
            return Err(OldProjectError::AlreadyAProject { folder: folder() }.into());
        }
        match migration_state(old) {
            Ok(MigrationState::Running) => return Err(LegacyError::Busy.into()),
            Ok(MigrationState::Incomplete) => {
                return Err(OldProjectError::IsTheNewFolder { folder: folder() }.into());
            }
            Ok(MigrationState::Absent | MigrationState::Complete) | Err(_) => {}
        }
        let limits = self.old_project_limits();
        let survey = survey_watched(old, &limits, watch)?;
        if survey.own_files().next().is_none() {
            return Err(OldProjectError::NotRecognized { folder: folder() }.into());
        }
        let plan = survey.copy_plan(&limits);
        Ok(OldProject {
            folder: old.to_owned(),
            survey,
            plan,
        })
    }

    /// Whether the project in `old` can be taken over into the folder `new`, and whether an
    /// earlier attempt stopped there. Nothing is written.
    ///
    /// Refused is a folder that holds anything else, such as a project
    /// ([`CoreError::FolderNotEmpty`]) or a file beside what a stopped attempt wrote
    /// ([`LegacyError::NotOurs`]), one into which a take-over writes now
    /// ([`LegacyError::Busy`]), one that lies in the old folder or around it, and one on a
    /// drive without room for the copies ([`OldProjectError::NotEnoughRoom`]).
    pub fn check_new_folder(&self, old: &OldProject, new: &Path) -> Result<NewFolder, CoreError> {
        check_new_folder_in(old, new, &self.old_project_limits()).map_err(self.as_given(new))
    }

    /// Takes the project `old` over into the folder `new` under the name `name`; an empty name
    /// names it after the folder.
    ///
    /// The old folder is only read. The new one is made if it does not exist, and
    /// [`Core::check_new_folder`] is asked first. A take-over that stops part way, because
    /// `watch` answers to stop, because the drive is full or because the program ends, leaves
    /// a folder that is no project; the same call goes on there by clearing away what the
    /// stopped one wrote and starting again. Nothing is removed without such a call.
    ///
    /// The new project is as one from elsewhere: what the user decided about its folder
    /// before, for a project that used to be there, is withdrawn first: it opens for reading
    /// only until [`Core::trust_project`] approves it, and agents see nothing of it.
    ///
    /// A project that is finished and then does not open is
    /// [`OldProjectError::TakenNotOpened`]: it must not be taken over a second time.
    pub fn take_over_project(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        watch: &mut Watch<'_>,
    ) -> Result<OldProjectTaken, CoreError> {
        self.take_over_project_in(old, new, name, watch)
            .map_err(self.as_given(new))
    }

    fn take_over_project_in(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        watch: &mut Watch<'_>,
    ) -> Result<OldProjectTaken, CoreError> {
        check_new_folder_in(old, new, &self.old_project_limits())?;
        let options = self.migration_options(new, name)?;
        let made_from = new.symlink_metadata().is_err().then(|| first_missing(new));
        fs::create_dir_all(new)
            .map_err(|error| CoreError::io("creating the folder", new, &error))?;
        let migrated = self.migrate_foreign(old, new, &options, watch);
        if let (Err(_), Some(first)) = (&migrated, &made_from) {
            // `remove_dir` removes only an empty folder: one the attempt wrote into stays.
            for made in new.ancestors() {
                if fs::remove_dir(made).is_err() || made == first {
                    break;
                }
            }
        }
        let migration = migrated?;
        match self.open_project(new) {
            Ok(project) => Ok(OldProjectTaken { migration, project }),
            Err(error) => {
                let mut left_over = migration.left_over;
                left_over.extend(error.left_over().into_iter().cloned());
                Err(OldProjectError::TakenNotOpened {
                    folder: new.display().to_string(),
                    reason: error.to_string(),
                    left_over,
                }
                .into())
            }
        }
    }

    /// Migrates `old` into the existing folder `new`, which nobody has approved or opened to
    /// agents afterwards.
    fn migrate_foreign(
        &self,
        old: &OldProject,
        new: &Path,
        options: &MigrationOptions,
        watch: &mut Watch<'_>,
    ) -> Result<Migration, CoreError> {
        let root = fs::canonicalize(new)
            .map_err(|error| CoreError::io("opening the folder", new, &error))?;
        self.trust_store().withdraw(&root)?;
        self.close_new_project(&root)?;
        let limits = self.old_project_limits();
        migrate_watched(&old.folder, new, options, &limits, watch).map_err(CoreError::from)
    }

    /// What `folder`, which does not open as a project, may be instead. A quick look: only the
    /// first files are read, and a folder that cannot be read is [`NoProject::Unknown`].
    pub fn why_no_project(&self, folder: &Path) -> NoProject {
        match migration_state(folder) {
            Ok(MigrationState::Running) => return NoProject::Running,
            Ok(MigrationState::Incomplete) => return NoProject::Unfinished,
            Ok(MigrationState::Absent | MigrationState::Complete) | Err(_) => {}
        }
        let mut limits = self.old_project_limits();
        limits.max_folder_entries = limits.max_folder_entries.min(HINT_ENTRIES);
        limits.max_folder_depth = limits.max_folder_depth.min(HINT_DEPTH);
        limits.max_probe_bytes = limits.max_probe_bytes.min(HINT_BYTES);
        match recognize(folder, &limits) {
            Ok(Some(_)) => NoProject::OldProject,
            Ok(None) | Err(_) => NoProject::Unknown,
        }
    }

    /// The bounds old files are read and copied within: those a project opens with.
    fn old_project_limits(&self) -> LegacyLimits {
        LegacyLimits::from_limits(&opening_limits(&self.config().hardware))
    }

    /// The options of a migration into `new` under `name`, checked as the project file will be.
    fn migration_options(&self, new: &Path, name: &str) -> Result<MigrationOptions, CoreError> {
        let name = match name.trim() {
            "" => new.file_name().map_or_else(
                || "project".to_owned(),
                |last| last.to_string_lossy().into_owned(),
            ),
            given => given.to_owned(),
        };
        ProjectFile::new(name.clone()).check(&opening_limits(&self.config().hardware))?;
        Ok(MigrationOptions {
            name,
            logical_processors: thread::available_parallelism()
                .ok()
                .and_then(|count| u32::try_from(count.get()).ok()),
        })
    }
}

/// [`Core::check_new_folder`], with the errors as they are made.
///
/// Which folder will do is the rule of the import, and a migration keeps to it by itself. The
/// core asks before that, as it makes the folder and withdraws what the user decided about it.
fn check_new_folder_in(
    old: &OldProject,
    new: &Path,
    limits: &LegacyLimits,
) -> Result<NewFolder, CoreError> {
    check_apart(&old.folder, new)?;
    // The import names no path of this machine, so a folder it could not list is named here.
    if let Err(error) = fs::read_dir(new)
        && !easylabs_ir::nothing_at(new, &error)
    {
        return Err(CoreError::io("reading the folder", new, &error));
    }
    let state = check_new_folder(new, limits).map_err(|error| match error {
        LegacyError::Exists { .. } => CoreError::FolderNotEmpty {
            folder: new.display().to_string(),
        },
        other => other.into(),
    })?;
    // What a stopped attempt wrote is cleared away first, so how much room there is then shows
    // only while the next one writes.
    if state == NewFolder::Free {
        // Where the system does not say how much is free, the copying itself finds out.
        let free = easylabs_caps::free_disk_bytes(new).unwrap_or(u64::MAX);
        room(old.plan.bytes, free)?;
    }
    Ok(state)
}

/// Checks that `needed` bytes fit into the `free` bytes of a drive.
fn room(needed: u64, free: u64) -> Result<(), OldProjectError> {
    if needed > free {
        return Err(OldProjectError::NotEnoughRoom { needed, free });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copies_have_to_fit_on_the_drive() {
        assert_eq!(room(10, 10), Ok(()));
        let error = room(11, 10).expect_err("too much");
        assert_eq!(error.code(), "EL-CORE-172");
        let message = error.to_string();
        assert!(message.contains("11 bytes"), "{message}");
        assert!(message.contains("only 10 bytes"), "{message}");
    }
}
