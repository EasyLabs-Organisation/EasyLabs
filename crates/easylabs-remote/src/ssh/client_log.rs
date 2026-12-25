//! What the SSH client says itself, kept apart from what the machine says.
//!
//! The standard error of `ssh` carries three voices: the messages of the client, the
//! greeting of the server, and the standard error of whatever runs on the machine. Read
//! together, a harmless line of a program (`cat: ...: Permission denied`) would pass for a
//! refused login. So every session starts with `-E <file>`: the client then writes its own
//! messages to that file, and only that file is read for the reason of a failure
//! (`diagnose.rs`). The greeting and the programs stay on standard error.
//!
//! The file lies in a fresh folder of the temporary folder of this account and goes with
//! the session. It can name the machine, the account and the key file, so its text is
//! treated like every other text of the client: never part of an error.

use super::probe::Folder;
use crate::RemoteError;
use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

/// The file one session of the client writes its messages to; removed when dropped, after
/// the client ended.
pub(crate) struct ClientLog {
    file: PathBuf,
    /// Dropped after the file was removed: a folder can only go when it is empty.
    _folder: Folder,
}

impl ClientLog {
    /// A file name in a fresh folder. The client makes the file.
    pub(crate) fn new() -> Result<Self, RemoteError> {
        let folder = Folder::new().map_err(|error| {
            RemoteError::local(
                "the folder for the messages of the SSH client could not be made",
                &error,
            )
        })?;
        Ok(Self {
            file: folder.path().join("client.log"),
            _folder: folder,
        })
    }

    /// The arguments that send the messages there.
    pub(crate) fn args(&self) -> [OsString; 2] {
        [OsString::from("-E"), self.file.clone().into_os_string()]
    }

    /// The last whole lines the client wrote, at most `max_bytes`; empty if it wrote
    /// nothing or the file cannot be read.
    pub(crate) fn tail(&self, max_bytes: usize) -> String {
        self.read_tail(u64::try_from(max_bytes).unwrap_or(u64::MAX))
            .unwrap_or_default()
    }

    fn read_tail(&self, max_bytes: u64) -> std::io::Result<String> {
        let mut file = File::open(&self.file)?;
        let start = file.metadata()?.len().saturating_sub(max_bytes);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(max_bytes).read_to_end(&mut bytes)?;
        Ok(whole_lines(&bytes, start > 0))
    }
}

impl Drop for ClientLog {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// `tail` as text. When its start was cut off, the cut line goes as well.
pub(crate) fn whole_lines(tail: &[u8], cut: bool) -> String {
    let kept = if cut {
        tail.iter()
            .position(|byte| *byte == b'\n')
            .map_or(&[][..], |at| &tail[at + 1..])
    } else {
        tail
    };
    String::from_utf8_lossy(kept).into_owned()
}

#[cfg(test)]
mod tests {
    use super::ClientLog;

    #[test]
    fn the_last_whole_lines_are_read_and_the_file_goes_with_the_session() {
        let log = ClientLog::new().expect("log");
        assert_eq!(log.tail(100), "", "a client that said nothing");
        let [option, file] = log.args();
        assert_eq!(option, "-E");
        let file = std::path::PathBuf::from(file);
        std::fs::write(&file, "first line\nsecond line\nthird\n").expect("messages");
        assert_eq!(log.tail(100), "first line\nsecond line\nthird\n");
        assert_eq!(log.tail(10), "third\n", "a cut line is left out");
        let folder = file.parent().expect("folder").to_path_buf();
        drop(log);
        assert!(!file.exists());
        assert!(!folder.exists());
    }
}
