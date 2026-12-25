//! The partial copy of a download: `<to>.part`, and next to it `<to>.part.id`, which says
//! which file of which machine, in which version (its SHA-256), the bytes belong to. The
//! machine and the path are kept only as a checksum of both: the file names neither the
//! machine nor its account.
//!
//! A partial copy is continued only for the same machine, path and checksum: bytes of an
//! older version of the file, or of another file, are never continued into a mix. A copy
//! with another record starts again from zero. The record is written before the partial
//! copy is made, so a crash never leaves a copy without one: a `<to>.part` without a record
//! is a file of somebody else (some browsers name their unfinished downloads this way). It
//! stays as it is, and the partial copy is named `<to>.easylabs.part` instead.

use crate::{MachineId, RemoteError, RemotePath};
use easylabs_ir::{RetryLimits, WriteError, WriteOptions, WriteStage, rename_file, write_atomic};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

/// The version of the record format. Version 1 held the machine and the path as text; such
/// a record no longer fits, so its partial copy starts again from zero.
const RECORD_SCHEMA_VERSION: u32 = 2;

/// Which file a partial copy belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema_version: u32,
    /// The SHA-256 of the name of the machine, a NUL byte and the path on it.
    source: String,
    sha256: String,
}

/// The checksum that stands for the file `path` of `machine`.
fn source(machine: &MachineId, path: &RemotePath) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(machine.as_str().as_bytes());
    hasher.update([0u8]);
    hasher.update(path.as_str().as_bytes());
    crate::checksum::hex(&hasher.finalize())
}

/// The partial copy of a download to `to`.
pub(crate) struct Partial {
    to: PathBuf,
    part: PathBuf,
    record: PathBuf,
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The names a partial copy and its record may have, as what follows the name of the
/// target: the usual ones, and those for when a file of somebody else has the usual name.
pub(crate) const PARTIAL_NAMES: [(&str, &str); 2] = [
    (".part", ".part.id"),
    (".easylabs.part", ".easylabs.part.id"),
];

impl Partial {
    /// The partial copy of a download to `to`. A file that already has its name but no
    /// record next to it belongs to somebody else: then it gets the other name.
    pub(crate) fn new(to: &Path) -> Self {
        let there = |suffix| fs::symlink_metadata(with_suffix(to, suffix)).is_ok();
        let [usual, other] = PARTIAL_NAMES;
        let (part, record) = if there(usual.0) && !there(usual.1) {
            other
        } else {
            usual
        };
        Self {
            to: to.to_owned(),
            part: with_suffix(to, part),
            record: with_suffix(to, record),
        }
    }

    /// The file the bytes go to.
    pub(crate) fn part(&self) -> &Path {
        &self.part
    }

    /// The bytes in the partial copy.
    pub(crate) fn len(&self) -> u64 {
        fs::metadata(&self.part).map_or(0, |meta| meta.len())
    }

    /// Makes the partial copy ready for the file `path` of `machine` with the checksum
    /// `sha256`: keeps its bytes if its record names exactly that, else removes it, writes
    /// the record and makes it anew. Returns how many bytes it keeps.
    pub(crate) fn prepare(
        &self,
        machine: &MachineId,
        path: &RemotePath,
        sha256: &str,
        max_record_bytes: u64,
    ) -> Result<u64, RemoteError> {
        let wanted = Record {
            schema_version: RECORD_SCHEMA_VERSION,
            source: source(machine, path),
            sha256: sha256.to_owned(),
        };
        refuse_link(&self.part)?;
        refuse_link(&self.record)?;
        if self.read_record(max_record_bytes).as_ref() == Some(&wanted) {
            // The bytes belong to this version; make sure the file is there, also when
            // it is empty.
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.part)
                .map_err(|error| {
                    RemoteError::local("the partial copy could not be opened", &error)
                })?;
            return Ok(self.len());
        }
        remove_quietly(&self.part)?;
        let bytes = serde_json::to_vec(&wanted).map_err(|_| RemoteError::LocalFile {
            reason: "the record of the partial copy could not be written",
            kind: None,
        })?;
        write_atomic(&self.record, &bytes, WriteOptions { overwrite: true }).map_err(|error| {
            // A temporary file the write could not remove is said, never its path.
            let reason = if error.left_over().is_some() {
                "the record of the partial copy could not be written, and a temporary file of it stays next to the target"
            } else {
                "the record of the partial copy could not be written"
            };
            RemoteError::LocalFile {
                reason,
                kind: system_kind(&error),
            }
        })?;
        self.restart()?;
        Ok(0)
    }

    fn read_record(&self, max_bytes: u64) -> Option<Record> {
        let mut bytes = Vec::new();
        fs::File::open(&self.record)
            .ok()?
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        if u64::try_from(bytes.len()).map_or(true, |length| length > max_bytes) {
            return None;
        }
        serde_json::from_slice::<Record>(&bytes)
            .ok()
            .filter(|record| record.schema_version == RECORD_SCHEMA_VERSION)
    }

    /// Empties the partial copy: the next bytes start at zero, in a new file. The old one
    /// is removed, not emptied: were it a second name of another file (a published copy
    /// whose partial name was left behind), emptying it would empty that file too.
    pub(crate) fn restart(&self) -> Result<(), RemoteError> {
        refuse_link(&self.part)?;
        remove_quietly(&self.part)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.part)
            .map(|_| ())
            .map_err(|error| RemoteError::local("the partial copy could not be made", &error))
    }

    /// Moves the complete, checked copy to its name `to`, never replacing a file of that
    /// name, and forgets the record. The move is whole or does not happen: if the partial
    /// copy cannot lose its name, it keeps it and the error says so, so that it never stays
    /// as a second name of the finished file.
    pub(crate) fn finish(&self) -> Result<(), RemoteError> {
        let keep = WriteOptions { overwrite: false };
        rename_file(&self.part, &self.to, keep, &RetryLimits::default())
            .map_err(|error| finish_error(&error))?;
        remove_quietly(&self.record)
    }

    /// Removes the partial copy and its record.
    pub(crate) fn discard(&self) -> Result<(), RemoteError> {
        remove_quietly(&self.part)?;
        remove_quietly(&self.record)
    }
}

/// Refuses a partial copy or record that is a link (or a junction): its bytes would go
/// somewhere else than next to the target.
fn refuse_link(path: &Path) -> Result<(), RemoteError> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let reparse = false;
    if meta.file_type().is_symlink() || reparse || meta.is_dir() {
        return Err(RemoteError::LocalFile {
            reason: "the partial copy or its record is a link, a junction or a folder",
            kind: None,
        });
    }
    Ok(())
}

/// The kind of error the system reported for a failed write, if it reported one.
fn system_kind(error: &WriteError) -> Option<ErrorKind> {
    match error {
        WriteError::Io { kind, .. } => Some(*kind),
        _ => None,
    }
}

/// The error of a move of the complete copy to its name: a fixed text for what is on the
/// disk afterwards, never the path or the text of the system.
fn finish_error(error: &WriteError) -> RemoteError {
    let reason = match (error, error.stage()) {
        (WriteError::Exists { .. }, _) => "a file of the target name exists and is not replaced",
        (WriteError::NoFileName { .. }, _) => "the target names no file",
        (_, WriteStage::BothNames) => {
            "the complete copy has its name, but its partial copy keeps a second name of it"
        }
        (_, WriteStage::EmptyTarget) => {
            "the complete copy could not be given its name, and an empty file stays under the target name"
        }
        (_, WriteStage::Unclear) => {
            "the complete copy has its name, but the folder could not be flushed to the disk"
        }
        (_, WriteStage::NothingWritten | WriteStage::TargetUnchanged) => {
            "the complete copy could not be given its name and stays the partial copy"
        }
    };
    RemoteError::LocalFile {
        reason,
        kind: system_kind(error),
    }
}

fn remove_quietly(path: &Path) -> Result<(), RemoteError> {
    match fs::remove_file(path) {
        Err(error) if !easylabs_ir::nothing_at(path, &error) => Err(RemoteError::local(
            "the partial copy or its record could not be removed",
            &error,
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::Partial;
    use crate::{MachineId, RemotePath};
    use std::{fs, path::PathBuf};

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "easylabs-remote-partial-{test}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn a_partial_copy_left_as_a_second_name_never_cuts_the_finished_file() {
        let scratch = Scratch::new("second-name");
        let to = scratch.0.join("model.safetensors");
        fs::write(&to, b"the finished file").unwrap();
        // An earlier download finished, but its partial copy could not be removed: it is a
        // second name of the finished file, without a record.
        fs::hard_link(&to, scratch.0.join("model.safetensors.part")).unwrap();
        let partial = Partial::new(&to);
        let machine = MachineId::new("lab");
        let path = RemotePath::new("/data/model.safetensors").unwrap();
        let kept = partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        assert_eq!(kept, 0);
        assert_eq!(fs::read(&to).unwrap(), b"the finished file");
        assert_eq!(partial.len(), 0);
    }

    #[test]
    fn a_file_of_somebody_else_keeps_its_name_and_its_bytes() {
        let scratch = Scratch::new("foreign");
        let to = scratch.0.join("model.safetensors");
        let foreign = scratch.0.join("model.safetensors.part");
        let own = scratch.0.join("model.safetensors.easylabs.part");
        let machine = MachineId::new("lab");
        let path = RemotePath::new("/data/model.safetensors").unwrap();
        fs::write(&foreign, b"a browser writes here").unwrap();
        let partial = Partial::new(&to);
        assert_eq!(partial.part(), own);
        partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        fs::write(partial.part(), b"the whole").unwrap();
        // The next attempt finds the same copy again and continues it.
        let partial = Partial::new(&to);
        let kept = partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared again");
        assert_eq!(kept, 9);
        partial.finish().expect("finished");
        assert_eq!(fs::read(&to).unwrap(), b"the whole");
        assert_eq!(fs::read(&foreign).unwrap(), b"a browser writes here");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
        // A copy with a record is one of this crate, also when the record names another
        // version: it starts again under the usual name.
        let to = scratch.0.join("second.safetensors");
        fs::write(scratch.0.join("second.safetensors.part"), b"old").unwrap();
        fs::write(scratch.0.join("second.safetensors.part.id"), b"{}").unwrap();
        let partial = Partial::new(&to);
        assert_eq!(partial.part(), scratch.0.join("second.safetensors.part"));
        let kept = partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        assert_eq!((kept, partial.len()), (0, 0));
    }

    #[test]
    fn a_partial_copy_that_cannot_lose_its_name_never_becomes_a_second_name() {
        use easylabs_ir::faults::{FileSystem, on_this_thread};
        let scratch = Scratch::new("finish-held");
        let to = scratch.0.join("model.safetensors");
        let partial = Partial::new(&to);
        let machine = MachineId::new("lab");
        let path = RemotePath::new("/data/model.safetensors").unwrap();
        partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        fs::write(partial.part(), b"the whole file").unwrap();
        // Something holds the partial copy, so that its name cannot be removed.
        let held = FileSystem {
            remove: Box::new(|path| {
                if path.to_string_lossy().ends_with(".part") {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "held open",
                    ))
                } else {
                    fs::remove_file(path)
                }
            }),
            ..FileSystem::default()
        };
        let error = on_this_thread(held, || partial.finish()).unwrap_err();
        // The error says which step failed and what the system reported, never the
        // text of the system, which may name the folder.
        assert_eq!(
            error,
            crate::RemoteError::LocalFile {
                reason: "the complete copy could not be given its name and stays the partial copy",
                kind: Some(std::io::ErrorKind::PermissionDenied),
            }
        );
        assert!(!error.to_string().contains("held open"), "{error}");
        // The move did not happen: the copy is still partial, and no finished file shares it.
        assert!(!to.exists());
        assert_eq!(fs::read(partial.part()).unwrap(), b"the whole file");
        partial.finish().expect("finished once nothing holds it");
        assert_eq!(fs::read(&to).unwrap(), b"the whole file");
        assert!(!partial.part().exists());
    }

    #[test]
    fn a_finished_copy_reaches_the_disk_before_it_gets_its_name() {
        use easylabs_ir::faults::{FileSystem, on_this_thread};
        use std::{cell::RefCell, io, path::Path, rc::Rc};
        let scratch = Scratch::new("flushed");
        let to = scratch.0.join("model.safetensors");
        let partial = Partial::new(&to);
        let machine = MachineId::new("lab");
        let path = RemotePath::new("/data/model.safetensors").unwrap();
        partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        fs::write(partial.part(), b"the whole file").unwrap();
        let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
        let steps = Rc::new(RefCell::new(Vec::new()));
        let (flushes, links) = (Rc::clone(&steps), Rc::clone(&steps));
        let file_system = FileSystem {
            sync_file: Box::new(move |path| {
                flushes.borrow_mut().push(format!("flush {}", name(path)));
                easylabs_ir::flush_file(&fs::OpenOptions::new().write(true).open(path)?)
            }),
            link: Box::new(move |from, to| {
                links
                    .borrow_mut()
                    .push(format!("link {} {}", name(from), name(to)));
                fs::hard_link(from, to)
            }),
            ..FileSystem::default()
        };
        on_this_thread(file_system, || partial.finish()).expect("finished");
        assert_eq!(
            *steps.borrow(),
            [
                "flush model.safetensors.part",
                "link model.safetensors.part model.safetensors"
            ]
        );
        assert_eq!(fs::read(&to).unwrap(), b"the whole file");
        // A copy that cannot be flushed does not get its name.
        let to = scratch.0.join("second.safetensors");
        let partial = Partial::new(&to);
        partial
            .prepare(&machine, &path, SHA, 4_096)
            .expect("prepared");
        fs::write(partial.part(), b"the whole file").unwrap();
        let unflushable = FileSystem {
            sync_file: Box::new(|_| Err(io::Error::other("the disk is gone"))),
            ..FileSystem::default()
        };
        let error = on_this_thread(unflushable, || partial.finish()).unwrap_err();
        assert_eq!(
            error,
            crate::RemoteError::LocalFile {
                reason: "the complete copy could not be given its name and stays the partial copy",
                kind: Some(io::ErrorKind::Other),
            }
        );
        assert!(!to.exists());
        assert_eq!(fs::read(partial.part()).unwrap(), b"the whole file");
    }

    #[test]
    fn starting_again_never_changes_a_file_that_shares_the_partial_copy() {
        let dir = std::env::temp_dir().join(format!(
            "easylabs-remote-partial-link-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("folder");
        let to = dir.join("model.bin");
        let partial = Partial::new(&to);
        // A published copy whose partial name was left behind as a second name of the
        // same file (its removal failed), then moved away by the person.
        std::fs::write(&to, b"the published, checked bytes").expect("published");
        std::fs::hard_link(&to, partial.part()).expect("second name");
        let moved = dir.join("kept-elsewhere.bin");
        std::fs::rename(&to, &moved).expect("moved");
        partial.restart().expect("restart");
        assert_eq!(
            std::fs::read(&moved).expect("moved file"),
            b"the published, checked bytes"
        );
        assert_eq!(partial.len(), 0);
        // The next bytes go to a file of its own as well.
        std::fs::write(partial.part(), b"OTHER").expect("new bytes");
        assert_eq!(
            std::fs::read(&moved).expect("moved file"),
            b"the published, checked bytes"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
