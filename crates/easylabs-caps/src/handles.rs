//! What the programs a process starts inherit from it (Windows only).
//!
//! A program started through the standard library inherits every handle marked for it, also the
//! standard output of the program that starts it. A program that goes on after its parent then
//! keeps that output open, and whoever reads it waits for an end that does not come.

use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

/// From now on, programs this process starts get its standard input, output and error only
/// where they are given to them on purpose.
///
/// A handle that is not there, or whose mark cannot be changed, stays as it is.
pub fn keep_standard_handles() {
    let handles = [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        if handle.is_null() {
            continue;
        }
        // SAFETY: the handle is a standard handle of this process, which stays open as long as
        // the process runs; the call changes nothing but its mark and takes no memory.
        let _ = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}
