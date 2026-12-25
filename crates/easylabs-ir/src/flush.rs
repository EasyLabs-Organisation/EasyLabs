//! Flushing what was written to the disk, on every system and every kind of drive.

use std::{fs::File, io};

/// Flushes the content of `file` to the disk: [`File::sync_all`], and on macOS, where the
/// drive has no such flush, the weaker one of the system.
///
/// On macOS the standard library asks the drive to empty its own cache as well. A file
/// system without that call, such as many network drives, refuses, and nothing could be
/// written there. Then the content is handed to the drive or the server, as on Linux. Any
/// other error, such as a failed write to the medium, is returned as it is.
///
/// # Errors
///
/// What the system answers.
pub fn flush_file(file: &File) -> io::Result<()> {
    or_as_far_as_possible(file, file.sync_all())
}

/// Flushes the content of `file` as [`flush_file`] does, but not what only describes the
/// file, such as its times: [`File::sync_data`].
///
/// # Errors
///
/// What the system answers.
pub fn flush_file_data(file: &File) -> io::Result<()> {
    or_as_far_as_possible(file, file.sync_data())
}

#[cfg(not(target_vendor = "apple"))]
fn or_as_far_as_possible(_: &File, flushed: io::Result<()>) -> io::Result<()> {
    flushed
}

#[cfg(target_vendor = "apple")]
fn or_as_far_as_possible(file: &File, flushed: io::Result<()>) -> io::Result<()> {
    /// `EINVAL`, `ENOTTY`, `ENOTSUP`, `ENOSYS` and `EOPNOTSUPP` (`sys/errno.h`).
    const NO_FULL_FLUSH: [i32; 5] = [22, 25, 45, 78, 102];
    match flushed {
        Err(error)
            if error
                .raw_os_error()
                .is_some_and(|code| NO_FULL_FLUSH.contains(&code)) =>
        {
            easylabs_caps::flush::flush_to_drive(file)
        }
        flushed => flushed,
    }
}
