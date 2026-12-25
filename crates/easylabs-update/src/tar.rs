//! The package for Linux: a `tar.gz` file with the one folder `EasyLabs`, the same file people
//! load and unpack themselves.
//!
//! A tar file can hold much more than that: links, devices, names of any length, files with
//! holes, notes for later parts. So this reads only the plain kind that `tools/package/package.sh`
//! writes, from its first byte to its last, and refuses everything else. The list of the files
//! comes first, and every file after it is known before a byte of it is written. What an entry
//! says about rights, owners and times counts for nothing.

use crate::{
    InstallError, LIST_FILE, PackageFile, PackageList, Statement, System,
    folder::folders_of,
    package::{FOLDER, MAX_LIST_BYTES, let_it_start, place_of, write_content, wrong},
};
use easylabs_components::CancelSignal;
use flate2::bufread::GzDecoder;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    ops::Range,
    path::Path,
};

/// The size of the pieces of a tar file: a header is one, and a content fills whole ones.
const BLOCK_BYTES: usize = 512;

/// The most bytes behind the first empty header: GNU tar ends its file with two of them and
/// fills it up to a whole record of twenty pieces.
const MAX_END_BYTES: u64 = 20 * BLOCK_BYTES as u64;

/// Where the parts of a header are.
const NAME: Range<usize> = 0..100;
const SIZE: Range<usize> = 124..136;
const CHECKSUM: Range<usize> = 148..156;
const KIND: usize = 156;
const LINK_NAME: Range<usize> = 157..257;
const MAGIC: Range<usize> = 257..265;
/// What GNU tar keeps there for archives of changes and for files with holes.
const MORE: Range<usize> = 345..BLOCK_BYTES;

/// The magic number of GNU tar, and the two kinds of entries that are read.
const GNU: &[u8] = b"ustar  \0";
const PLAIN_FILE: u8 = b'0';
const PLAIN_FOLDER: u8 = b'5';

/// An entry of the archive: a file with its size, or a folder.
struct Entry {
    /// Its path in the folder of the package; empty for that folder itself.
    path: String,
    /// The size of a file; `None` for a folder.
    file: Option<u64>,
}

impl Entry {
    /// Reads the header `block`.
    fn read(block: &[u8; BLOCK_BYTES]) -> io::Result<Self> {
        let sum_of = |bytes: &[u8]| -> u64 { bytes.iter().map(|byte| u64::from(*byte)).sum() };
        // The checksum adds up every byte of the header, its own ones as spaces.
        let own = &block[CHECKSUM];
        let sum = sum_of(block) - sum_of(own) + u64::from(b' ') * own.len() as u64;
        if number(own) != Some(sum) {
            return Err(wrong("the header of a file in it is broken"));
        }
        let name = String::from_utf8_lossy(&block[NAME]);
        let shown = name.trim_end_matches('\0');
        let is_empty = |part: &[u8]| part.iter().all(|byte| *byte == 0);
        let kind = block[KIND];
        if &block[MAGIC] != GNU
            || ![PLAIN_FILE, PLAIN_FOLDER].contains(&kind)
            || !is_empty(&block[LINK_NAME])
            || !is_empty(&block[MORE])
        {
            return Err(wrong(format!("\"{shown}\" is no plain file or folder")));
        }
        let path = shown
            .strip_prefix(FOLDER)
            .ok_or_else(|| wrong(format!("\"{shown}\" does not belong into it")))?;
        let bytes = number(&block[SIZE])
            .ok_or_else(|| wrong(format!("the size of \"{shown}\" is none")))?;
        if kind == PLAIN_FILE {
            return Ok(Self {
                path: path.to_owned(),
                file: Some(bytes),
            });
        }
        // The name of a folder ends with a slash. That of the package is gone with its name.
        let folder = if path.is_empty() {
            Some(path)
        } else {
            path.strip_suffix('/').filter(|folder| !folder.is_empty())
        };
        match folder {
            Some(folder) if bytes == 0 => Ok(Self {
                path: folder.to_owned(),
                file: None,
            }),
            _ => Err(wrong(format!("\"{shown}\" is no plain folder"))),
        }
    }
}

/// The number written into `field`: octal digits, and only zeros or spaces behind them.
fn number(field: &[u8]) -> Option<u64> {
    let is_filling = |byte: &u8| [0, b' '].contains(byte);
    let end = field.iter().position(is_filling).unwrap_or(field.len());
    let (digits, filling) = field.split_at(end);
    let is_number = !digits.is_empty()
        && digits.iter().all(|digit| (b'0'..=b'7').contains(digit))
        && filling.iter().all(is_filling);
    let add = |number: u64, digit: &u8| number * 8 + u64::from(*digit - b'0');
    is_number.then(|| digits.iter().fold(0, add))
}

/// The archive, read from the front to the back.
struct Archive {
    unpacked: GzDecoder<BufReader<File>>,
}

impl Archive {
    /// The next entry; `None` at the end of the archive.
    fn next_entry(&mut self) -> io::Result<Option<Entry>> {
        let mut block = [0; BLOCK_BYTES];
        self.unpacked.read_exact(&mut block)?;
        if block == [0; BLOCK_BYTES] {
            return Ok(None);
        }
        Entry::read(&block).map(Some)
    }

    /// The next `bytes` bytes, or fewer where the archive ends before.
    fn content(&mut self, bytes: u64) -> impl Read {
        self.unpacked.by_ref().take(bytes)
    }

    /// Goes over what fills the last piece of a content of `bytes` bytes, which was read whole.
    fn fill_up(&mut self, bytes: u64) -> io::Result<()> {
        let missing = bytes.next_multiple_of(BLOCK_BYTES as u64) - bytes;
        let mut filling = Vec::new();
        self.content(missing).read_to_end(&mut filling)?;
        if filling.len() as u64 != missing || filling.iter().any(|byte| *byte != 0) {
            return Err(wrong("something stands between two files in it"));
        }
        Ok(())
    }

    /// The list of the files, which comes first: the folder of the package, then the list.
    fn list(&mut self) -> io::Result<Vec<u8>> {
        let no_list = || wrong("it does not begin with the list of its files");
        let folder = self.next_entry()?.ok_or_else(no_list)?;
        if !folder.path.is_empty() || folder.file.is_some() {
            return Err(no_list());
        }
        let list = self.next_entry()?.ok_or_else(no_list)?;
        let bytes = list
            .file
            .filter(|_| list.path == LIST_FILE)
            .ok_or_else(no_list)?;
        if bytes > MAX_LIST_BYTES {
            return Err(wrong("the list of its files is too long"));
        }
        let mut list = Vec::new();
        self.content(bytes).read_to_end(&mut list)?;
        if list.len() as u64 != bytes {
            return Err(wrong("it ends in the list of its files"));
        }
        self.fill_up(bytes)?;
        Ok(list)
    }

    /// Reads to the end: behind the first empty header only zeros are left, and behind the
    /// archive there is nothing.
    fn finish(mut self) -> io::Result<()> {
        let mut rest = Vec::new();
        self.content(MAX_END_BYTES + 1).read_to_end(&mut rest)?;
        let is_end = (BLOCK_BYTES as u64..=MAX_END_BYTES).contains(&(rest.len() as u64));
        if !is_end || rest.iter().any(|byte| *byte != 0) {
            return Err(wrong("it does not end like an archive"));
        }
        // The archive was read to its end, so gzip has compared its checksum.
        let mut file = self.unpacked.into_inner();
        if !file.fill_buf()?.is_empty() {
            return Err(wrong("something stands behind its end"));
        }
        Ok(())
    }
}

/// Unpacks the file `package`, which is the one `statement` was signed for, into the folder
/// `into`, as [`unpack`](crate::unpack) does.
pub(crate) fn unpack(
    package: File,
    statement: &Statement,
    system: &System,
    into: &Path,
    stop: &CancelSignal,
    told: &mut dyn FnMut(u64, u64),
) -> Result<PackageList, InstallError> {
    let mut archive = Archive {
        unpacked: GzDecoder::new(BufReader::new(package)),
    };
    let bytes = archive.list().map_err(InstallError::damaged)?;
    let list = PackageList::of_release(&bytes, statement, system)?;
    fs::create_dir(into).map_err(InstallError::disk)?;
    let total = list.total_bytes();
    let mut done = 0;
    told(done, total);
    let mut write = |file: &PackageFile, content: &mut dyn Read| -> Result<(), InstallError> {
        let path = place_of(into, &file.path);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(InstallError::disk)?;
        }
        write_content(content, file, &path, stop)?;
        if system.is_started(&file.path) {
            let_it_start(&path).map_err(InstallError::disk)?;
        }
        done += file.bytes;
        told(done, total);
        Ok(())
    };
    // What the archive still has to bring.
    let mut files: BTreeMap<&str, &PackageFile> = BTreeMap::new();
    let mut folders: BTreeSet<&str> = BTreeSet::new();
    for file in list.files() {
        if file.path == LIST_FILE {
            write(file, &mut bytes.as_slice())?;
        } else {
            files.insert(&file.path, file);
        }
        folders.extend(folders_of(&file.path));
    }
    while let Some(entry) = archive.next_entry().map_err(InstallError::damaged)? {
        let path = entry.path.as_str();
        let not_listed = || {
            InstallError::damaged(format!(
                "\"{path}\" in it is not what the list of its files names"
            ))
        };
        if let Some(bytes) = entry.file {
            let file = files.remove(path).filter(|file| file.bytes == bytes);
            let file = file.ok_or_else(not_listed)?;
            write(file, &mut archive.content(bytes))?;
            archive.fill_up(bytes).map_err(InstallError::damaged)?;
        } else if !folders.remove(path) {
            return Err(not_listed());
        }
    }
    if let Some(path) = files.keys().next() {
        return Err(InstallError::damaged(format!(
            "\"{path}\" is missing in it"
        )));
    }
    archive.finish().map_err(InstallError::damaged)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_number_is_octal_digits_and_nothing_else() {
        assert_eq!(number(b"0000017\0"), Some(15));
        assert_eq!(number(b"000017\0 "), Some(15));
        assert_eq!(number(b"77777777777\0"), Some((1 << 33) - 1));
        for wrong in [
            b"\0\0\0\0\0\0\0\0",
            b"        ",
            b" 000017\0",
            b"0000018\0",
            b"-000017\0",
            b"00017\x0017",
            b"\x80\0\0\0\0\0\0\x0f",
        ] {
            assert_eq!(number(wrong), None, "{wrong:?}");
        }
    }
}
