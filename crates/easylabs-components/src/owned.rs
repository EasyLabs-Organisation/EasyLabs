//! Which files EasyLabs provably wrote: a file counts as written by EasyLabs only where a
//! receipt (or the journal of a change) lists it, and only while it still has the listed
//! size and SHA-256 checksum. Everything else belongs to the person and is never deleted or
//! replaced.

use crate::{
    CatalogLimits, FileSpec, Layout,
    layout::{Found, find_below, join_relative},
    pin,
};
use easylabs_ir::{OwnFile, OwnRemoval, RetryLimits, remove_own};
use sha2::{Digest, Sha256};
use std::{
    io::{self, ErrorKind, Read},
    path::Path,
};

/// What is at the place of a listed file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    /// A regular file with the listed size and checksum: provably EasyLabs's.
    Own,
    /// Something else: other content, another size, a folder or a link. It is kept.
    Changed,
    /// Nothing.
    Missing,
}

/// What a check of one file against its size and checksum found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sum {
    /// The listed size and checksum.
    Matches,
    /// Another size: the size found.
    OtherSize(u64),
    /// The listed size and another checksum: the checksum found.
    OtherContent(String),
}

/// How many bytes are read and hashed at a time.
const CHUNK_BYTES: usize = 64 * 1024;

/// Reads the regular file at `path` below the root of `layout` once and compares it with
/// the size and checksum of `spec`; at most one byte more than the listed size is read.
/// The folder of the file stays where it is while it is read, and the file is opened
/// through [`pin::open_file`], so nothing outside the root is read.
pub(crate) fn sum_of(
    layout: &Layout,
    path: &Path,
    spec: &FileSpec,
    max_bytes: u64,
) -> io::Result<Sum> {
    let _pins = pin::parent(layout, path)?;
    let opened = match pin::open_file(layout, path, spec.bytes.min(max_bytes)) {
        Ok(opened) => opened,
        Err(error) if error.kind() == ErrorKind::FileTooLarge => {
            let size = std::fs::symlink_metadata(path)?.len();
            return Ok(Sum::OtherSize(size));
        }
        Err(error) => return Err(error),
    };
    let mut reader = opened.take(spec.bytes.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut total: u64 = 0;
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..count]);
        total = total.saturating_add(count as u64);
    }
    if total != spec.bytes {
        return Ok(Sum::OtherSize(total));
    }
    let found = format!("{:x}", hasher.finalize());
    Ok(if found == spec.sha256 {
        Sum::Matches
    } else {
        Sum::OtherContent(found)
    })
}

/// Looks at the listed file `spec` below `files` and, if it has the listed size, computes
/// its checksum. Links are never followed.
pub(crate) fn held(
    layout: &Layout,
    files: &Path,
    spec: &FileSpec,
    limits: &CatalogLimits,
) -> io::Result<Held> {
    match find_below(files, &spec.path)? {
        Found::Missing => Ok(Held::Missing),
        Found::Folder | Found::Other => Ok(Held::Changed),
        Found::File(size) if size != spec.bytes => Ok(Held::Changed),
        Found::File(_) => {
            let path = join_relative(files, &spec.path);
            // The checked file is closed again here, so that it can be deleted after.
            match sum_of(layout, &path, spec, limits.max_file_bytes)? {
                Sum::Matches => Ok(Held::Own),
                Sum::OtherSize(_) | Sum::OtherContent(_) => Ok(Held::Changed),
            }
        }
    }
}

/// Deletes the listed file `spec` below `files` if it is provably EasyLabs's. Returns what
/// was found there; only [`Held::Own`] was deleted. The folder of the file stays where it
/// is from the check to the deletion.
///
/// Which file the name holds is noted before its content is checked, and the name is removed
/// only while it still holds that file ([`remove_own`]): a file another program puts under
/// the name after the check stays.
pub(crate) fn delete_if_own(
    layout: &Layout,
    files: &Path,
    spec: &FileSpec,
    limits: &CatalogLimits,
) -> io::Result<Held> {
    let path = join_relative(files, &spec.path);
    // Only a regular file reached through real folders can be the entry's; anything else
    // is told apart without holding a folder.
    match find_below(files, &spec.path)? {
        Found::File(_) => {}
        Found::Missing => return Ok(Held::Missing),
        Found::Folder | Found::Other => return Ok(Held::Changed),
    }
    let _pins = pin::parent(layout, &path)?;
    let before = OwnFile::of_name(&path).ok();
    let found = held(layout, files, spec, limits)?;
    if found == Held::Own {
        #[cfg(test)]
        between_check_and_delete(&path);
        let Some(own) = before else {
            // The file appeared only after it was looked at, or the system cannot tell
            // files apart: it stays.
            return Ok(Held::Changed);
        };
        return match remove_own(&path, own, &RetryLimits::default())? {
            OwnRemoval::Removed | OwnRemoval::Gone => Ok(Held::Own),
            OwnRemoval::NotOurs => Ok(Held::Changed),
        };
    }
    Ok(found)
}

/// SHA-256 of `bytes` as 64 lower-case hex digits.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The checksum of the receipt at `path`, if it is a file of at most `max_bytes` bytes.
pub(crate) fn receipt_checksum(
    layout: &Layout,
    path: &Path,
    max_bytes: u64,
) -> io::Result<Option<String>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Ok(None),
        Err(error) if easylabs_ir::nothing_at(path, &error) => return Ok(None),
        Err(error) => return Err(error),
    }
    Ok(pin::read_bounded(layout, path, max_bytes)?.map(|bytes| sha256_hex(&bytes)))
}

/// Deletes the receipt at `path` if its checksum is `sha256`; leaves anything else, also a
/// file another program puts under the name after the checksum was read.
pub(crate) fn delete_receipt_if(
    layout: &Layout,
    path: &Path,
    sha256: &str,
    max_bytes: u64,
) -> io::Result<bool> {
    let _pins = pin::parent(layout, path)?;
    let before = OwnFile::of_name(path).ok();
    if receipt_checksum(layout, path, max_bytes)?.as_deref() != Some(sha256) {
        return Ok(false);
    }
    #[cfg(test)]
    between_check_and_delete(path);
    let Some(own) = before else {
        return Ok(false);
    };
    match remove_own(path, own, &RetryLimits::default())? {
        OwnRemoval::Removed | OwnRemoval::Gone => Ok(true),
        OwnRemoval::NotOurs => Ok(false),
    }
}

/// What runs in a test between the check of a file and its deletion, in the thread that
/// deletes it.
#[cfg(test)]
pub(crate) type DeleteHook = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    /// For tests: called between the check of a file that is deleted and its deletion, with
    /// the path of the file, as another program on the computer could act there.
    pub(crate) static BETWEEN_CHECK_AND_DELETE: std::cell::RefCell<Option<DeleteHook>> =
        const { std::cell::RefCell::new(None) };
}

/// Calls what a test put into [`BETWEEN_CHECK_AND_DELETE`].
#[cfg(test)]
fn between_check_and_delete(path: &Path) {
    BETWEEN_CHECK_AND_DELETE.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook(path);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    /// A fresh root folder of the components.
    fn scratch(test: &str) -> (PathBuf, Layout) {
        let folder = std::env::temp_dir().join(format!(
            "easylabs-components-owned-{test}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let layout = Layout::resolve(&folder).unwrap();
        (layout.root().to_path_buf(), layout)
    }

    fn limits() -> CatalogLimits {
        CatalogLimits {
            max_catalog_bytes: 64 * 1024,
            max_entries: 8,
            max_files_per_entry: 8,
            max_file_bytes: 1024,
            max_dependencies: 4,
            max_name_bytes: 64,
            max_path_bytes: 200,
            max_text_bytes: 200,
        }
    }

    fn spec(bytes: &[u8]) -> FileSpec {
        FileSpec {
            path: "model.bin".to_owned(),
            bytes: bytes.len() as u64,
            sha256: sha256_hex(bytes),
        }
    }

    /// Runs `step` with another program that puts its own file under the name of a checked
    /// file before that file is deleted.
    fn with_their_file<T>(step: impl FnOnce() -> T) -> T {
        BETWEEN_CHECK_AND_DELETE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(|path: &Path| {
                let theirs = path.with_file_name("theirs");
                fs::write(&theirs, b"theirs").unwrap();
                fs::remove_file(path).unwrap();
                fs::rename(&theirs, path).unwrap();
            }));
        });
        let result = step();
        BETWEEN_CHECK_AND_DELETE.with(|hook| hook.borrow_mut().take());
        result
    }

    #[test]
    fn a_listed_file_with_its_content_is_deleted() {
        let (folder, layout) = scratch("own");
        fs::write(folder.join("model.bin"), b"ours").unwrap();
        let found = delete_if_own(&layout, &folder, &spec(b"ours"), &limits()).unwrap();
        let gone = !folder.join("model.bin").exists();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(found, Held::Own);
        assert!(gone);
    }

    #[test]
    fn a_file_another_program_puts_under_the_name_after_the_check_stays() {
        let (folder, layout) = scratch("theirs");
        let path = folder.join("model.bin");
        fs::write(&path, b"ours").unwrap();
        let found = with_their_file(|| delete_if_own(&layout, &folder, &spec(b"ours"), &limits()));
        let kept = fs::read(&path);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(found.unwrap(), Held::Changed);
        assert_eq!(kept.unwrap(), b"theirs");
    }

    #[test]
    fn a_receipt_another_program_puts_under_the_name_after_the_check_stays() {
        let (folder, layout) = scratch("receipt");
        let path = folder.join("receipt.json");
        fs::write(&path, b"receipt").unwrap();
        let deleted =
            with_their_file(|| delete_receipt_if(&layout, &path, &sha256_hex(b"receipt"), 1024));
        let kept = fs::read(&path);
        let _ = fs::remove_dir_all(&folder);
        assert!(!deleted.unwrap());
        assert_eq!(kept.unwrap(), b"theirs");
    }
}
