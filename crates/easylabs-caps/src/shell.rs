//! Opening a web page in the browser and a folder in the file manager of Windows, through
//! the shell (`ShellExecuteExW`).
//!
//! The shell is called directly: there is no command line another program could read
//! differently, and no arguments are passed. Because the shell can also start programs,
//! only two kinds of target are handed to it, each with the verb that fits it: a plain
//! `https` address (`open`) and an existing folder on a local disk (`explore`, a verb that
//! programs do not have). Everything else is refused before the shell is called.
//!
//! These checks say what is safe to hand over, not what should be opened: which pages and
//! folders a program offers is up to the program.
//!
//! [`show_message`] shows a plain message window of Windows, for a program whose own window is
//! not there to say something.

use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, Prefix};

/// The longest address handed to the shell, in bytes.
const MAX_ADDRESS_BYTES: usize = 2048;

/// Why nothing was opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShellError {
    /// The target is not one that is handed to the shell; the shell was not called.
    #[error("{reason}")]
    Refused {
        /// What is wrong with the target.
        reason: &'static str,
    },
    /// The shell was asked and did not open it.
    #[error("Windows did not open it: {detail}")]
    Failed {
        /// The message of the operating system.
        detail: String,
    },
}

/// Opens the web page at `address` in the browser the person set in Windows.
///
/// Returns once the shell has taken the address over, which can take a moment.
///
/// # Errors
///
/// [`ShellError::Refused`] for everything [`check_page`] refuses, and
/// [`ShellError::Failed`] when the shell reports an error, for example because no browser
/// is set.
pub fn open_page(address: &str) -> Result<(), ShellError> {
    check_page(address)?;
    crate::windows::shell_execute("open", address.encode_utf16())
}

/// Shows `folder` in the file manager of Windows.
///
/// Returns once the shell has taken the folder over, which can take a moment.
///
/// # Errors
///
/// [`ShellError::Refused`] for everything [`check_folder`] refuses, and
/// [`ShellError::Failed`] when the shell reports an error.
pub fn open_folder(folder: &Path) -> Result<(), ShellError> {
    check_folder(folder)?;
    // With a separator at its end the text names a folder and nothing else: without it, the
    // shell may take `files.exe` beside it for `files`.
    let mut target: Vec<u16> = folder.as_os_str().encode_wide().collect();
    if target.last() != Some(&u16::from(b'\\')) {
        target.push(u16::from(b'\\'));
    }
    crate::windows::shell_execute("explore", target)
}

/// Shows `text` under `title` in a message window of Windows and returns once the person closed
/// it.
///
/// It is for a program whose own window did not open or is gone: this one belongs to Windows and
/// needs nothing of the program's own drawing. Windows cuts nothing off, but the window has no
/// scroll bar, so a text should fit on a screen. Ctrl+C copies all of it.
///
/// # Errors
///
/// [`ShellError::Refused`] for a text with a NUL character, which would end it there, and
/// [`ShellError::Failed`] when Windows shows no window, for example without a desktop.
pub fn show_message(title: &str, text: &str) -> Result<(), ShellError> {
    crate::windows::message_box(title, text)
}

/// Checks that `address` may be handed to the shell: it starts with `https://` in lower
/// case, names a host without a user name, and holds only characters an address is made of
/// (no space, quotation mark, backslash, control character or letter outside ASCII).
///
/// # Errors
///
/// [`ShellError::Refused`] with the reason.
pub fn check_page(address: &str) -> Result<(), ShellError> {
    let refused = |reason| Err(ShellError::Refused { reason });
    if address.len() > MAX_ADDRESS_BYTES {
        return refused("the address is too long");
    }
    let Some(rest) = address.strip_prefix("https://") else {
        return refused("only https addresses are opened");
    };
    let allowed = |byte: u8| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@'
            )
            || matches!(byte, b'!' | b'$' | b'&' | b'(' | b')' | b'*')
            || matches!(byte, b'+' | b',' | b';' | b'=' | b'%')
    };
    if !rest.bytes().all(allowed) {
        return refused("the address holds a character that no address is made of");
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        return refused("the address names no host");
    }
    if host.contains('@') {
        return refused("the address holds a user name");
    }
    Ok(())
}

/// Checks that `folder` may be handed to the shell: the full, plain path (`C:\...`, no
/// network share, no device, no `..`) of an existing folder that is no link, without a part
/// that Windows would show as something else than a folder.
///
/// # Errors
///
/// [`ShellError::Refused`] with the reason.
pub fn check_folder(folder: &Path) -> Result<(), ShellError> {
    let refused = |reason| Err(ShellError::Refused { reason });
    // Checked before anything touches the file system: looking at a share already connects
    // to it.
    let mut parts = folder.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Prefix(prefix)), Some(Component::RootDir))
            if matches!(prefix.kind(), Prefix::Disk(_)) => {}
        _ => return refused("it is not the full path of a folder on a local disk"),
    }
    for part in parts {
        let Component::Normal(name) = part else {
            return refused("the path leaves a folder it names");
        };
        let Some(name) = name.to_str() else {
            return refused("the path holds a name that is not text");
        };
        if name.chars().any(|c| c.is_control() || c == '"') {
            return refused("the path holds a character that no folder name has");
        }
        // `Name.{class id}` is shown as the object with that id, not as the folder.
        if name.contains(".{") {
            return refused("the path names an object of Windows, not a folder");
        }
    }
    let Ok(metadata) = std::fs::symlink_metadata(folder) else {
        return refused("the folder does not exist or cannot be reached");
    };
    if metadata.file_type().is_symlink() {
        return refused("it is a link or a junction");
    }
    if !metadata.is_dir() {
        return refused("it is not a folder");
    }
    Ok(())
}
