//! The one settings folder of the user, shared by the command line and the window, and the
//! taking over of the decisions an earlier command line kept elsewhere.
//!
//! The folder is the one named by `EASYLABS_HOME`, else `%LOCALAPPDATA%\EasyLabs` on
//! Windows, `$HOME/Library/Application Support/EasyLabs` on macOS and `$XDG_DATA_HOME/EasyLabs` or
//! `$HOME/.local/share/EasyLabs` elsewhere: a folder of this machine, because the decisions in
//! it name folders of this machine. The window finds the same folder (`EasyLabsHome` of
//! `easylabs-workbench`).
//!
//! Earlier, the command line kept its decisions in `%APPDATA%\EasyLabs` (Windows) or
//! `$HOME/.config/easylabs`; there was none for macOS. [`take_over_settings`] copies them into
//! the one folder when that has none yet. It never replaces, moves or deletes a file: when both
//! folders hold decisions that differ, both stay as they are and the caller tells the user.

use crate::{
    CoreError,
    publish::publish_new,
    trust_store::{TrustStore, check_decisions},
};
use easylabs_ir::{
    MAX_JSON_BYTES, SCHEMA_VERSION, WriteOptions, fingerprint, nothing_at, read_bounded,
    write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

/// The environment variable that names the settings folder, for tests and for a portable
/// installation.
pub const HOME_VARIABLE: &str = "EASYLABS_HOME";

/// The file of decisions the core keeps in the settings folder.
const TRUST_FILE: &str = "trust.json";

/// The file in the settings folder that records which state of the earlier decisions was
/// looked at last, so that the same difference is reported once.
const TAKE_OVER_FILE: &str = "taken-over.json";

/// The settings folder from the environment of the program.
pub fn settings_folder() -> Result<PathBuf, CoreError> {
    settings_folder_with(&|name| std::env::var_os(name))
}

/// The settings folder found through `variable`, which answers for an environment
/// variable: [`HOME_VARIABLE`] wins; otherwise `%LOCALAPPDATA%\EasyLabs` on Windows,
/// `$HOME/Library/Application Support/EasyLabs` on macOS, `$XDG_DATA_HOME/EasyLabs` or
/// `$HOME/.local/share/EasyLabs` elsewhere. A relative [`HOME_VARIABLE`] is taken from the
/// current folder, as the command line has always taken it and the window takes it; the folders
/// of the system must be absolute paths.
pub fn settings_folder_with(
    variable: &dyn Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, CoreError> {
    if let Some(given) = variable(HOME_VARIABLE) {
        let given = if given.is_empty() {
            given
        } else {
            std::path::absolute(&given).map_or(given, PathBuf::into_os_string)
        };
        return absolute(HOME_VARIABLE, given);
    }
    system_folder(variable)
}

/// The folder an earlier command line kept its decisions in, if the settings folder is
/// not named by [`HOME_VARIABLE`] (a folder named on purpose takes nothing over).
pub fn earlier_settings_folder_with(
    variable: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    if variable(HOME_VARIABLE).is_some() {
        return None;
    }
    earlier_folder(variable)
}

#[cfg(windows)]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, CoreError> {
    let local = variable("LOCALAPPDATA").ok_or_else(|| unknown("LOCALAPPDATA is not set"))?;
    Ok(absolute("LOCALAPPDATA", local)?.join("EasyLabs"))
}

/// Only `HOME` counts on macOS. A program started from the Finder gets no variable of the shell,
/// so with `XDG_DATA_HOME` the window and the command line would keep settings in two folders.
#[cfg(target_os = "macos")]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, CoreError> {
    let home = variable("HOME").ok_or_else(|| unknown("HOME is not set"))?;
    Ok(absolute("HOME", home)?
        .join("Library")
        .join("Application Support")
        .join("EasyLabs"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, CoreError> {
    if let Some(data) = variable("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        return Ok(absolute("XDG_DATA_HOME", data)?.join("EasyLabs"));
    }
    let home = variable("HOME").ok_or_else(|| unknown("neither XDG_DATA_HOME nor HOME is set"))?;
    Ok(absolute("HOME", home)?
        .join(".local")
        .join("share")
        .join("EasyLabs"))
}

#[cfg(windows)]
fn earlier_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let roaming = PathBuf::from(variable("APPDATA")?);
    roaming.is_absolute().then(|| roaming.join("EasyLabs"))
}

/// No earlier version for macOS kept decisions anywhere.
#[cfg(target_os = "macos")]
fn earlier_folder(_variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn earlier_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let home = PathBuf::from(variable("HOME")?);
    home.is_absolute()
        .then(|| home.join(".config").join("easylabs"))
}

fn unknown(reason: &str) -> CoreError {
    CoreError::Invalid {
        what: "the settings folder".to_owned(),
        reason: format!("{reason}; set {HOME_VARIABLE} to a folder"),
    }
}

/// `value` of the variable `name` as a path, if it is a non-empty absolute path.
fn absolute(name: &str, value: OsString) -> Result<PathBuf, CoreError> {
    let path = PathBuf::from(value);
    if path.as_os_str().is_empty() {
        return Err(unknown(&format!("{name} is empty")));
    }
    if !path.is_absolute() {
        return Err(unknown(&format!("{name} is not an absolute path")));
    }
    Ok(path)
}

/// What [`take_over_settings`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TakeOver {
    /// The earlier folder holds no decisions, or it is the settings folder itself.
    NothingThere,
    /// These earlier decisions were taken over or looked at before; nothing changed.
    AlreadyKnown,
    /// The earlier decisions were copied into the settings folder, which had none. The
    /// earlier file stays where it is.
    Copied,
    /// Both folders hold decisions, and they differ. Neither was changed: the decisions in
    /// the settings folder apply, the earlier ones stay where they are for the user to
    /// look at.
    KeptBoth,
    /// The earlier decisions could not be taken over; the reason says why. Nothing was
    /// changed.
    Refused(String),
}

/// The record of what was looked at last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeOverRecord {
    schema_version: u32,
    /// The checksum of the earlier file of decisions that was looked at.
    earlier_trust_sha256: String,
}

/// Takes the decisions an earlier command line kept in `earlier` into `settings`, without
/// replacing, moving or deleting any file.
///
/// The earlier `trust.json` is copied only when `settings` has none; a copy of the same
/// bytes is already taken over. When both differ, both stay and the answer says so, once
/// for each state of the earlier file. An earlier file that is a link, too large or not a
/// file of decisions is left as it is.
pub fn take_over_settings(settings: &Path, earlier: &Path) -> TakeOver {
    if same_folder(settings, earlier) {
        return TakeOver::NothingThere;
    }
    let earlier_file = earlier.join(TRUST_FILE);
    match earlier_file.symlink_metadata() {
        Err(error) if nothing_at(&earlier_file, &error) => return TakeOver::NothingThere,
        Err(error) => {
            return TakeOver::Refused(format!(
                "the earlier file of decisions could not be looked at: {error}"
            ));
        }
        Ok(metadata) if !metadata.file_type().is_file() => {
            return TakeOver::Refused(
                "the earlier file of decisions is not a plain file; it was left as it is"
                    .to_owned(),
            );
        }
        Ok(_) => {}
    }
    let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
    let bytes = match read_bounded(&earlier_file, limit) {
        Ok(bytes) => bytes,
        Err(error) => {
            return TakeOver::Refused(format!(
                "the earlier file of decisions could not be read: {error}"
            ));
        }
    };
    // The decisions are taken over only if the core reads them the way it reads its own.
    if let Err(reason) = check_decisions(&bytes) {
        return TakeOver::Refused(format!(
            "the earlier file of decisions is not one this version reads (schema version \
             {SCHEMA_VERSION}): {reason}; it was left as it is"
        ));
    }
    // Every file of the settings is changed under the lock of the settings, so a decision
    // another program records meanwhile is neither replaced nor replaces what is copied.
    let _lock = match TrustStore::new(settings).lock_for_change() {
        Ok(lock) => lock,
        Err(error) => {
            return TakeOver::Refused(format!(
                "the settings are not usable now ({}); nothing was changed",
                error.code()
            ));
        }
    };
    let sha256 = fingerprint(&bytes);
    let record_path = settings.join(TAKE_OVER_FILE);
    if read_record(&record_path).is_some_and(|record| record.earlier_trust_sha256 == sha256) {
        return TakeOver::AlreadyKnown;
    }
    let target = settings.join(TRUST_FILE);
    let answer = match target.symlink_metadata() {
        Err(error) if nothing_at(&target, &error) => match publish_new(&target, &bytes) {
            // A temporary file of the copy that could not be removed holds only what the
            // decisions hold, in the same folder of the user's settings.
            Ok(_) => TakeOver::Copied,
            // A name that is taken now holds decisions that are not replaced; any other
            // failure leaves the name free, and the next start tries again.
            Err(error) => match target.symlink_metadata() {
                Ok(_) => compare(&target, &bytes),
                Err(_) => TakeOver::Refused(format!(
                    "the decisions could not be copied ({}); nothing was changed",
                    error.code()
                )),
            },
        },
        _ => compare(&target, &bytes),
    };
    if matches!(answer, TakeOver::Refused(_)) {
        return answer;
    }
    let record = TakeOverRecord {
        schema_version: SCHEMA_VERSION,
        earlier_trust_sha256: sha256,
    };
    if let Ok(mut record_bytes) = serde_json::to_vec_pretty(&record) {
        record_bytes.push(b'\n');
        // The record is the core's own note, replaced on purpose; if it cannot be written,
        // the same answer simply comes again next time.
        let _ = write_atomic(
            &record_path,
            &record_bytes,
            WriteOptions { overwrite: true },
        );
    }
    answer
}

/// Whether the decisions in `target` are `bytes`. Both are kept only when `target` is a
/// file that could be read and compared; anything else is refused, so the next start
/// looks again.
fn compare(target: &Path, bytes: &[u8]) -> TakeOver {
    let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
    let is_file = target
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_file());
    match read_bounded(target, limit) {
        Ok(present) if present == bytes => TakeOver::AlreadyKnown,
        Ok(_) if is_file => TakeOver::KeptBoth,
        _ => TakeOver::Refused(
            "the settings folder holds something under the name of the file of decisions \
             that is not a readable file; nothing was changed"
                .to_owned(),
        ),
    }
}

fn read_record(path: &Path) -> Option<TakeOverRecord> {
    let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
    let bytes = read_bounded(path, limit).ok()?;
    let record: TakeOverRecord = crate::protocol::decode_line(&bytes).ok()?;
    (record.schema_version == SCHEMA_VERSION).then_some(record)
}

/// Whether `left` and `right` are the same folder, as far as the file system can tell.
fn same_folder(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{TakeOver, take_over_settings};
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{fs, io::ErrorKind};

    #[test]
    fn a_copy_that_fails_without_a_taken_name_is_refused_and_tried_again() {
        let root = std::env::temp_dir().join(format!(
            "easylabs-core-take-over-faults-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let (earlier, settings) = (root.join("earlier"), root.join("settings"));
        fs::create_dir_all(&earlier).unwrap();
        let decisions = b"{\"schema_version\":1,\"projects\":[],\"free_runs\":[]}\n";
        fs::write(earlier.join("trust.json"), decisions).unwrap();
        // No way to give the copy its name works: neither the hard link nor the renames a
        // file system without hard links (FAT) takes instead.
        for _ in 0..2 {
            let no_name = FileSystem {
                link: Box::new(|_, _| Err(ErrorKind::Unsupported.into())),
                rename_free: Box::new(|_, _| Err(ErrorKind::Unsupported.into())),
                rename: Box::new(|_, _| Err(ErrorKind::PermissionDenied.into())),
                ..FileSystem::default()
            };
            let answer = on_this_thread(no_name, || take_over_settings(&settings, &earlier));
            assert!(matches!(answer, TakeOver::Refused(_)), "{answer:?}");
            assert!(!settings.join("trust.json").exists());
            assert!(!settings.join("taken-over.json").exists());
        }
        // A file system without hard links holds the copy.
        let answer = on_this_thread(FileSystem::without_hard_links(), || {
            take_over_settings(&settings, &earlier)
        });
        assert_eq!(answer, TakeOver::Copied);
        assert_eq!(fs::read(settings.join("trust.json")).unwrap(), decisions);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_earlier_folder_that_is_a_file_holds_no_decisions() {
        let root = std::env::temp_dir().join(format!(
            "easylabs-core-take-over-file-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let earlier = root.join("earlier");
        fs::write(&earlier, b"mine").unwrap();
        let answer = take_over_settings(&root.join("settings"), &earlier);
        let kept = fs::read(&earlier).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(answer, TakeOver::NothingThere);
        assert_eq!(kept, b"mine");
    }
}
