//! Flushing a file where macOS cannot flush it to the medium.
//!
//! The standard library flushes a file on macOS with `fcntl(F_FULLFSYNC)`, which makes the
//! drive write its own cache too. A file system that has no such call, such as many network
//! drives, answers with an error. [`flush_to_drive`] is the call `fsync` of the system: it
//! hands the content to the drive or the server, as flushing does on Linux for them.

use std::{
    ffi::c_int,
    fs::File,
    io::{self, ErrorKind},
    os::fd::AsRawFd,
};

unsafe extern "C" {
    /// `fsync` of the C library of macOS (`unistd.h`), which the standard library links.
    fn fsync(file: c_int) -> c_int;
}

/// Hands everything written to `file` to the drive or the server that holds it.
///
/// # Errors
///
/// What the system answers.
pub fn flush_to_drive(file: &File) -> io::Result<()> {
    loop {
        // SAFETY: the descriptor is open for as long as `file` is borrowed, and the call
        // takes nothing else.
        if unsafe { fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}
