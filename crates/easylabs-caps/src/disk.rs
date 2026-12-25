//! The free space of a disk, asked of the operating system.
//!
//! On Windows through `GetDiskFreeSpaceExW`: the bytes the calling user may still write,
//! which respects disk quotas. Elsewhere through the POSIX program `df -P -k`, started by
//! its absolute path with an empty environment; that path is neither built nor tested on
//! those systems yet.

use std::{
    io,
    path::{Path, PathBuf},
};

/// The bytes the calling user can still write on the disk that holds `folder`.
///
/// `folder` need not exist yet: the nearest folder above it that exists is asked, so that
/// the space can be checked before a folder is created. Fails if no part of the path
/// exists or the system cannot tell.
pub fn free_disk_bytes(folder: &Path) -> io::Result<u64> {
    let existing = nearest_existing(folder)?;
    available(&existing)
}

/// `path`, or the nearest folder above it that exists.
fn nearest_existing(path: &Path) -> io::Result<PathBuf> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if !candidate.as_os_str().is_empty() && candidate.is_dir() {
            return Ok(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no part of the folder exists",
    ))
}

#[cfg(windows)]
fn available(folder: &Path) -> io::Result<u64> {
    crate::windows::free_bytes_for_caller(folder)
}

#[cfg(unix)]
fn available(folder: &Path) -> io::Result<u64> {
    use std::process::{Command, Stdio};

    // `df` is taken from its usual places, never from the search path of the environment.
    let program = ["/bin/df", "/usr/bin/df"]
        .into_iter()
        .map(Path::new)
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the program df was not found"))?;
    let output = Command::new(program)
        .env_clear()
        .env("LC_ALL", "C")
        .arg("-P")
        .arg("-k")
        .arg("--")
        .arg(folder)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!("df ended with {}", output.status)));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_df_available(&text).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the output of df could not be read",
        )
    })
}

#[cfg(not(any(windows, unix)))]
fn available(_folder: &Path) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the free space of a disk cannot be asked on this system",
    ))
}

/// The available bytes from the output of `df -P -k`: a head line, then one line
/// `<file system> <1024-blocks> <used> <available> <capacity>% <mounted on>`. The name of
/// the file system and the mount point may hold spaces, so the line is read around the
/// capacity, the one field that ends with `%` after three numbers.
#[cfg(any(unix, test))]
pub(crate) fn parse_df_available(output: &str) -> Option<u64> {
    let mut lines = output.lines().filter(|line| !line.trim().is_empty());
    let head = lines.next()?;
    if !head.contains("Available") && !head.contains("Avail") {
        return None;
    }
    let line = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    let number = |text: &str| text.parse::<u64>().ok();
    (4..fields.len()).find_map(|index| {
        let capacity = fields[index].strip_suffix('%')?;
        number(capacity)?;
        number(fields[index - 3])?;
        number(fields[index - 2])?;
        let kibibytes = number(fields[index - 1])?;
        kibibytes.checked_mul(1024)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_free_space_of_the_temporary_folder_is_known() {
        let free = free_disk_bytes(&std::env::temp_dir()).unwrap();
        assert!(free > 0, "a disk with tests running on it has room");
    }

    #[test]
    fn a_folder_that_does_not_exist_yet_is_asked_through_its_parent() {
        let temp = std::env::temp_dir();
        let missing = temp.join("easylabs-no-such-folder").join("below");
        assert!(!missing.exists());
        assert!(free_disk_bytes(&missing).unwrap() > 0);
    }

    #[test]
    fn a_path_without_any_existing_part_is_an_error() {
        assert_eq!(
            free_disk_bytes(Path::new("")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn the_output_of_df_is_read_around_the_capacity() {
        let linux = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
                     /dev/nvme0n1p2   490617784 245308892 220287596      53% /\n";
        assert_eq!(parse_df_available(linux), Some(220_287_596 * 1024));
        let spaces = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                      map auto home 100 40 60 40% /Volumes/My Disk\n";
        assert_eq!(parse_df_available(spaces), Some(60 * 1024));
        let mac = "Filesystem   1024-blocks      Used Available Capacity  Mounted on\n\
                   /dev/disk3s5  971350180 524036856 427838932    56%    /System/Volumes/Data\n";
        assert_eq!(parse_df_available(mac), Some(427_838_932 * 1024));
    }

    #[test]
    fn output_of_df_that_is_not_one_line_of_numbers_is_refused() {
        for output in [
            "",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n",
            "something else\n/dev/x 1 2 3 4% /\n",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 1 2 three 4% /\n",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 1 2 3 4% /\n/dev/y 1 2 3 4% /y\n",
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 1 2 99999999999999999999 4% /\n",
        ] {
            assert_eq!(parse_df_available(output), None, "{output:?}");
        }
    }
}
