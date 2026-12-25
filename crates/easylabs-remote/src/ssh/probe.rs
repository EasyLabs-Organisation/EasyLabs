//! The folder of the check of the client: made fresh below the temporary folder of this
//! account, it holds one file named `none` and is removed again when the check ends.

use easylabs_ir::{WriteOptions, write_atomic};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// Makes the names of the folders of one program differ.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder made for one check; removed with its file when dropped.
pub(crate) struct Folder {
    path: PathBuf,
    /// The temporary file of the write of `none`, if it could not be removed at once.
    left_over: Option<PathBuf>,
}

impl Folder {
    /// A folder that did not exist before: an existing one of the same name is never
    /// used.
    pub(crate) fn new() -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        for _ in 0..16 {
            let path = base.join(format!(
                "easylabs-ssh-check-{}-{nanos}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        left_over: None,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the file `none` into the folder; it must not exist yet.
    pub(crate) fn plant(&mut self, text: &[u8]) -> std::io::Result<()> {
        let options = WriteOptions { overwrite: false };
        let (left_over, result) = match write_atomic(&self.path.join("none"), text, options) {
            Ok(written) => (written.left_over, Ok(())),
            Err(error) => (
                error.left_over().cloned(),
                Err(std::io::Error::other("the file could not be written")),
            ),
        };
        self.left_over = left_over.map(|stays| PathBuf::from(stays.path));
        result
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(stays) = &self.left_over {
            let _ = std::fs::remove_file(stays);
        }
        let _ = std::fs::remove_file(self.path.join("none"));
        let _ = std::fs::remove_dir(&self.path);
    }
}
