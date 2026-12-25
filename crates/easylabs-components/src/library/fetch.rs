//! Loading the files of an entry into its download folder, going on from what an earlier
//! attempt left, and checking each file against its size and checksum.
//!
//! ```text
//! <root>/downloads/<id>/<revision>/
//!   partial/<path>    what came of a file so far
//!   complete/<path>   a file that came whole and has its checksum
//! ```
//!
//! Nothing here is in place yet: the files go into the folder of the entry only after all
//! of them are complete, through the install of [`Components`](crate::Components).

use super::{
    LibraryError,
    net::{HttpResponse, HttpsUrl, Transport, get_following},
};
use crate::{
    Layout, Progress,
    journal::shown,
    layout::{Found, find_below, join_relative, remove_any},
    pin::Pins,
};
use easylabs_ir::{flush_file, flush_file_data};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// The size of the blocks a file is read and written in. Between two blocks the cancel
/// signal is looked at and progress is reported.
const CHUNK_BYTES: usize = 64 * 1024;

/// What is called at the start and after each block of a file.
pub(crate) type OnBlock<'a> = dyn FnMut(&Progress) -> Result<(), LibraryError> + 'a;

/// The error of a step on disk: [`LibraryError::StorageFull`] if the disk is full.
pub(crate) fn disk_error(
    layout: &Layout,
    operation: &'static str,
    path: &Path,
) -> impl Fn(io::Error) -> LibraryError {
    let shown = shown(layout, path);
    move |error| {
        if error.kind() == ErrorKind::StorageFull {
            LibraryError::StorageFull {
                path: shown.clone(),
            }
        } else {
            LibraryError::Io {
                operation,
                path: shown.clone(),
                detail: error.to_string(),
            }
        }
    }
}

/// The download folders of one revision of one entry.
#[derive(Debug, Clone)]
pub(crate) struct Folders {
    /// `downloads/<id>`: every revision of the entry.
    pub(crate) entry: PathBuf,
    /// `downloads/<id>/<revision>`.
    revision: PathBuf,
    /// What came of each file so far.
    pub(crate) partial: PathBuf,
    /// The files that came whole with their checksum.
    pub(crate) complete: PathBuf,
}

impl Folders {
    /// The folders of `revision` of the entry `id`; both names have been checked.
    pub(crate) fn new(layout: &Layout, id: &str, revision: &str) -> Self {
        let entry = layout.downloads().join(id);
        let revision = entry.join(revision);
        Self {
            partial: revision.join("partial"),
            complete: revision.join("complete"),
            entry,
            revision,
        }
    }

    /// Creates the folders, each a real folder and no link, and removes the downloads of
    /// every other revision of the entry.
    pub(crate) fn prepare(&self, layout: &Layout) -> Result<(), LibraryError> {
        for folder in [&self.partial, &self.complete] {
            real_folder(layout, folder)?;
        }
        let others =
            fs::read_dir(&self.entry).map_err(disk_error(layout, "listing", &self.entry))?;
        for other in others {
            let other = other.map_err(disk_error(layout, "listing", &self.entry))?;
            if other.path() != self.revision {
                remove_any(&other.path()).map_err(disk_error(layout, "deleting", &other.path()))?;
            }
        }
        Ok(())
    }

    /// The bytes of the file `path` (of `bytes` bytes) that are already here.
    pub(crate) fn present_bytes(&self, path: &str, bytes: u64) -> u64 {
        match find_below(&self.complete, path) {
            Ok(Found::File(size)) if size == bytes => return bytes,
            _ => {}
        }
        match find_below(&self.partial, path) {
            Ok(Found::File(size)) => size.min(bytes),
            _ => 0,
        }
    }
}

/// Makes `folder`, below the root of `layout`, a real folder: every part on the way that
/// is missing is created, and a part that is a link or a file is refused, so that nothing
/// is ever written outside the root.
pub(crate) fn real_folder(layout: &Layout, folder: &Path) -> Result<Pins, LibraryError> {
    crate::pin::real_folder(layout, folder).map_err(disk_error(layout, "creating", folder))
}

/// One file to load.
#[derive(Debug, Clone)]
pub(crate) struct Wanted {
    /// The checked path below the folder of the entry.
    pub(crate) path: String,
    /// The size in the catalog.
    pub(crate) bytes: u64,
    /// The checksum in the catalog.
    pub(crate) sha256: String,
    /// Where it is loaded from.
    pub(crate) url: HttpsUrl,
}

/// Loads files through a transport, to hosts an entry allows.
pub(crate) struct Fetcher<'a> {
    pub(crate) transport: &'a dyn Transport,
    pub(crate) allowed: &'a [String],
    pub(crate) max_redirects: usize,
    pub(crate) layout: &'a Layout,
}

impl Fetcher<'_> {
    fn disk(&self, operation: &'static str, path: &Path) -> impl Fn(io::Error) -> LibraryError {
        disk_error(self.layout, operation, path)
    }

    /// The real folder above `path`, inside `base`.
    fn parent_folder(&self, path: &Path) -> Result<Pins, LibraryError> {
        match path.parent() {
            Some(parent) => real_folder(self.layout, parent),
            None => Err(disk_error(self.layout, "creating", path)(
                crate::pin::refused(),
            )),
        }
    }

    /// Makes `wanted` a complete, checked file in `folders.complete`, loading what is
    /// missing. `done` is advanced and handed to `on_block` at the start and after each
    /// block.
    pub(crate) fn fetch_file(
        &self,
        folders: &Folders,
        wanted: &Wanted,
        done: &mut Progress,
        on_block: &mut OnBlock<'_>,
    ) -> Result<(), LibraryError> {
        on_block(done)?;
        let complete = join_relative(&folders.complete, &wanted.path);
        match find_below(&folders.complete, &wanted.path)
            .map_err(self.disk("looking at", &complete))?
        {
            Found::File(size) if size == wanted.bytes => {
                advance(done, wanted.bytes);
                return on_block(done);
            }
            Found::Missing => {}
            // Only this program writes here; what does not fit goes.
            _ => remove_any(&complete).map_err(self.disk("deleting", &complete))?,
        }
        let partial = join_relative(&folders.partial, &wanted.path);
        // The folders of the file stay where they are while it is written and moved.
        let _partial = self.parent_folder(&partial)?;
        let mut have = match find_below(&folders.partial, &wanted.path)
            .map_err(self.disk("looking at", &partial))?
        {
            Found::File(size) => size,
            Found::Missing => 0,
            Found::Folder | Found::Other => {
                remove_any(&partial).map_err(self.disk("deleting", &partial))?;
                0
            }
        };
        if have > wanted.bytes {
            fs::remove_file(&partial).map_err(self.disk("deleting", &partial))?;
            have = 0;
        } else if have > 0 && have < wanted.bytes {
            // The rest is loaded behind what counts, and replaces the zeros.
            have =
                without_zeros_at_the_end(&partial, have).map_err(self.disk("reading", &partial))?;
        }
        let mut hasher = Sha256::new();
        if have > 0 {
            hash_prefix(&partial, have, &mut hasher).map_err(self.disk("reading", &partial))?;
            advance(done, have);
            on_block(done)?;
        }
        if have < wanted.bytes {
            let response = get_following(
                self.transport,
                self.allowed,
                wanted.url.clone(),
                (have > 0).then_some(have),
                self.max_redirects,
            )?;
            let start = match self.check_answer(&response, wanted, have) {
                Ok(start) => start,
                Err(error) => {
                    if matches!(response.status, 416) {
                        // The source does not have the part asked for: start anew next time.
                        let _ = fs::remove_file(&partial);
                    }
                    return Err(error);
                }
            };
            if start < have {
                // The source sends the whole file again.
                hasher = Sha256::new();
                done.bytes_done = done.bytes_done.saturating_sub(have);
                done.file_bytes_done = 0;
            }
            self.copy_body(
                response.body,
                &partial,
                start,
                wanted,
                &mut hasher,
                done,
                on_block,
            )?;
        } else if wanted.bytes == 0 {
            // An empty file asks the source for nothing; it comes into being here, as an
            // empty partial file, and is checked like any other.
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&partial)
                .and_then(|file| file.set_len(0).and_then(|()| flush_file(&file)))
                .map_err(self.disk("writing", &partial))?;
        }
        let found = format!("{:x}", hasher.finalize());
        if found != wanted.sha256 {
            fs::remove_file(&partial).map_err(self.disk("deleting", &partial))?;
            return Err(LibraryError::ChecksumMismatch {
                path: wanted.path.clone(),
                expected: wanted.sha256.clone(),
                found,
            });
        }
        let _complete = self.parent_folder(&complete)?;
        crate::layout::move_checked_file(&partial, &complete).map_err(self.disk("moving", &partial))
    }

    /// Checks status and headers against what was asked for and returns the byte the body
    /// starts at: `have` for a part, 0 for the whole file.
    fn check_answer(
        &self,
        response: &HttpResponse,
        wanted: &Wanted,
        have: u64,
    ) -> Result<u64, LibraryError> {
        let path = || wanted.path.clone();
        let announced = |expected: u64| match response.content_length {
            None => Err(LibraryError::LengthMissing { path: path() }),
            Some(announced) if announced != expected => Err(LibraryError::LengthMismatch {
                path: path(),
                expected,
                announced,
            }),
            Some(_) => Ok(()),
        };
        match response.status {
            200 => {
                announced(wanted.bytes)?;
                Ok(0)
            }
            206 if have > 0 => {
                let range = response.content_range.as_deref().unwrap_or_default();
                let (first, last, total) =
                    parse_content_range(range).ok_or_else(|| LibraryError::RangeMismatch {
                        path: path(),
                        detail: "the range it names cannot be read".to_owned(),
                    })?;
                if total != wanted.bytes {
                    return Err(LibraryError::LengthMismatch {
                        path: path(),
                        expected: wanted.bytes,
                        announced: total,
                    });
                }
                if first != have || last.checked_add(1) != Some(wanted.bytes) {
                    return Err(LibraryError::RangeMismatch {
                        path: path(),
                        detail: format!(
                            "bytes {first} to {last} came, bytes {have} to {} were asked for",
                            wanted.bytes - 1
                        ),
                    });
                }
                announced(wanted.bytes - have)?;
                Ok(have)
            }
            206 => Err(LibraryError::RangeMismatch {
                path: path(),
                detail: "a part came, the whole file was asked for".to_owned(),
            }),
            status => Err(LibraryError::Status {
                address: wanted.url.to_string(),
                status,
            }),
        }
    }

    /// Writes the body into `partial` from byte `start` on, never more than the listed
    /// size, adding every byte to `hasher`.
    #[allow(clippy::too_many_arguments)]
    fn copy_body(
        &self,
        mut body: Box<dyn Read + Send>,
        partial: &Path,
        start: u64,
        wanted: &Wanted,
        hasher: &mut Sha256,
        done: &mut Progress,
        on_block: &mut OnBlock<'_>,
    ) -> Result<(), LibraryError> {
        let mut output = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(partial)
            .map_err(self.disk("opening", partial))?;
        output
            .set_len(start)
            .and_then(|()| output.seek(SeekFrom::Start(start)).map(|_| ()))
            .map_err(self.disk("writing", partial))?;
        let mut written = start;
        let mut buffer = vec![0_u8; CHUNK_BYTES];
        let keep = |output: &File| {
            // What came stays for the next attempt; a failure here only costs a resume.
            let _ = flush_file_data(output);
        };
        loop {
            let remaining = wanted.bytes - written;
            // Ask for one byte more than is left, so that a longer body shows at once.
            let room = usize::try_from(remaining.saturating_add(1))
                .map_or(buffer.len(), |room| room.min(buffer.len()));
            let count = match body.read(&mut buffer[..room]) {
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    keep(&output);
                    return Err(LibraryError::Interrupted {
                        path: wanted.path.clone(),
                        received: written,
                        expected: wanted.bytes,
                        detail: error.to_string(),
                    });
                }
            };
            if count == 0 {
                break;
            }
            let count_bytes = count as u64;
            if count_bytes > remaining {
                drop(output);
                fs::remove_file(partial).map_err(self.disk("deleting", partial))?;
                return Err(LibraryError::TooLong {
                    path: wanted.path.clone(),
                    expected: wanted.bytes,
                });
            }
            let block = &buffer[..count];
            output
                .write_all(block)
                .map_err(self.disk("writing", partial))?;
            hasher.update(block);
            written += count_bytes;
            advance(done, count_bytes);
            if let Err(error) = on_block(done) {
                keep(&output);
                return Err(error);
            }
        }
        if written < wanted.bytes {
            keep(&output);
            return Err(LibraryError::Interrupted {
                path: wanted.path.clone(),
                received: written,
                expected: wanted.bytes,
                detail: "the connection ended early".to_owned(),
            });
        }
        flush_file(&output).map_err(self.disk("flushing", partial))
    }
}

/// Adds `bytes` to the progress of the file and of the entry.
fn advance(done: &mut Progress, bytes: u64) {
    done.file_bytes_done = done.file_bytes_done.saturating_add(bytes);
    done.bytes_done = done.bytes_done.saturating_add(bytes);
}

/// How many of the first `length` bytes of the file at `path` are left without the zeros at
/// their end. When the power fails during a load, a file system can keep the new length of a
/// file without what was written last, and reads zeros there. Going on behind them would make
/// the checksum of the whole file wrong; zeros that belong to the file are loaded once more.
fn without_zeros_at_the_end(path: &Path, length: u64) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut end = length;
    while end > 0 {
        let size = usize::try_from(end).map_or(buffer.len(), |end| end.min(buffer.len()));
        let start = end - size as u64;
        let block = &mut buffer[..size];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(block)?;
        if let Some(last) = block.iter().rposition(|byte| *byte != 0) {
            return Ok(start + last as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

/// Adds the first `length` bytes of the file at `path` to `hasher`.
fn hash_prefix(path: &Path, length: u64, hasher: &mut Sha256) -> io::Result<()> {
    let mut reader = File::open(path)?.take(length);
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut read: u64 = 0;
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..count]);
        read += count as u64;
    }
    if read == length {
        Ok(())
    } else {
        Err(io::Error::other("the file changed while it was read"))
    }
}

/// Reads `bytes <first>-<last>/<total>`.
fn parse_content_range(range: &str) -> Option<(u64, u64, u64)> {
    let range = range.trim();
    let (unit, rest) = range.split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (span, total) = rest.trim().split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let number = |text: &str| -> Option<u64> {
        let text = text.trim();
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    };
    let (first, last, total) = (number(first)?, number(last)?, number(total)?);
    (first <= last && last < total).then_some((first, last, total))
}
