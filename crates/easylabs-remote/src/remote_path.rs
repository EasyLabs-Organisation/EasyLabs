//! Paths on the machine and command arguments: plain characters only.
//!
//! On Colab a command reaches the machine as one `!` line of IPython, which expands
//! `$name`, `{expression}` and more before a shell sees it; over SSH it reaches the login
//! shell of the account, which may be a POSIX shell, `cmd.exe` or PowerShell. Quoting for
//! all of them at once is easy to get wrong, so values may hold only characters that none
//! of them treats specially, and are refused otherwise, never changed.

use crate::RemoteError;
use std::fmt;

/// Characters a path segment or an argument may hold, besides ASCII letters and digits.
const PATH_EXTRA: &[u8] = b"._-";
const ARGUMENT_EXTRA: &[u8] = b"._-/:=,+@";

/// The longest argument, and the longest path on the machine, in bytes.
pub(crate) const MAX_ARGUMENT_BYTES: usize = 4096;

/// The longest name of a file or folder on the machine, in bytes.
const MAX_SEGMENT_BYTES: usize = 255;

/// The longest command line that is sent, in bytes. It leaves room for the options of
/// `ssh` below the 32 767 characters Windows allows for the line of a program.
pub(crate) const MAX_COMMAND_LINE_BYTES: usize = 16 * 1024;

/// An absolute path on the machine: `/` and segments of ASCII letters, digits, `.`, `_`
/// and `-`; no empty segment, no `.` or `..`, no trailing `/`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemotePath(String);

impl RemotePath {
    /// Checks a path.
    pub fn new(path: &str) -> Result<Self, RemoteError> {
        let refused = |reason| RemoteError::InvalidRemotePath { reason };
        let Some(rest) = path.strip_prefix('/') else {
            return Err(refused("it has to start with /"));
        };
        if rest.is_empty() {
            return Err(refused("it has to name something below /"));
        }
        if path.len() > MAX_ARGUMENT_BYTES {
            return Err(refused("it is longer than 4096 bytes"));
        }
        for segment in rest.split('/') {
            check_segment(segment).map_err(refused)?;
        }
        Ok(Self(path.to_owned()))
    }

    /// The path.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path without its leading `/`, as the Jupyter contents and files APIs want it.
    pub(crate) fn relative(&self) -> &str {
        &self.0[1..]
    }

    /// The folder that holds this path, unless it is directly below `/`.
    pub fn parent(&self) -> Option<Self> {
        let (parent, _) = self.0.rsplit_once('/')?;
        (!parent.is_empty()).then(|| Self(parent.to_owned()))
    }

    /// The last segment.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// This path with a relative path of plain segments behind it (written with `/`).
    pub fn join(&self, relative: &str) -> Result<Self, RemoteError> {
        Self::new(&format!("{}/{relative}", self.0))
    }

    /// Every folder from the top down to the parent of this path, without `/` itself.
    pub(crate) fn ancestors(&self) -> Vec<Self> {
        let mut folders = Vec::new();
        let mut current = self.parent();
        while let Some(folder) = current {
            current = folder.parent();
            folders.push(folder);
        }
        folders.reverse();
        folders
    }
}

/// The debug output leaves the path out: a path may hold the name of the account.
impl fmt::Debug for RemotePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RemotePath(..)")
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn check_segment(segment: &str) -> Result<(), &'static str> {
    if segment.is_empty() {
        return Err("it has an empty segment (// or a trailing /)");
    }
    if segment == "." || segment == ".." {
        return Err("it has a . or .. segment");
    }
    if segment.len() > MAX_SEGMENT_BYTES {
        return Err("a segment is longer than 255 bytes");
    }
    if !segment
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || PATH_EXTRA.contains(&byte))
    {
        return Err("only ASCII letters, digits, '.', '_' and '-' are allowed");
    }
    Ok(())
}

/// Checks a relative path of plain segments, such as the file of a checkpoint event.
pub(crate) fn check_relative(path: &str) -> Result<(), RemoteError> {
    let refused = |reason| RemoteError::InvalidRemotePath { reason };
    if path.is_empty() || path.starts_with('/') {
        return Err(refused("it has to be a relative path"));
    }
    path.split('/').try_for_each(check_segment).map_err(refused)
}

/// Checks a command argument: not empty, at most [`MAX_ARGUMENT_BYTES`] long, only ASCII
/// letters, digits and `._-/:=,+@`. These are the characters that neither a POSIX shell,
/// nor `cmd.exe`, nor PowerShell, nor IPython reads as more than text inside a word in
/// single quotes; anything else is refused, never changed.
pub(crate) fn check_argument(argument: &str) -> Result<(), RemoteError> {
    let refused = |reason| RemoteError::InvalidArgument { reason };
    if argument.is_empty() {
        return Err(refused("it is empty"));
    }
    if argument.len() > MAX_ARGUMENT_BYTES {
        return Err(refused("it is longer than 4096 bytes"));
    }
    if !argument
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || ARGUMENT_EXTRA.contains(&byte))
    {
        return Err(refused(
            "only ASCII letters, digits and . _ - / : = , + @ are allowed, because a shell (POSIX, cmd.exe or PowerShell) or IPython would read other characters as more than text",
        ));
    }
    Ok(())
}

/// Checks the length of a whole command line.
pub(crate) fn check_line_length(line: &str) -> Result<(), RemoteError> {
    if line.len() > MAX_COMMAND_LINE_BYTES {
        return Err(RemoteError::InvalidArgument {
            reason: "the command line would be longer than 16384 bytes",
        });
    }
    Ok(())
}

/// Checks the program of a command: an absolute [`RemotePath`] or a plain name.
pub(crate) fn check_program(program: &str) -> Result<(), RemoteError> {
    let refused = || RemoteError::InvalidArgument {
        reason: "the program has to be a plain absolute path or a plain name",
    };
    if program.starts_with('/') {
        return RemotePath::new(program).map(|_| ()).map_err(|_| refused());
    }
    match check_segment(program) {
        Ok(()) if !program.starts_with('-') => Ok(()),
        _ => Err(refused()),
    }
}

#[cfg(test)]
mod tests {
    use super::{RemotePath, check_argument, check_program, check_relative};

    #[test]
    fn ancestors_run_from_the_top() {
        let path = RemotePath::new("/content/a/b/file.bin").expect("path");
        let folders: Vec<String> = path
            .ancestors()
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        assert_eq!(folders, ["/content", "/content/a", "/content/a/b"]);
        assert!(RemotePath::new("/x").expect("path").ancestors().is_empty());
        assert_eq!(path.relative(), "content/a/b/file.bin");
        assert_eq!(path.file_name(), "file.bin");
    }

    #[test]
    fn arguments_programs_and_relative_paths() {
        assert!(check_argument("--heartbeat-ms").is_ok());
        assert!(check_argument("/content/a.bin").is_ok());
        assert!(check_argument("a=b,c:d+e@f").is_ok());
        for bad in ["%PATH%", "a%b", "a b", "a'b", "a!b", "a^b"] {
            assert!(check_argument(bad).is_err(), "{bad}");
        }
        assert!(check_argument(&"a".repeat(4096)).is_ok());
        assert!(check_argument(&"a".repeat(4097)).is_err());
        assert!(check_program("sha256sum").is_ok());
        assert!(check_program("/content/bin/worker").is_ok());
        assert!(check_program("-rf").is_err());
        assert!(check_program("a b").is_err());
        assert!(check_relative("checkpoints/step-3.bin").is_ok());
        for bad in ["", "/abs", "../x", "a/../b", "a//b", "a/b/", "a b"] {
            assert!(check_relative(bad).is_err(), "{bad}");
        }
    }
}
