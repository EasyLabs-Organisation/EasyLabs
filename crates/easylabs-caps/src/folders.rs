//! What the standard library does not offer for folders: two that take each other's name in one
//! step ([`exchange_names`]), whether this account may write to one ([`may_write`]), and whether one
//! belongs to another account ([`is_of_another_account`]) or to the administrator
//! ([`is_of_administrator`]).

use std::{io, path::Path};

/// Gives what is called `one` the name `other`, and what is called `other` the name `one`, in one
/// step. At every moment each of the names leads to one of the two, whole.
///
/// macOS and Linux can do that, on a drive whose file system can: APFS, ext4, XFS and Btrfs do.
/// Both have to be there, and on the same drive. A link is exchanged itself and not followed.
///
/// # Errors
///
/// What the system answers. [`io::ErrorKind::Unsupported`] comes from a file system without such
/// a step, and from every system but macOS and Linux; some file systems say
/// [`io::ErrorKind::InvalidInput`] instead.
pub fn exchange_names(one: &Path, other: &Path) -> io::Result<()> {
    system::exchange_names(one, other)
}

/// Whether the account of this program may put something into the folder `folder` and take
/// something out of it. Nothing is written to find out.
///
/// # Errors
///
/// What the system answers if it may not: [`io::ErrorKind::PermissionDenied`], or
/// [`io::ErrorKind::ReadOnlyFilesystem`] for a drive nobody can write to, such as an open disk
/// image. Only Unix can be asked; elsewhere it is [`io::ErrorKind::Unsupported`].
pub fn may_write(folder: &Path) -> io::Result<()> {
    system::may_write(folder)
}

/// Whether the file or folder `path` belongs to another account than the one this program runs as.
/// A link is not followed.
///
/// `false` where there is nothing or nobody can tell, and on every system but Unix: elsewhere what an
/// account may do with a file does not hang on whom it belongs to.
pub fn is_of_another_account(path: &Path) -> bool {
    system::is_of_another_account(path)
}

/// Whether the file or folder `path` belongs to the administrator of the computer. A link is not
/// followed.
///
/// `false` where there is nothing or nobody can tell, and on every system but Unix.
pub fn is_of_administrator(path: &Path) -> bool {
    system::is_of_administrator(path)
}

#[cfg(unix)]
mod system {
    use std::{
        ffi::{CString, c_char, c_int},
        io,
        os::unix::{ffi::OsStrExt as _, fs::MetadataExt as _},
        path::Path,
    };

    /// `W_OK` of `unistd.h`.
    const TO_WRITE: c_int = 2;

    unsafe extern "C" {
        /// `access` of `unistd.h`.
        fn access(path: *const c_char, mode: c_int) -> c_int;

        /// `geteuid` of `unistd.h`. Linux and macOS number the accounts with 32 bits.
        fn geteuid() -> u32;
    }

    /// `path` as the system takes it.
    fn text(path: &Path) -> io::Result<CString> {
        Ok(CString::new(path.as_os_str().as_bytes())?)
    }

    /// The answer of a call that says 0 when it did what it was asked.
    fn answer(said: c_int) -> io::Result<()> {
        if said == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub(super) fn may_write(folder: &Path) -> io::Result<()> {
        let folder = text(folder)?;
        // SAFETY: the text ends with a zero and lives until the call has returned.
        answer(unsafe { access(folder.as_ptr(), TO_WRITE) })
    }

    pub(super) fn is_of_another_account(path: &Path) -> bool {
        // SAFETY: the call takes nothing, changes nothing and cannot fail.
        let own = unsafe { geteuid() };
        std::fs::symlink_metadata(path).is_ok_and(|found| found.uid() != own)
    }

    pub(super) fn is_of_administrator(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|found| found.uid() == 0)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn exchange_names(one: &Path, other: &Path) -> io::Result<()> {
        /// `RENAME_SWAP` of `sys/stdio.h`.
        const SWAP: std::ffi::c_uint = 2;
        unsafe extern "C" {
            /// `renamex_np` of `stdio.h`, since macOS 10.12.
            fn renamex_np(from: *const c_char, to: *const c_char, how: std::ffi::c_uint) -> c_int;
        }
        let (one, other) = (text(one)?, text(other)?);
        // SAFETY: both texts end with a zero and live until the call has returned.
        answer(unsafe { renamex_np(one.as_ptr(), other.as_ptr(), SWAP) })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn exchange_names(one: &Path, other: &Path) -> io::Result<()> {
        /// `AT_FDCWD` of `fcntl.h`: a path that is not a full one begins in the current folder.
        const HERE: c_int = -100;
        /// `RENAME_EXCHANGE` of `stdio.h`.
        const EXCHANGE: std::ffi::c_uint = 2;
        unsafe extern "C" {
            /// `renameat2` of `stdio.h`, since glibc 2.28.
            fn renameat2(
                from_folder: c_int,
                from: *const c_char,
                to_folder: c_int,
                to: *const c_char,
                how: std::ffi::c_uint,
            ) -> c_int;
        }
        let (one, other) = (text(one)?, text(other)?);
        // SAFETY: both texts end with a zero and live until the call has returned; the folders
        // are the constant for the current one, which is no open file.
        answer(unsafe { renameat2(HERE, one.as_ptr(), HERE, other.as_ptr(), EXCHANGE) })
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(super) fn exchange_names(_one: &Path, _other: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(not(unix))]
mod system {
    use std::{io, path::Path};

    pub(super) fn exchange_names(_one: &Path, _other: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn may_write(_folder: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn is_of_another_account(_path: &Path) -> bool {
        false
    }

    pub(super) fn is_of_administrator(_path: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{exchange_names, is_of_administrator, is_of_another_account, may_write};
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("easylabs-caps-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// The folder `name` with one file that says `text`.
        fn folder(&self, name: &str, text: &str) -> PathBuf {
            let folder = self.0.join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("who.txt"), text).unwrap();
            folder
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn who(folder: &Path) -> String {
        fs::read_to_string(folder.join("who.txt")).unwrap()
    }

    /// The names go over, with everything in the folders, also between two places of one drive.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn two_folders_take_the_name_of_each_other() {
        let scratch = Scratch::new("exchange");
        let one = scratch.folder("an é with spaces.app", "one");
        let other = scratch.folder("below/another/other.app", "other");
        for (first, second) in [("other", "one"), ("one", "other")] {
            exchange_names(&one, &other).unwrap();
            assert_eq!(
                (who(&one), who(&other)),
                (first.to_owned(), second.to_owned())
            );
        }
        // Without the other one nothing happens.
        let missing = scratch.0.join("missing");
        let error = exchange_names(&one, &missing).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(who(&one), "one");
        assert!(!missing.exists());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    #[test]
    fn where_the_system_has_no_such_step_nothing_happens() {
        let scratch = Scratch::new("exchange");
        let (one, other) = (scratch.folder("a", "one"), scratch.folder("b", "other"));
        let error = exchange_names(&one, &other).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(
            (who(&one), who(&other)),
            ("one".to_owned(), "other".to_owned())
        );
        assert!(may_write(&one).is_err(), "nobody can be asked");
        assert!(!is_of_another_account(&one), "it stands in nobody's way");
        assert!(!is_of_administrator(&one), "nobody can be asked");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_without_the_right_to_write_says_so() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let scratch = Scratch::new("may-write");
        let folder = scratch.folder("folder", "one");
        may_write(&folder).unwrap();
        let set = |rights| fs::set_permissions(&folder, fs::Permissions::from_mode(rights));
        set(0o555).unwrap();
        let answer = may_write(&folder);
        let is_superuser = fs::metadata(&folder).unwrap().uid() == 0;
        set(0o755).unwrap();
        // The superuser may write whatever the rights say.
        if !is_superuser {
            assert_eq!(answer.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
        let missing = may_write(&scratch.0.join("missing")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert!(may_write(Path::new("a\0b")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn what_this_program_made_belongs_to_its_own_account() {
        use std::os::unix::fs::MetadataExt as _;
        let scratch = Scratch::new("own");
        let folder = scratch.folder("folder", "one");
        for own in [folder.clone(), folder.join("who.txt")] {
            assert!(!is_of_another_account(&own), "{own:?}");
        }
        assert!(!is_of_another_account(&scratch.0.join("missing")));
        // The topmost folder belongs to the superuser.
        let is_superuser = fs::metadata(&folder).unwrap().uid() == 0;
        assert_eq!(is_of_another_account(Path::new("/")), !is_superuser);
    }

    #[cfg(unix)]
    #[test]
    fn the_administrator_is_told_from_everybody_else() {
        use std::os::unix::fs::MetadataExt as _;
        let scratch = Scratch::new("administrator");
        let folder = scratch.folder("folder", "one");
        let is_superuser = fs::metadata(&folder).unwrap().uid() == 0;
        for own in [folder.clone(), folder.join("who.txt")] {
            assert_eq!(is_of_administrator(&own), is_superuser, "{own:?}");
        }
        assert!(!is_of_administrator(&scratch.0.join("missing")));
        assert!(is_of_administrator(Path::new("/")));
    }
}
