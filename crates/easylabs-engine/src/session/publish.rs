//! Writing a checkpoint file without ever replacing another file.
//!
//! The bytes are written in one step by [`easylabs_ir::write_atomic`], the one writer of
//! EasyLabs: into a temporary file next to the target, flushed to the disk, and given the
//! name of the target without replacing anything, also not a file another program writes
//! at the same moment and also on a file system without hard links. A crash can leave a
//! temporary file behind (it starts with a dot and ends with
//! [`TEMPORARY_SUFFIX`](easylabs_ir::TEMPORARY_SUFFIX)), but never a part of a file under
//! the name of the target.

use crate::error::CheckpointError;
use easylabs_ir::{WriteOptions, Written, write_atomic};
use std::path::Path;

/// Writes `bytes` as the new file `path`; see the module. Returns what the write did: a
/// temporary file that could not be removed once the checkpoint had its name is named in
/// [`Written::left_over`], and in the message of a failed write.
pub(crate) fn publish(path: &Path, bytes: &[u8]) -> Result<Written, CheckpointError> {
    write_atomic(path, bytes, WriteOptions { overwrite: false }).map_err(|error| {
        CheckpointError::Write {
            reason: error.to_string(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::publish;
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{
        fs, io,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    /// A new empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-publish-{}-{number}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The names in `folder`.
    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_new_file_holds_the_bytes_and_no_temporary_name_is_left() {
        let folder = folder("new");
        let path = folder.join("checkpoint.safetensors");
        let written = publish(&path, b"the bytes").unwrap();
        assert_eq!(written.bytes, 9);
        assert_eq!(written.left_over, None);
        assert_eq!(fs::read(&path).unwrap(), b"the bytes");
        assert_eq!(names(&folder), ["checkpoint.safetensors"]);
        // A second write to the same name is refused and changes nothing.
        let error = publish(&path, b"other bytes").unwrap_err();
        assert!(error.to_string().contains("already exists"), "{error}");
        // The message names the file, not the folders of the machine above it.
        assert!(
            error.to_string().contains("\"checkpoint.safetensors\""),
            "{error}"
        );
        assert!(
            !error.to_string().contains(&folder.display().to_string()),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"the bytes");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_name_another_writer_takes_while_this_one_writes_is_not_replaced() {
        let folder = folder("race");
        let path = folder.join("checkpoint.safetensors");
        let other_writer = FileSystem {
            link: Box::new(|from, to| {
                // The other writer comes first, after every check of this one.
                fs::write(to, b"theirs")?;
                fs::hard_link(from, to)
            }),
            ..FileSystem::default()
        };
        let error = on_this_thread(other_writer, || publish(&path, b"mine")).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-002", "{error}");
        assert!(error.to_string().contains("already exists"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(names(&folder), ["checkpoint.safetensors"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn without_hard_links_a_file_of_another_writer_is_never_replaced() {
        let folder = folder("no-links");
        let path = folder.join("checkpoint.safetensors");
        // The case: the file system has no hard links, and another writer
        // takes the name after the check. Its file stays.
        let other_writer = FileSystem {
            link: Box::new(|_, to| {
                fs::write(to, b"theirs")?;
                Err(io::ErrorKind::Unsupported.into())
            }),
            ..FileSystem::without_hard_links()
        };
        let error = on_this_thread(other_writer, || publish(&path, b"mine")).unwrap_err();
        assert_eq!(error.code(), "EL-ENGINE-002", "{error}");
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(names(&folder), ["checkpoint.safetensors"]);
        // Without another writer the checkpoint is written: the name is claimed first, so
        // nothing of anybody else can be replaced.
        fs::remove_file(&path).unwrap();
        on_this_thread(FileSystem::without_hard_links(), || publish(&path, b"mine")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        assert_eq!(names(&folder), ["checkpoint.safetensors"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_temporary_name_that_cannot_be_removed_is_never_passed_over() {
        let folder = folder("left-over");
        let path = folder.join("checkpoint.safetensors");
        let held = FileSystem::keeping_temporary_files("held open");
        let result = on_this_thread(held, || publish(&path, b"the bytes"));
        let left: Vec<String> = names(&folder)
            .into_iter()
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        let reported = format!("{result:?}");
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(
            left.iter().all(|name| reported.contains(name.as_str())),
            "{left:?} stays and the result {reported} does not name it"
        );
        let named = result.unwrap().left_over.expect("named");
        assert!(named.reason.contains("held open"), "{}", named.reason);
    }
}
