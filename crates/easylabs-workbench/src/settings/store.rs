//! Reading and writing the settings file, without ever losing a file the program cannot
//! read.

use super::{AppSettings, SETTINGS_SCHEMA_VERSION, migrate::migrate};
use crate::{EasyLabsHome, WbError};
use easylabs_ir::{
    LeftOver, MAX_JSON_BYTES, OwnFile, OwnRemoval, ReadError, RetryLimits, WriteError, WriteLimits,
    WriteOptions, WriteStage, command_to_take_back, look_patiently, read_bounded, remove_own,
    write_atomic, write_atomic_from,
};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Seek},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The lock file beside the settings file. Every save holds it while it reads, merges and
/// writes, so that two windows that save at the same moment do not lose each other's
/// change.
const LOCK_FILE: &str = "settings.lock";
/// How long a save waits for the lock.
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// How often the lock is tried while a save waits.
const LOCK_POLL: Duration = Duration::from_millis(20);
/// The pauses before a settings file that cannot be opened or read is tried again. A virus
/// scanner or a backup may hold it for a moment, and it is not damaged then.
const READ_PAUSES: [Duration; 4] = [
    Duration::from_millis(25),
    Duration::from_millis(75),
    Duration::from_millis(200),
    Duration::from_millis(500),
];

/// What [`AppSettings::load`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsLoad {
    /// There is no settings file yet: the first start.
    Fresh,
    /// The settings file was read.
    Loaded(AppSettings),
    /// The settings file cannot be used: damaged, of a newer version, or not readable. The
    /// program runs on `defaults`; the file stays as it is until the user saves, and is
    /// then set aside, never overwritten.
    Damaged {
        /// The settings to run on.
        defaults: AppSettings,
        /// Why the file cannot be used.
        error: WbError,
    },
}

impl SettingsLoad {
    /// The settings to run on: the ones read, or the defaults.
    pub fn into_settings(self) -> AppSettings {
        match self {
            Self::Loaded(settings)
            | Self::Damaged {
                defaults: settings, ..
            } => settings,
            Self::Fresh => AppSettings::default(),
        }
    }
}

/// What [`AppSettings::save`] did besides writing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveReport {
    /// Where a settings file that could not be read was copied before the new one replaced
    /// it: `settings.damaged-<n>.json`, or `settings.newer-<n>.json` for a file of a
    /// newer version.
    pub set_aside: Option<PathBuf>,
    /// Temporary files of the copy that could not be removed. The copy is complete all the
    /// same; they go with [`easylabs_ir::remove_left_over`] for the name of the copy.
    pub left_over: Vec<LeftOver>,
    /// The settings this save changed that another program had changed as well since the
    /// saving copy was read, written as paths such as `language` or `layouts.saved`: there
    /// the later save won ([`AppSettings::save_changes`]).
    pub overridden: Vec<String>,
}

impl AppSettings {
    /// Reads the settings of `home`. Never writes and never creates anything.
    pub fn load(home: &EasyLabsHome) -> SettingsLoad {
        let path = home.settings_file();
        // Another window that saves right now is not taken for a first start.
        match look_patiently(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return SettingsLoad::Fresh,
            Err(error) => return damaged(unreadable(&error)),
            Ok(found) if !found.is_file() => {
                return damaged(WbError::SettingsUnreadable {
                    detail: format!("\"{SETTINGS_NAME}\" is not a plain file"),
                });
            }
            Ok(_) => {}
        }
        match read(&path).and_then(|bytes| Self::from_json(&bytes)) {
            Ok(settings) => SettingsLoad::Loaded(settings),
            Err(error) => damaged(error),
        }
    }

    /// Writes the settings to `home`, creating the folder if needed.
    ///
    /// Settings that break a rule are refused before anything is touched. A file that is
    /// there and cannot be read (damaged, of a newer version) is first copied aside under a
    /// new name and stays in place until the new file replaces it; the new file is written
    /// atomically, so a crash or a failed write leaves the old one where it was. After a
    /// failed write the copy is removed only if the old file is surely still in place;
    /// otherwise it stays and the error names it.
    ///
    /// The whole file is replaced, under the lock of the settings. A window that changed
    /// a copy it read earlier saves with [`AppSettings::save_changes`], which keeps what
    /// others saved since.
    pub fn save(&self, home: &EasyLabsHome) -> Result<SaveReport, WbError> {
        let bytes = self.to_json()?;
        let _lock = lock(home)?;
        write_locked(home, &bytes)
    }

    /// Saves the changes from `base` to these settings, where `base` is the copy these
    /// settings were made from: under the lock of the settings, the file is read again;
    /// every setting these settings changed from `base` is taken over, every other setting
    /// stays as the file has it now. A setting changed both here and in the file since
    /// `base` takes the value of this save, the later one, and is named in
    /// [`SaveReport::overridden`]. A file that cannot be read counts as `base` and is set
    /// aside as by [`AppSettings::save`].
    ///
    /// Returns the settings as they were saved.
    pub fn save_changes(
        &self,
        base: &AppSettings,
        home: &EasyLabsHome,
    ) -> Result<(AppSettings, SaveReport), WbError> {
        self.to_json()?;
        let _lock = lock(home)?;
        let theirs = match AppSettings::load(home) {
            SettingsLoad::Loaded(settings) => settings,
            SettingsLoad::Fresh | SettingsLoad::Damaged { .. } => base.clone(),
        };
        let (saved, overridden) = self.rebased(base, &theirs);
        let mut report = write_locked(home, &saved.to_json()?)?;
        report.overridden = overridden;
        Ok((saved, report))
    }

    /// The changes from `base` to these settings, made to `theirs` instead: every setting
    /// these settings changed from `base` takes their value, every other setting keeps the
    /// value of `theirs`. Returns the result and the settings `theirs` had changed from
    /// `base` as well, where these settings won. Settings that together break a rule are
    /// replaced by these settings as a whole, and every setting counts as won.
    pub fn rebased(&self, base: &AppSettings, theirs: &AppSettings) -> (AppSettings, Vec<String>) {
        let value = |settings: &AppSettings| serde_json::to_value(settings).unwrap_or(Value::Null);
        let (base_value, mine, theirs_value) = (value(base), value(self), value(theirs));
        let mut overridden = Vec::new();
        let merged = merge(
            Some(&base_value),
            Some(&mine),
            Some(&theirs_value),
            "",
            &mut overridden,
        );
        let checked = merged
            .and_then(|merged| serde_json::from_value::<AppSettings>(merged).ok())
            .map(|mut merged| {
                let limit = usize::try_from(merged.workspace.recent_limit).unwrap_or(usize::MAX);
                merged.recent_projects.truncate(limit);
                merged
            })
            .filter(|merged| merged.check().is_ok());
        match checked {
            Some(merged) => (merged, overridden),
            None if *theirs == *base => (self.clone(), Vec::new()),
            None => (self.clone(), vec!["*".to_owned()]),
        }
    }

    /// Reads settings from the bytes of a settings file: strict JSON (no key twice), a
    /// stated version not newer than this program, an older version brought up to date,
    /// no unknown field, every value within its rules. The list of recent projects is cut
    /// to its limit.
    pub fn from_json(bytes: &[u8]) -> Result<Self, WbError> {
        let value = easylabs_ir::parse(bytes).map_err(|error| match error {
            ReadError::TooLarge { .. } | ReadError::File { .. } => WbError::SettingsUnreadable {
                detail: error.to_string(),
            },
            ReadError::Syntax { .. } | ReadError::DuplicateKey { .. } => WbError::SettingsSyntax {
                detail: error.to_string(),
            },
        })?;
        let version = stated_version(&value)?;
        if version > SETTINGS_SCHEMA_VERSION {
            return Err(WbError::SettingsNewer {
                found: version,
                supported: SETTINGS_SCHEMA_VERSION,
            });
        }
        let value = migrate(value, version)?;
        let settings: Self =
            serde_json::from_value(value).map_err(|error| WbError::SettingsFormat {
                detail: error.to_string(),
            })?;
        let mut settings = settings;
        settings.cut_recent_projects();
        settings.check()?;
        Ok(settings)
    }

    /// The settings as the bytes of a settings file. Refused if they break a rule or are
    /// not of the version this program writes. The list of recent projects is written cut
    /// to its limit.
    pub fn to_json(&self) -> Result<Vec<u8>, WbError> {
        if self.schema_version > SETTINGS_SCHEMA_VERSION {
            return Err(WbError::SettingsNewer {
                found: self.schema_version,
                supported: SETTINGS_SCHEMA_VERSION,
            });
        }
        if self.schema_version != SETTINGS_SCHEMA_VERSION {
            return Err(WbError::SettingsVersion {
                detail: format!(
                    "this program writes format {SETTINGS_SCHEMA_VERSION}, not {}",
                    self.schema_version
                ),
            });
        }
        self.check()?;
        let mut written = self.clone();
        written.cut_recent_projects();
        let mut bytes =
            serde_json::to_vec_pretty(&written).map_err(|error| WbError::SettingsWrite {
                detail: error.to_string(),
            })?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

fn damaged(error: WbError) -> SettingsLoad {
    SettingsLoad::Damaged {
        defaults: AppSettings::default(),
        error,
    }
}

fn unreadable(error: &io::Error) -> WbError {
    WbError::SettingsUnreadable {
        detail: error.to_string(),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, WbError> {
    let mut pauses = READ_PAUSES.iter();
    loop {
        let error = match read_bounded(path, MAX_JSON_BYTES as u64) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        let may_pass = matches!(error, ReadError::File { .. });
        match pauses.next() {
            Some(pause) if may_pass => thread::sleep(*pause),
            _ => {
                return Err(WbError::SettingsUnreadable {
                    detail: error.to_string(),
                });
            }
        }
    }
}

/// The version a settings document states.
fn stated_version(value: &Value) -> Result<u32, WbError> {
    let Value::Object(fields) = value else {
        return Err(WbError::SettingsFormat {
            detail: "the file does not hold an object".to_owned(),
        });
    };
    let stated = fields
        .get("schema_version")
        .ok_or_else(|| WbError::SettingsVersion {
            detail: "the field \"schema_version\" is missing".to_owned(),
        })?;
    stated
        .as_u64()
        .and_then(|version| u32::try_from(version).ok())
        .ok_or_else(|| WbError::SettingsVersion {
            detail: format!("\"schema_version\" is {stated}, not a whole number"),
        })
}

/// The most numbered copies of unreadable settings files that are looked through for a
/// free name.
const MOST_COPIES: u32 = 10_000;

/// Copies the file at `path` aside if it is there and cannot be read as settings; refuses
/// anything that is not a plain file. The file itself stays where it is until the new one
/// replaces it.
fn set_aside_if_unreadable(path: &Path) -> Result<Option<SetAside>, WbError> {
    match look_patiently(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(WbError::SettingsWrite {
                detail: error.to_string(),
            });
        }
        Ok(found) if !found.is_file() => {
            return Err(WbError::SettingsNotAFile {
                path: SETTINGS_NAME.to_owned(),
            });
        }
        Ok(_) => {}
    }
    let kind = match read(path).and_then(|bytes| AppSettings::from_json(&bytes)) {
        Ok(_) => return Ok(None),
        Err(WbError::SettingsNewer { .. }) => "newer",
        Err(_) => "damaged",
    };
    copy_aside(path, kind).map(Some)
}

/// Copies the file at `path` to the first free `settings.<kind>-<n>.json` beside it, and
/// returns its name, which file it is, and the temporary files that could not be removed.
///
/// The copy is written through the shared write path of easylabs-ir: it gets its name
/// whole, in one step that never replaces anything, so an existing copy is never
/// overwritten, not even one that appears between looking and writing, and a copy that
/// cannot be finished never shows under the name.
fn copy_aside(path: &Path, kind: &str) -> Result<SetAside, WbError> {
    let failed = |error: io::Error| WbError::SettingsSetAside {
        detail: error.to_string(),
    };
    let folder = path.parent().ok_or_else(|| WbError::SettingsSetAside {
        detail: "the settings file has no folder".to_owned(),
    })?;
    let mut source = fs::File::open(path).map_err(failed)?;
    let limits = WriteLimits::new(u64::MAX);
    let mut left_over = Vec::new();
    for number in 1..=MOST_COPIES {
        let candidate = folder.join(format!("settings.{kind}-{number}.json"));
        if candidate.symlink_metadata().is_ok() {
            // Taken: no need to write a copy that cannot get this name. The write below
            // never replaces a name all the same.
            continue;
        }
        source.rewind().map_err(failed)?;
        match write_atomic_from(
            &candidate,
            &mut source,
            WriteOptions { overwrite: false },
            &limits,
        ) {
            Ok(written) => {
                left_over.extend(written.left_over);
                // Read right after the copy got its name; see `remove_copy`.
                let own = OwnFile::of_name(&candidate).ok();
                return Ok((candidate, own, left_over));
            }
            Err(WriteError::Exists {
                left_over: refused, ..
            }) => left_over.extend(refused.map(|left| *left)),
            Err(error) => {
                return Err(WbError::SettingsSetAside {
                    detail: with_left_over(error.to_string(), &left_over),
                });
            }
        }
    }
    Err(WbError::SettingsSetAside {
        detail: with_left_over(
            format!("all {MOST_COPIES} names for a copy are taken"),
            &left_over,
        ),
    })
}

/// A copy set aside: its path, which file it is, and the temporary files that stay.
type SetAside = (PathBuf, Option<OwnFile>, Vec<LeftOver>);

/// The name of the settings file in messages, which never hold the folder of the user.
const SETTINGS_NAME: &str = "settings.json";

/// Removes the copy `copy` of a save that failed, only while its name still holds the copy
/// `own` this save made, and adds to `detail` a sentence for a copy that stays. Which file
/// the copy is was read by its name right after it got it: a file another program puts
/// under the name in that moment would count as the copy.
fn remove_copy(copy: &Path, own: Option<OwnFile>, detail: &mut String) {
    let name = name_of_copy(copy);
    let Some(own) = own else {
        let _ = write!(
            detail,
            "; the copy \"{name}\" stays: the system cannot tell it apart from a file of another program"
        );
        return;
    };
    match remove_own(copy, own, &RetryLimits::default()) {
        Ok(OwnRemoval::Removed | OwnRemoval::Gone | OwnRemoval::NotOurs) => {}
        Err(error) => {
            let _ = write!(
                detail,
                "; the copy \"{name}\" could not be removed: {error}"
            );
        }
    }
}

/// The file name of the copy `copy`, for messages.
fn name_of_copy(copy: &Path) -> String {
    copy.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `detail` with a sentence for every temporary file in `left_over`, so that a message
/// never hides one.
fn with_left_over(mut detail: String, left_over: &[LeftOver]) -> String {
    for left in left_over {
        let _ = write!(
            detail,
            "; the temporary file \"{}\" could not be removed: {}",
            left.shown, left.reason
        );
    }
    detail
}

/// Writes `bytes` as the settings file of `home`, first copying aside a file that cannot be
/// read. After a write that failed the copy goes again only if the old file is surely still
/// in place, and only while its name still holds the copy; a copy that stays is named. The
/// caller holds the lock.
fn write_locked(home: &EasyLabsHome, bytes: &[u8]) -> Result<SaveReport, WbError> {
    let path = home.settings_file();
    let (set_aside, own, left_over) = match set_aside_if_unreadable(&path)? {
        Some((copy, own, left_over)) => (Some(copy), own, left_over),
        None => (None, None, Vec::new()),
    };
    if let Err(error) = write_atomic(&path, bytes, WriteOptions { overwrite: true }) {
        let mut detail = with_left_over(error.to_string(), &left_over);
        if let Some(copy) = &set_aside {
            match error.stage() {
                // The old file is still in place; its copy is not needed. It goes only while
                // its name still holds the copy, and a copy that stays is named.
                WriteStage::NothingWritten | WriteStage::TargetUnchanged => {
                    remove_copy(copy, own, &mut detail);
                }
                // The new file may have replaced the old one: the copy can be all that is
                // left of it.
                WriteStage::EmptyTarget | WriteStage::BothNames | WriteStage::Unclear => {
                    let _ = write!(
                        detail,
                        "; the settings that were there are kept as \"{}\"",
                        name_of_copy(copy)
                    );
                }
            }
        }
        return Err(WbError::SettingsWrite { detail });
    }
    Ok(SaveReport {
        set_aside,
        left_over,
        overridden: Vec::new(),
    })
}

/// Takes the lock of the settings of `home`, making the folder if needed. A lock another
/// program holds for longer than [`LOCK_WAIT`] ends in an error, not in a wait without end.
fn lock(home: &EasyLabsHome) -> Result<File, WbError> {
    let failed = |error: io::Error| refused(home, &error);
    fs::create_dir_all(home.root()).map_err(failed)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.root().join(LOCK_FILE))
        .map_err(failed)?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if started.elapsed() < LOCK_WAIT => {
                thread::sleep(LOCK_POLL);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(WbError::SettingsWrite {
                    detail: format!(
                        "another program kept the settings locked for {} seconds",
                        LOCK_WAIT.as_secs()
                    ),
                });
            }
            Err(TryLockError::Error(error)) => return Err(failed(error)),
        }
    }
}

/// The error for a save the system refused with `error`. A folder that belongs to another account
/// comes with the command that gives it back.
fn refused(home: &EasyLabsHome, error: &io::Error) -> WbError {
    let variable = |name: &str| std::env::var_os(name);
    let command = (error.kind() == io::ErrorKind::PermissionDenied)
        .then(|| command_to_take_back(home.root(), &[LOCK_FILE, SETTINGS_NAME], &variable))
        .flatten();
    match command {
        Some(command) => WbError::SettingsOfAnotherAccount { command },
        None => WbError::SettingsWrite {
            detail: error.to_string(),
        },
    }
}

/// The three-way merge of one value: `mine` changed from `base` wins over `theirs`;
/// unchanged, `theirs` stays. Objects are merged key by key, so that changes to different
/// settings are both kept; any other value (a list, a number, a text) is one setting. `None`
/// stands for a key that is not there. A value changed on both sides to different values
/// is named in `overridden` at `path`.
fn merge(
    base: Option<&Value>,
    mine: Option<&Value>,
    theirs: Option<&Value>,
    path: &str,
    overridden: &mut Vec<String>,
) -> Option<Value> {
    if mine == base {
        return theirs.cloned();
    }
    if theirs == base || theirs == mine {
        return mine.cloned();
    }
    if path == RECENT
        && let (Some(Value::Array(base)), Some(Value::Array(mine)), Some(Value::Array(theirs))) =
            (base, mine, theirs)
    {
        return Some(Value::Array(merge_recent(base, mine, theirs)));
    }
    if let (Some(Value::Object(base)), Some(Value::Object(mine)), Some(Value::Object(theirs))) =
        (base, mine, theirs)
    {
        let keys: BTreeSet<&String> = base
            .keys()
            .chain(mine.keys())
            .chain(theirs.keys())
            .collect();
        let mut merged = Map::new();
        for key in keys {
            let at = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            if let Some(value) = merge(
                base.get(key),
                mine.get(key),
                theirs.get(key),
                &at,
                overridden,
            ) {
                merged.insert(key.clone(), value);
            }
        }
        return Some(Value::Object(merged));
    }
    overridden.push(if path.is_empty() {
        "*".to_owned()
    } else {
        path.to_owned()
    });
    mine.cloned()
}

/// The place of the recent projects in the settings file.
const RECENT: &str = "recent_projects";

/// The recent projects of two windows that both opened projects: the list of `mine`, the
/// later save, without the projects `theirs` removed, then the projects only `theirs`
/// added. Both windows opening projects is no conflict; the list is cut to its limit
/// afterwards ([`AppSettings::rebased`]).
fn merge_recent(base: &[Value], mine: &[Value], theirs: &[Value]) -> Vec<Value> {
    let removed_by_them = |folder: &Value| base.contains(folder) && !theirs.contains(folder);
    let mut merged: Vec<Value> = mine
        .iter()
        .filter(|folder| !removed_by_them(folder))
        .cloned()
        .collect();
    for folder in theirs {
        if !base.contains(folder) && !merged.contains(folder) {
            merged.push(folder.clone());
        }
    }
    merged
}
