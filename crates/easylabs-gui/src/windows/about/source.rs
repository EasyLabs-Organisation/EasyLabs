//! Where the licence file comes from: the files that come with the program. Read in the
//! background, never more than [`MAX_LICENCE_FILE_BYTES`].

use super::licences::FILE_NAME;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::PathBuf;

/// The largest licence file that is read. The file of the current build has less than one
/// megabyte; a larger one is not what this program was shipped with.
pub const MAX_LICENCE_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Why there is a licence file, but it is not shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LicenceError {
    /// It could not be read.
    #[error("the licence file could not be read: {reason}")]
    Unreadable {
        /// What the system said; no path.
        reason: String,
    },
    /// It is larger than a licence file of EasyLabs can be.
    #[error("the licence file is larger than {limit} bytes")]
    TooLarge {
        /// The largest size read.
        limit: u64,
    },
    /// It is not a licence file of EasyLabs, or it is damaged.
    #[error("the file is not a complete licence file of EasyLabs: wrong at {part}")]
    NotRecognised {
        /// The part that is wrong.
        part: String,
    },
}

impl LicenceError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unreadable { .. } => "EL-GUI-401",
            Self::TooLarge { .. } => "EL-GUI-402",
            Self::NotRecognised { .. } => "EL-GUI-403",
        }
    }
}

/// Reads the licence file, if there is one.
pub trait LicenceStore: Send + Sync {
    /// The bytes of the file, or `None` if there is no file. Called from a background task.
    fn read(&self) -> Result<Option<Vec<u8>>, LicenceError>;
}

/// No licence file, as in a build from source.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoLicenceFile;

impl LicenceStore for NoLicenceFile {
    fn read(&self) -> Result<Option<Vec<u8>>, LicenceError> {
        Ok(None)
    }
}

/// The licence file at a place on disk.
#[derive(Debug, Clone)]
pub struct LicenceFile {
    path: PathBuf,
}

impl LicenceFile {
    /// The file at `path`.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The file `THIRD-PARTY-LICENSES.txt` among the files that come with the running program
    /// ([`own_files`](easylabs_core::own_files)), or `None` if the system does not say where the
    /// program is.
    pub fn beside_program() -> Option<Self> {
        let program = easylabs_core::own_program().ok()?;
        Some(Self::at(easylabs_core::own_files(&program).join(FILE_NAME)))
    }
}

impl LicenceStore for LicenceFile {
    fn read(&self) -> Result<Option<Vec<u8>>, LicenceError> {
        read_bounded(self, MAX_LICENCE_FILE_BYTES)
    }
}

fn unreadable(error: &io::Error) -> LicenceError {
    // The kind only: the message of the system may name the folder of the person.
    LicenceError::Unreadable {
        reason: error.kind().to_string(),
    }
}

fn read_bounded(file: &LicenceFile, limit: u64) -> Result<Option<Vec<u8>>, LicenceError> {
    match std::fs::metadata(&file.path) {
        Ok(found) if !found.is_file() => {
            return Err(LicenceError::Unreadable {
                reason: "it is not a file".to_owned(),
            });
        }
        Ok(found) if found.len() > limit => return Err(LicenceError::TooLarge { limit }),
        Ok(_) => {}
        Err(error) if easylabs_ir::nothing_at(&file.path, &error) => return Ok(None),
        Err(error) => return Err(unreadable(&error)),
    }
    let mut bytes = Vec::new();
    // Bounded while reading too: the file may grow after its size was looked at.
    File::open(&file.path)
        .map_err(|error| unreadable(&error))?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error))?;
    if bytes.len() as u64 > limit {
        return Err(LicenceError::TooLarge { limit });
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// A folder of this test alone inside the target folder of the workspace.
    fn folder(name: &str) -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!(
                "easylabs-licence-source-{name}-{}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn done(folder: &Path) {
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn no_file_is_not_an_error() {
        let folder = folder("none");
        let file = LicenceFile::at(folder.join(FILE_NAME));
        assert_eq!(file.read(), Ok(None));
        assert_eq!(NoLicenceFile.read(), Ok(None));
        done(&folder);
    }

    #[test]
    fn a_file_up_to_the_limit_is_read_and_a_larger_one_refused() {
        let folder = folder("limit");
        let path = folder.join(FILE_NAME);
        std::fs::write(&path, b"12345").unwrap();
        let file = LicenceFile::at(&path);
        assert_eq!(read_bounded(&file, 5), Ok(Some(b"12345".to_vec())));
        assert_eq!(
            read_bounded(&file, 4),
            Err(LicenceError::TooLarge { limit: 4 })
        );
        done(&folder);
    }

    #[test]
    fn a_folder_in_the_place_of_the_file_is_unreadable_and_names_no_path() {
        let folder = folder("folder");
        let file = LicenceFile::at(folder.join(FILE_NAME));
        std::fs::create_dir(folder.join(FILE_NAME)).unwrap();
        let error = file.read().unwrap_err();
        assert_eq!(error.code(), "EL-GUI-401");
        let said = error.to_string();
        assert!(!said.contains("easylabs-licence-source"), "{said}");
        done(&folder);
    }
}
