//! Loading one file of an entry into the staging folder, checking size and checksum while
//! it is written.

use crate::{
    Components, Entry, FileSpec, InstallError, Progress, Source,
    layout::{FILES_FOLDER, join_relative},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

/// The size of the blocks a file is read in. Between two blocks the cancel signal is
/// looked at and progress is reported.
const CHUNK_BYTES: usize = 64 * 1024;

impl Components {
    /// Loads one file of `entry` from `source` into the staging `folder`, checking it
    /// while it is written. `done` is advanced and handed to `on_block` at the start and
    /// after each block.
    pub(crate) fn load_file(
        &self,
        source: &dyn Source,
        entry: &Entry,
        file: &FileSpec,
        folder: &Path,
        done: &mut Progress,
        on_block: &mut dyn FnMut(&Progress) -> Result<(), InstallError>,
    ) -> Result<(), InstallError> {
        on_block(done)?;
        let download = source.open_file(entry, file)?;
        if download.length != file.bytes {
            return Err(InstallError::LengthMismatch {
                path: file.path.clone(),
                expected: file.bytes,
                announced: download.length,
            });
        }
        let target = join_relative(&folder.join(FILES_FOLDER), &file.path);
        // The folder of the file is a real folder in staging and stays where it is while the
        // file is written.
        let parent = target.parent().unwrap_or(folder);
        let _pins = crate::pin::real_folder(&self.layout, parent)
            .map_err(self.io_error("creating", parent))?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(self.io_error("creating", &target))?;
        let found =
            copy_checked(download.reader, &mut output, file, done, on_block).map_err(|error| {
                match error {
                    Copy::Install(error) => error,
                    Copy::Write(error) => self.io_error("writing", &target)(error),
                }
            })?;
        easylabs_ir::flush_file(&output).map_err(self.io_error("flushing", &target))?;
        if found != file.sha256 {
            return Err(InstallError::ChecksumMismatch {
                path: file.path.clone(),
                expected: file.sha256.clone(),
                found,
            });
        }
        Ok(())
    }
}

/// Why a copy stopped.
enum Copy {
    Install(InstallError),
    Write(io::Error),
}

impl From<InstallError> for Copy {
    fn from(error: InstallError) -> Self {
        Self::Install(error)
    }
}

/// Copies `reader` to `output`, never reading more than one byte beyond the listed size,
/// and returns the SHA-256 checksum of what was copied.
fn copy_checked(
    mut reader: Box<dyn Read + Send>,
    output: &mut File,
    file: &FileSpec,
    done: &mut Progress,
    on_block: &mut dyn FnMut(&Progress) -> Result<(), InstallError>,
) -> Result<String, Copy> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut copied: u64 = 0;
    loop {
        let remaining = file.bytes - copied;
        // Ask for one byte more than is left, so that a longer stream shows at once.
        let wanted = usize::try_from(remaining.saturating_add(1))
            .map_or(buffer.len(), |wanted| wanted.min(buffer.len()));
        let count = match reader.read(&mut buffer[..wanted]) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(InstallError::Source(crate::SourceError::Io {
                    what: format!("\"{}\"", file.path),
                    detail: error.to_string(),
                })
                .into());
            }
        };
        if count == 0 {
            break;
        }
        let count_bytes = count as u64;
        if count_bytes > remaining {
            return Err(InstallError::TooLarge {
                path: file.path.clone(),
                expected: file.bytes,
            }
            .into());
        }
        let block = &buffer[..count];
        output.write_all(block).map_err(Copy::Write)?;
        hasher.update(block);
        copied += count_bytes;
        done.file_bytes_done = copied;
        done.bytes_done = done.bytes_done.saturating_add(count_bytes);
        on_block(done)?;
    }
    if copied < file.bytes {
        return Err(InstallError::Truncated {
            path: file.path.clone(),
            expected: file.bytes,
            received: copied,
        }
        .into());
    }
    Ok(format!("{:x}", hasher.finalize()))
}
