//! What tells a link apart from a file a cloud service keeps, measured: both carry the
//! attribute of a reparse point, but only links and junctions carry a tag that stands for
//! another name, and only those are links to the standard library.
#![cfg(windows)]

use std::{
    fs::{self, OpenOptions},
    io,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    process::Command,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// `FILE_ATTRIBUTE_REPARSE_POINT`.
const REPARSE_POINT: u32 = 0x400;
/// `FSCTL_SET_REPARSE_POINT`.
const SET_REPARSE_POINT: u32 = 0x0009_00A4;
/// A tag no filter of Windows owns: neither the bit of Microsoft nor the bit of a tag that
/// stands for another name (0x2000_0000) is set, as in the tags of cloud files.
const NO_LINK_TAG: u32 = 0x0000_0E57;

/// Marks the file `path` with a reparse point that is no link, as a cloud service marks the
/// files it keeps.
fn mark(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new()
        .write(true)
        // FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS
        .custom_flags(0x0220_0000)
        .open(path)?;
    // REPARSE_GUID_DATA_BUFFER: tag, length of the data, reserved, a GUID, the data.
    let mut buffer = Vec::new();
    buffer.extend_from_slice(&NO_LINK_TAG.to_le_bytes());
    buffer.extend_from_slice(&4_u16.to_le_bytes());
    buffer.extend_from_slice(&0_u16.to_le_bytes());
    buffer.extend_from_slice(&[0x5A; 16]);
    buffer.extend_from_slice(&[1, 2, 3, 4]);
    let mut returned = 0_u32;
    // SAFETY: the handle is open for the whole call, `buffer` is readable for the length
    // given, and there is no output buffer.
    let done = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            SET_REPARSE_POINT,
            buffer.as_ptr().cast(),
            u32::try_from(buffer.len()).unwrap(),
            std::ptr::null_mut(),
            0,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[test]
fn a_reparse_point_that_is_no_link_is_told_apart_from_a_junction() {
    let folder = std::env::temp_dir().join(format!("easylabs-caps-reparse-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("real")).unwrap();

    let kept = folder.join("kept.json");
    fs::write(&kept, b"").unwrap();
    mark(&kept).unwrap();
    let kept = fs::symlink_metadata(&kept).unwrap();

    let made = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(folder.join("junction"))
        .arg(folder.join("real"))
        .output()
        .unwrap();
    assert!(made.status.success());
    let junction = fs::symlink_metadata(folder.join("junction")).unwrap();
    let seen = (
        kept.file_attributes() & REPARSE_POINT != 0,
        kept.file_type().is_symlink(),
        kept.is_file(),
        junction.file_attributes() & REPARSE_POINT != 0,
        junction.file_type().is_symlink(),
    );
    let _ = fs::remove_dir(folder.join("junction"));
    let _ = fs::remove_dir_all(&folder);
    assert_eq!(
        seen,
        (true, false, true, true, true),
        "(kept: attribute, link, file; junction: attribute, link)"
    );
}
