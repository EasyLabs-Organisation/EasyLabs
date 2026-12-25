//! Telling a file that does not exist from one that cannot be looked at or is being replaced.

use crate::disk::nothing_has_the_name;
use std::{
    fs::{self, Metadata},
    io::{self, ErrorKind},
    path::Path,
    thread,
    time::Duration,
};

/// The pauses between two looks at a name that nothing has.
const PAUSES: [Duration; 3] = [
    Duration::from_millis(10),
    Duration::from_millis(30),
    Duration::from_millis(60),
];

/// Whether `error`, the answer to looking at a name, says that nothing has it.
///
/// Nothing is below a file either. Windows answers that with [`ErrorKind::NotFound`], as for
/// every other name that is free, Linux and macOS with [`ErrorKind::NotADirectory`].
pub(crate) fn says_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// Whether nothing has the name `path`. A link is something, wherever it leads, and a name the
/// system refuses to look at is not missing.
///
/// On Windows a drive that cannot be reached counts as one that holds nothing. A caller that
/// may write the file anew asks [`look_patiently`], which tells the two apart.
pub fn is_missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| says_missing(&error))
}

/// Whether `error`, which a call on `path` reported, says that nothing has that name.
///
/// A caller that takes a missing file or folder for "none" asks here and not for
/// [`ErrorKind::NotFound`] alone, which Linux and macOS do not report for a path below a file.
/// Their [`ErrorKind::NotADirectory`] is no answer by itself: listing or removing a file as if
/// it were a folder gives it on every system. So the name is looked at before the answer is yes.
pub fn nothing_at(path: &Path, error: &io::Error) -> bool {
    match error.kind() {
        ErrorKind::NotFound => true,
        ErrorKind::NotADirectory => is_missing(path),
        _ => false,
    }
}

/// What has the name `path`, without following a link. A name that nothing has is looked at
/// again for a tenth of a second before the answer is [`ErrorKind::NotFound`].
///
/// While a program replaces a file on Windows, another one that looks can be told for a
/// moment that there is no such file. A caller that takes a missing file for "nothing was
/// saved yet", and may later write a new one, has to ask here, or it could replace what it
/// never saw. If the folder is missing too, or is a file, the answer is given at once.
///
/// # Errors
///
/// [`ErrorKind::NotFound`] only if nothing has the name, on every system also below a file. A
/// drive that cannot be reached, which the standard library reports with that kind as well, is
/// [`ErrorKind::HostUnreachable`]. Everything else is what the system answers.
pub fn look_patiently(path: &Path) -> io::Result<Metadata> {
    let mut pauses = PAUSES.iter();
    loop {
        let error = match fs::symlink_metadata(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => error,
            // Nobody replaces a file below another file.
            Err(error) if error.kind() == ErrorKind::NotADirectory => {
                return Err(io::Error::new(ErrorKind::NotFound, error.to_string()));
            }
            answer => return answer,
        };
        if !nothing_has_the_name(&error) {
            return Err(io::Error::new(
                ErrorKind::HostUnreachable,
                error.to_string(),
            ));
        }
        let folder_is_there = path.parent().is_none_or(|folder| {
            folder.as_os_str().is_empty() || fs::symlink_metadata(folder).is_ok()
        });
        match pauses.next() {
            Some(pause) if folder_is_there => thread::sleep(*pause),
            _ => return Err(error),
        }
    }
}

/// What has the name `path`, which its folder listed a moment ago, without following a link; none
/// if nothing has it any more.
///
/// While a program deletes a file on Windows, a look of another one at it can be refused for a
/// moment. A name that is refused there is looked at again for a tenth of a second before that is
/// the answer.
///
/// # Errors
///
/// What the system answers if something has the name and cannot be looked at.
pub fn look_at_listed(path: &Path) -> io::Result<Option<Metadata>> {
    let pauses: &[Duration] = if cfg!(windows) { &PAUSES } else { &[] };
    look_again(path, pauses, || fs::symlink_metadata(path))
}

/// Looks at `path` with `look`, and once more after each of the `pauses` for as long as that is
/// refused.
fn look_again(
    path: &Path,
    pauses: &[Duration],
    mut look: impl FnMut() -> io::Result<Metadata>,
) -> io::Result<Option<Metadata>> {
    let mut pauses = pauses.iter();
    loop {
        let error = match look() {
            Ok(found) => return Ok(Some(found)),
            Err(error) if nothing_at(path, &error) => return Ok(None),
            Err(error) => error,
        };
        match pauses.next() {
            Some(pause) if error.kind() == ErrorKind::PermissionDenied => thread::sleep(*pause),
            _ => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PAUSES, is_missing, look_again, look_at_listed, look_patiently, nothing_at};
    use std::{
        fs::{self, File},
        io::ErrorKind,
        path::PathBuf,
        thread,
        time::Duration,
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("easylabs-ir-missing-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_whose_name_is_gone_for_a_moment_is_found() {
        let scratch = Scratch::new("moment");
        let path = scratch.0.join("settings.json");
        let late = path.clone();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            fs::write(late, b"settings").unwrap();
        });
        let found = look_patiently(&path);
        other.join().unwrap();
        assert!(found.is_ok_and(|found| found.is_file()));
    }

    /// Windows refuses a look at a file that another program deletes at this moment.
    #[test]
    fn a_listed_file_that_goes_while_it_is_looked_at_is_gone_and_not_refused() {
        let scratch = Scratch::new("goes");
        let path = scratch.0.join("step1.safetensors");
        let mut answers = vec![ErrorKind::NotFound, ErrorKind::PermissionDenied];
        let gone = look_again(&path, &PAUSES, || Err(answers.pop().unwrap().into()));
        assert!(gone.unwrap().is_none());
        assert!(answers.is_empty(), "it was looked at twice");
        assert!(look_at_listed(&path).unwrap().is_none());

        fs::write(&path, b"weights").unwrap();
        let found = look_at_listed(&path).unwrap().unwrap();
        assert!(found.is_file());
        // One that stays refused is there, and that is said after a tenth of a second.
        let mut looks = 0;
        let refused = look_again(&path, &PAUSES, || {
            looks += 1;
            Err(ErrorKind::PermissionDenied.into())
        });
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(looks, PAUSES.len() + 1);
    }

    #[test]
    fn a_file_that_is_not_there_is_missing_with_and_without_its_folder() {
        let scratch = Scratch::new("none");
        fs::write(scratch.0.join("notes.txt"), b"mine").unwrap();
        for path in [
            "settings.json",
            "no-folder/settings.json",
            "notes.txt/settings.json",
        ] {
            let error = look_patiently(&scratch.0.join(path)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotFound, "{path}: {error}");
        }
    }

    #[test]
    fn every_call_on_a_name_that_nothing_has_says_so() {
        let scratch = Scratch::new("every-call");
        fs::write(scratch.0.join("notes.txt"), b"mine").unwrap();
        for relative in ["none", "none/below", "notes.txt/below", "notes.txt/a/b"] {
            let path = scratch.0.join(relative);
            assert!(is_missing(&path), "{relative}");
            for (call, error) in [
                ("looking", fs::symlink_metadata(&path).unwrap_err()),
                ("opening", File::open(&path).unwrap_err()),
                ("listing", fs::read_dir(&path).unwrap_err()),
                ("resolving", fs::canonicalize(&path).unwrap_err()),
                ("removing", fs::remove_file(&path).unwrap_err()),
                ("removing a folder", fs::remove_dir(&path).unwrap_err()),
                ("removing a tree", fs::remove_dir_all(&path).unwrap_err()),
            ] {
                assert!(nothing_at(&path, &error), "{call} {relative}: {error}");
            }
        }
        assert_eq!(fs::read(scratch.0.join("notes.txt")).unwrap(), b"mine");
    }

    #[test]
    fn a_file_that_is_used_as_a_folder_is_there() {
        let scratch = Scratch::new("as-a-folder");
        let path = scratch.0.join("notes.txt");
        fs::write(&path, b"mine").unwrap();
        assert!(!is_missing(&path));
        for (call, error) in [
            ("listing", fs::read_dir(&path).unwrap_err()),
            ("removing a folder", fs::remove_dir(&path).unwrap_err()),
            ("removing a tree", fs::remove_dir_all(&path).unwrap_err()),
        ] {
            assert!(!nothing_at(&path, &error), "{call}: {error}");
        }
        assert_eq!(fs::read(&path).unwrap(), b"mine");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_is_there() {
        let scratch = Scratch::new("link");
        let path = scratch.0.join("link");
        std::os::unix::fs::symlink(scratch.0.join("none"), &path).unwrap();
        assert!(!is_missing(&path));
        let error = fs::remove_dir(&path).unwrap_err();
        assert!(!nothing_at(&path, &error), "{error}");
        assert!(fs::symlink_metadata(&path).is_ok());
    }
}
