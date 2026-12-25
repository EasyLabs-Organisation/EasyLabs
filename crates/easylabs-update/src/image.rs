//! The package for a Mac: a disk image with the program `EasyLabs.app`, the same file people load
//! and open themselves.
//!
//! Only the system can open such an image, and an image can hold anything. So nobody asks the
//! system for it before the whole file is known to be the signed one, and then to read only, in the
//! folder of the update, where nobody sees it ([`Machine::open_image`]). The program is copied out of
//! it file by file under the rules of every other package: only what its list names, with that size
//! and that checksum, and nothing else may be there, no link, no device and no other file.
//!
//! Two files the list cannot name ([`System::is_sealed`](crate::System)). The signature over the
//! whole program answers for them, and the system checks it at the end ([`Machine::check_seal`]).

use crate::{
    InstallError, Installation, Machine, PackageFile, PackageList, Statement, UpdateError,
    bundle::{PROGRAM, parts_of},
    crash_points::reached,
    folder::{as_it_is, folders_of},
    package::{MAX_LIST_BYTES, MAX_UNPACKED_BYTES, let_it_start, place_of, write_content},
};
use easylabs_components::CancelSignal;
use easylabs_ir::{OwnFile, VerifiedFile, is_missing};
use std::{
    collections::BTreeSet,
    fs::{self, File, FileType},
    io::Read,
    path::Path,
};

/// The folder in that of the update in which an image is open.
const OPEN: &str = "image";

impl Installation {
    /// Takes the program out of `package`, the disk image `statement` was signed for, puts it where
    /// the other program lies ([`Installation::other`]) and returns the list of its files. `told`
    /// gets the bytes copied so far and those of the whole program.
    ///
    /// # Errors
    ///
    /// [`InstallError::OtherFile`] if `package` is not the file `statement` names,
    /// [`InstallError::ImageClosed`] if the system does not open it, and those of
    /// [`crate::unpack`]. Whatever was copied by then stays; the caller removes it.
    pub(crate) fn unpack_image(
        &self,
        package: VerifiedFile,
        statement: &Statement,
        machine: &dyn Machine,
        stop: &CancelSignal,
        told: &mut dyn FnMut(u64, u64),
    ) -> Result<PackageList, InstallError> {
        if package.size() != statement.bytes || package.sha256() != statement.sha256 {
            return Err(InstallError::OtherFile);
        }
        let path = package.path().to_path_buf();
        // The system opens it by its name. The file that was checked stays open here meanwhile, so
        // that afterwards it can be said whether the name still led to that one.
        let checked = package.into_file();
        let own = OwnFile::of_open(&checked).map_err(InstallError::disk)?;
        let at = self.own_file(OPEN);
        reached("making the folder for the disk image");
        fs::create_dir(&at).map_err(InstallError::disk)?;
        reached("opening the disk image");
        let opened = machine.open_image(&path, &at, stop);
        let copied = if stop.is_cancelled() {
            Err(UpdateError::Cancelled.into())
        } else if let Err(why) = opened {
            Err(InstallError::image_closed(why))
        } else if OwnFile::of_name(&path).is_ok_and(|named| named == own) {
            self.copy_program(&at.join(PROGRAM), statement, stop, told)
        } else {
            Err(InstallError::OtherFile)
        };
        // Also if it did not open in time: it may do so later. One that stays open is in nobody's
        // way, and closes with the computer at the latest.
        let _ = machine.close_image(&at);
        let _ = fs::remove_dir(&at);
        let list = copied?;
        machine
            .check_seal(&self.other())
            .map_err(InstallError::damaged)?;
        Ok(list)
    }

    /// Closes an image that an update left open because it was cut short.
    pub(crate) fn close_left_image(&self, machine: &dyn Machine) {
        let at = self.own_file(OPEN);
        if !is_missing(&at) {
            let _ = machine.close_image(&at);
        }
    }

    /// Copies the program `app` out of its open image.
    fn copy_program(
        &self,
        app: &Path,
        statement: &Statement,
        stop: &CancelSignal,
        told: &mut dyn FnMut(u64, u64),
    ) -> Result<PackageList, InstallError> {
        let system = self.system();
        if !fs::symlink_metadata(app).is_ok_and(|found| found.is_dir()) {
            return Err(InstallError::damaged(format!("it holds no {PROGRAM}")));
        }
        let parts = parts_of(app)?;
        // A file among them is reached through real folders only: no link was followed.
        let has_file = |path: &str| {
            let mut files = parts.iter().filter(|(_, kind)| kind.is_file());
            files.any(|(file, _)| file == path)
        };
        if !has_file(system.list_file()) {
            return Err(InstallError::damaged("it has no list of its files"));
        }
        let mut bytes = Vec::new();
        File::open(place_of(app, system.list_file()))
            .and_then(|list| list.take(MAX_LIST_BYTES + 1).read_to_end(&mut bytes))
            .map_err(InstallError::damaged)?;
        if bytes.len() as u64 > MAX_LIST_BYTES {
            return Err(InstallError::damaged("the list of its files is too long"));
        }
        let list = PackageList::of_release(&bytes, statement, system)?;
        let mut files = list.files().to_vec();
        let sealed = system.sealed().iter().copied();
        check_parts(&parts, files.iter().map(|file| &*file.path).chain(sealed))?;
        for path in system.sealed() {
            let found = as_it_is(&place_of(app, path)).map_err(InstallError::damaged)?;
            files.push(PackageFile {
                path: (*path).to_owned(),
                bytes: found.size(),
                sha256: found.sha256().to_owned(),
            });
        }
        let total: u64 = files.iter().map(|file| file.bytes).sum();
        if total > MAX_UNPACKED_BYTES {
            return Err(InstallError::damaged("its files are too large"));
        }
        let into = self.other();
        reached("making the folder of the new program");
        fs::create_dir_all(&into).map_err(InstallError::disk)?;
        let mut done = 0;
        told(done, total);
        for file in &files {
            let place = place_of(&into, &file.path);
            if let Some(folder) = place.parent() {
                fs::create_dir_all(folder).map_err(InstallError::disk)?;
            }
            let content = File::open(place_of(app, &file.path)).map_err(InstallError::damaged)?;
            reached("copying a file of the new program");
            write_content(content, file, &place, stop)?;
            if system.is_started(&file.path) {
                let_it_start(&place).map_err(InstallError::disk)?;
            }
            done += file.bytes;
            told(done, total);
        }
        Ok(list)
    }
}

/// Whether `parts`, everything in the program of an image, are the files `wanted` and the folders on
/// the way to them, no more and no less.
fn check_parts<'w>(
    parts: &[(String, FileType)],
    wanted: impl Iterator<Item = &'w str>,
) -> Result<(), InstallError> {
    let mut missing: BTreeSet<&str> = wanted.collect();
    let folders: BTreeSet<&str> = missing.iter().copied().flat_map(folders_of).collect();
    for (path, kind) in parts {
        let belongs = if kind.is_dir() {
            folders.contains(path.as_str())
        } else {
            kind.is_file() && missing.remove(path.as_str())
        };
        if !belongs {
            let why = format!("\"{path}\" does not belong into it");
            return Err(InstallError::damaged(why));
        }
    }
    match missing.first() {
        None => Ok(()),
        Some(path) => Err(InstallError::damaged(format!(
            "\"{path}\" is missing in it"
        ))),
    }
}
