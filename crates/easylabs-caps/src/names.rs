//! Names of files and folders, changed through an open handle (Windows only).
//!
//! A path means whatever has that name at the moment the system reads it. A program that
//! checks a name and then acts on it acts at a second moment, and another program can put
//! something else under the name in between. A handle means one file or folder for as long
//! as it is open. The functions here act on what a handle means:
//!
//! - [`open_name`] opens a name so that, while the handle is open, no other program can
//!   rename, replace or remove that name. Reading and writing the file stay possible.
//! - [`file_id`] says which file or folder a handle means, by the number the file system
//!   gives it, which no other file of the volume has.
//! - [`rename_open`] gives what the handle means a new name. Without `replace` the call
//!   fails if anything has that name, in one step that no other program can come between.
//! - [`remove_open`] removes the name the handle was opened by.
//! - [`open_file`] opens a file only to tell it apart and to give it a second name with
//!   [`link_open`]: such a handle keeps nothing from any other program, also not from a
//!   scanner that holds the file, and the link it makes is to the file it means, whatever
//!   has its name by then.
//!
//! The declarations come from `windows-sys`, after the Windows SDK headers `fileapi.h`,
//! `winbase.h` and `minwinbase.h`, and for the hard link through a handle `ntifs.h`, the
//! call `CreateHardLinkW` makes itself.

use std::{
    fs::{File, OpenOptions},
    io,
    mem::offset_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::{addr_of_mut, null_mut},
};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_LINK_INFORMATION, FileLinkInformation, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
    FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    FileDispositionInfo, FileDispositionInfoEx, FileIdInfo, FileRenameInfo, FileRenameInfoEx,
    GetFileInformationByHandle, GetFileInformationByHandleEx, SYNCHRONIZE,
    SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS` (`winbase.h`): the new name may be taken; what has
/// it is replaced.
const RENAME_REPLACE_IF_EXISTS: u32 = 0x1;
/// `FILE_RENAME_FLAG_POSIX_SEMANTICS` (`winbase.h`): a file that is replaced may be open
/// in another program, as on Unix.
const RENAME_POSIX_SEMANTICS: u32 = 0x2;

/// `ERROR_INVALID_FUNCTION`, `ERROR_NOT_SUPPORTED` and `ERROR_INVALID_PARAMETER`: what a
/// file system answers that does not know an information class, such as FAT for the
/// classes with `Ex`.
const UNKNOWN_CLASS: [i32; 3] = [1, 50, 87];

/// What tells a file or folder apart from every other one on the machine: the serial
/// number of its volume and the number the file system gives it.
///
/// On NTFS and ReFS no other file of the volume has the number, also not one made after
/// this one was removed. On FAT the number comes from the place of the entry in its folder,
/// which a file made later may take again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    /// The serial number of the volume.
    pub volume: u64,
    /// The number of the file on its volume.
    pub file: u128,
}

/// Opens the file or folder named `path`, without following a link, so that no other
/// program can rename, replace or remove the name `path` while the returned handle is open.
///
/// The handle has the right to delete and shares only reading and writing. A program that
/// already holds the file open without sharing deletion makes the call fail with a sharing
/// violation (os error 32), and a program that tries to rename, replace or remove the name
/// while the handle is open gets one. The handle is what [`file_id`], [`rename_open`] and
/// [`remove_open`] take.
///
/// # Errors
///
/// What the system answers: [`io::ErrorKind::NotFound`] if nothing has the name, a sharing
/// violation if another program holds it as said, "access denied" (os error 5) if the
/// name is being removed.
pub fn open_name(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        // A link is opened itself; a folder can be opened at all.
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Which file or folder `file` means.
///
/// # Errors
///
/// What the system answers if the file system gives no number, and
/// [`io::ErrorKind::Unsupported`] if it gives every file the same one.
pub fn file_id(file: &File) -> io::Result<FileId> {
    let handle = file.as_raw_handle();
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the handle is open for as long as `file` is borrowed, and the pointer is
    // valid and writable for exactly the size given, which is that of the structure the
    // class `FileIdInfo` fills.
    let read = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    let first = if read == 0 {
        io::Error::last_os_error()
    } else {
        let file = u128::from_le_bytes(info.FileId.Identifier);
        if is_a_number(file, u128::MAX) {
            return Ok(FileId {
                volume: info.VolumeSerialNumber,
                file,
            });
        }
        no_number()
    };
    // File systems without 128-bit numbers, such as FAT on older systems, give a 64-bit
    // number this way.
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and the pointer is valid and writable for the whole
    // structure.
    let read = unsafe { GetFileInformationByHandle(handle, &raw mut info) };
    if read == 0 {
        return Err(first);
    }
    let file = (u128::from(info.nFileIndexHigh) << 32) | u128::from(info.nFileIndexLow);
    if !is_a_number(file, u128::from(u64::MAX)) {
        return Err(no_number());
    }
    Ok(FileId {
        volume: u64::from(info.dwVolumeSerialNumber),
        file,
    })
}

/// Whether `file` is the number of one file: some cloud and virtual drives give every file
/// the number 0, and `all_ones` is how a file system says that it has none
/// (`FILE_INVALID_FILE_ID`). Taken as a number, it would make every file the same file.
fn is_a_number(file: u128, all_ones: u128) -> bool {
    file != 0 && file != all_ones
}

fn no_number() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the file system does not tell its files apart",
    )
}

/// Gives what `file` means the name `to`. Without `replace` the call fails with
/// [`io::ErrorKind::AlreadyExists`] if anything has the name `to`, a file, a folder or a
/// link: the file system checks and renames in one step. With `replace` a file under `to`
/// is replaced, also one that another program holds open; a folder is not.
///
/// `file` comes from [`open_name`]. Both names have to be on the same volume.
///
/// # Errors
///
/// What the system answers; see above for a taken name.
pub fn rename_open(file: &File, to: &Path, replace: bool) -> io::Result<()> {
    let name = verbatim(to)?;
    if replace {
        match set_rename(
            file,
            &name,
            FileRenameInfoEx,
            RENAME_REPLACE_IF_EXISTS | RENAME_POSIX_SEMANTICS,
        ) {
            Err(error) if is_unknown_class(&error) => {}
            done => return done,
        }
    }
    set_rename(file, &name, FileRenameInfo, u32::from(replace))
}

/// Removes the name `file` was opened by. Where the file system can, the name is gone at
/// once, also while another program holds the file open; elsewhere it goes once every
/// handle is closed, and `file` is the first to be. A folder is removed only if it is
/// empty. Other names of the same file stay.
///
/// `file` comes from [`open_name`].
///
/// # Errors
///
/// What the system answers, such as "access denied" (os error 5) for a read-only file or
/// "the folder is not empty" (os error 145).
pub fn remove_open(file: &File) -> io::Result<()> {
    let handle = file.as_raw_handle();
    let posix = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    };
    // SAFETY: the handle is open, and the pointer is valid and readable for exactly the
    // size given, which is that of the structure of the class `FileDispositionInfoEx`.
    let done = unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfoEx,
            (&raw const posix).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if done != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !is_unknown_class(&error) {
        return Err(error);
    }
    let legacy = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: as above, for the structure of the class `FileDispositionInfo`.
    let done = unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfo,
            (&raw const legacy).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether `error` says that the file system does not know the information class asked
/// for.
fn is_unknown_class(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| UNKNOWN_CLASS.contains(&code))
}

/// Renames what `file` means to `name`, a full path in UTF-16 without a terminating zero,
/// with the information class `class` (`FileRenameInfo` or `FileRenameInfoEx`) and
/// `flags`: for `FileRenameInfo` 1 replaces and 0 does not, for `FileRenameInfoEx` the
/// `FILE_RENAME_FLAG_*` bits.
fn set_rename(file: &File, name: &[u16], class: i32, flags: u32) -> io::Result<()> {
    let name_bytes = name.len().checked_mul(2).ok_or_else(too_long)?;
    let length = u32::try_from(name_bytes).map_err(|_| too_long())?;
    let header = offset_of!(FILE_RENAME_INFO, FileName);
    // The name and a terminating zero, and never less than the structure itself.
    let size = (header + name_bytes + 2).max(size_of::<FILE_RENAME_INFO>());
    let size_u32 = u32::try_from(size).map_err(|_| too_long())?;
    // A buffer of `u64`, so that it is aligned for the handle inside the structure.
    let mut buffer = vec![0_u64; size.div_ceil(size_of::<u64>())];
    let info: *mut FILE_RENAME_INFO = buffer.as_mut_ptr().cast();
    // SAFETY: `buffer` is at least `size` bytes long, aligned to 8 bytes as the structure
    // needs, and zeroed; the writes stay inside it: the fields of the structure, and the
    // name from the offset of `FileName` on, `name.len()` units of two bytes, after which
    // at least two zero bytes remain as the terminating zero.
    unsafe {
        if class == FileRenameInfo {
            (*info).Anonymous.ReplaceIfExists = flags != 0;
        } else {
            (*info).Anonymous.Flags = flags;
        }
        (*info).RootDirectory = null_mut();
        (*info).FileNameLength = length;
        let target = addr_of_mut!((*info).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), target, name.len());
    }
    // SAFETY: the handle is open for as long as `file` is borrowed; `info` points to a
    // structure of the class `class` that is `size_u32` bytes long, as set up above, and
    // `buffer` lives until after the call.
    let done =
        unsafe { SetFileInformationByHandle(file.as_raw_handle(), class, info.cast(), size_u32) };
    drop(buffer);
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "the new name is too long")
}

/// `path` as a full path in the form that passes the length limit of older programs:
/// `\\?\C:\…` or `\\?\UNC\server\share\…`, as UTF-16 without a terminating zero.
fn verbatim(path: &Path) -> io::Result<Vec<u16>> {
    let absolute: PathBuf = std::path::absolute(path)?;
    let wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    let starts = |prefix: &str| {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        wide.starts_with(&prefix)
    };
    let text = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    if starts(r"\\?\") || starts(r"\??\") {
        return Ok(wide);
    }
    if starts(r"\\.\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a device path is no name of a file",
        ));
    }
    let mut out = if starts(r"\\") {
        let mut out = text(r"\\?\UNC\");
        out.extend_from_slice(&wide[2..]);
        out
    } else {
        let mut out = text(r"\\?\");
        out.extend_from_slice(&wide);
        out
    };
    // A verbatim path is not cleaned up by the system: separators have to be backslashes.
    for unit in &mut out {
        if *unit == u16::from(b'/') {
            *unit = u16::from(b'\\');
        }
    }
    Ok(out)
}

/// Opens the file named `path`, without following a link, only to tell it apart
/// ([`file_id`]) and to give it a second name ([`link_open`]).
///
/// The handle has the rights to read and write the attributes of the file and shares
/// everything: it keeps nothing from any other program, also not the name `path`, and no
/// program that holds the file open keeps it out.
///
/// # Errors
///
/// What the system answers: [`io::ErrorKind::NotFound`] if nothing has the name, "access
/// denied" (os error 5) if the name is being removed.
pub fn open_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Gives the file `file` means the second name `to`, unless anything has that name: the
/// call fails with [`io::ErrorKind::AlreadyExists`] then, and on a file system without
/// hard links with "incorrect function" (os error 1). The link is to the very file of the
/// handle, also if another program put another file under the name it was opened by.
///
/// `file` comes from [`open_file`] or [`open_name`]. Both names have to be on the same
/// volume.
///
/// # Errors
///
/// What the system answers; see above.
pub fn link_open(file: &File, to: &Path) -> io::Result<()> {
    // The system call takes the path of the object manager: `\??\C:\…`.
    let mut name = verbatim(to)?;
    if let Some(prefix) = name.get_mut(..4) {
        prefix.copy_from_slice(&r"\??\".encode_utf16().collect::<Vec<u16>>());
    }
    let name_bytes = name.len().checked_mul(2).ok_or_else(too_long)?;
    let length = u32::try_from(name_bytes).map_err(|_| too_long())?;
    let header = offset_of!(FILE_LINK_INFORMATION, FileName);
    let size = (header + name_bytes + 2).max(size_of::<FILE_LINK_INFORMATION>());
    let size_u32 = u32::try_from(size).map_err(|_| too_long())?;
    let mut buffer = vec![0_u64; size.div_ceil(size_of::<u64>())];
    let info: *mut FILE_LINK_INFORMATION = buffer.as_mut_ptr().cast();
    // SAFETY: `buffer` is at least `size` bytes long, aligned to 8 bytes as the structure
    // needs, and zeroed; the writes stay inside it: the fields of the structure, and the
    // name from the offset of `FileName` on, `name.len()` units of two bytes, after which
    // at least two zero bytes remain.
    unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = null_mut();
        (*info).FileNameLength = length;
        let target = addr_of_mut!((*info).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), target, name.len());
    }
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: the handle is open for as long as `file` is borrowed; `status_block` is
    // valid and writable; `info` points to a `FILE_LINK_INFORMATION` of `size_u32` bytes
    // as set up above, and `buffer` lives until after the call, which is synchronous.
    let status = unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &raw mut status_block,
            info.cast(),
            size_u32,
            FileLinkInformation,
        )
    };
    drop(buffer);
    if status < 0 {
        // SAFETY: the function only maps one status code to another.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(
            i32::try_from(code).unwrap_or(i32::MAX),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod number_tests {
    use super::is_a_number;

    #[test]
    fn a_number_every_file_has_tells_no_file_apart() {
        for (file, all_ones) in [
            (0, u128::MAX),
            (u128::MAX, u128::MAX),
            (0, u128::from(u64::MAX)),
            (u128::from(u64::MAX), u128::from(u64::MAX)),
        ] {
            assert!(!is_a_number(file, all_ones), "{file:x}");
        }
        for file in [1, 0x0005_0000_0000_1234, u128::from(u64::MAX) - 1] {
            assert!(is_a_number(file, u128::from(u64::MAX)), "{file:x}");
            assert!(is_a_number(file, u128::MAX), "{file:x}");
        }
    }
}
