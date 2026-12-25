//! Helpers shared by the integration tests.

use easylabs_ir::{Hardware, Limits, SafetyProfile};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// A fresh, empty folder for one test. The caller removes it.
#[allow(dead_code)]
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-ir-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A fresh, empty folder for one test that is removed when the value is dropped, also when
/// the test fails half way.
#[allow(dead_code)]
pub struct Scratch(pub PathBuf);

impl Scratch {
    /// A new folder for the test `test`.
    #[allow(dead_code)]
    pub fn new(test: &str) -> Self {
        Self(scratch_folder(test))
    }

    /// The path of `name` inside the folder.
    #[allow(dead_code)]
    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The limits of the learning profile on a machine with 16 GiB of memory.
#[allow(dead_code)]
pub fn learning_limits() -> Limits {
    SafetyProfile::Learning.limits(&HARDWARE)
}

/// A machine with 16 GiB of memory.
#[allow(dead_code)]
pub const HARDWARE: Hardware = Hardware { memory_mib: 16_384 };

/// Links to folders judged by their result: the module the feature `faults` gives the
/// tests of other crates, compiled here from its source, as this crate cannot turn on its
/// own feature for its tests.
#[allow(dead_code)]
#[path = "../../src/test_links.rs"]
pub mod links;

/// Makes `link` a symbolic link to `target`, a folder or a file. On Windows this needs the
/// right to make symbolic links (developer mode or an administrator); without it the test
/// fails and says so, instead of passing without having checked anything.
#[allow(dead_code)]
pub fn make_symbolic_link(link: &std::path::Path, target: &std::path::Path) {
    #[cfg(windows)]
    let made = if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    };
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    if let Err(error) = made {
        panic!(
            "this machine does not let the test make the symbolic link {}: {error}. On \
             Windows, switch on developer mode or run the test as an administrator; the \
             check of symbolic links is NOT tested here",
            link.display()
        );
    }
}
