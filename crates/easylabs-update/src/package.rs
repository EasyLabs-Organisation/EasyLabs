//! The package of a release: one file with the one folder `EasyLabs`, and in it the list
//! `easylabs-files.json` of every other file with its size and SHA-256 checksum. For Windows
//! it is a ZIP file, for Linux a `tar.gz` file (`tar.rs`). For a Mac it is a disk image with the
//! program `EasyLabs.app`, which only the system can open (`image.rs`).
//!
//! The list has two uses. In a package it says what has to come out of it. In the folder of
//! an installed version it says which files belong to EasyLabs and what they were, so that an
//! update touches those and no others.
//!
//! [`unpack`] takes only a file whose checksum was the signed one while nobody else could
//! change it. Of a ZIP file it reads the plain kind that `tools/package/package.ps1` writes:
//! no encryption, no parts, no 64-bit sizes, every file stored or deflated.

use crate::{
    InstallError, Statement, System, UpdateError, Version, folder::as_it_is, keys::from_hex,
    system::PackageKind, tar,
};
use easylabs_components::CancelSignal;
use easylabs_ir::{
    VerifiedFile, VerifyError, WriteError, WriteLimits, WriteOptions, check_portable_path,
    fingerprint, nothing_at, verify_file, write_atomic, write_atomic_from,
};
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// The name of the list in the folder of the program.
pub const LIST_FILE: &str = "easylabs-files.json";

/// The one folder of a package.
pub(crate) const FOLDER: &str = "EasyLabs/";

/// The folder an update keeps its own files in; no file of a package goes there.
pub(crate) const UPDATE_FOLDER: &str = "easylabs-update";

/// The form of the list this version reads and writes.
const LIST_FORM: u32 = 1;

/// The largest list, the most files, the longest path and the most bytes of a package.
pub(crate) const MAX_LIST_BYTES: u64 = 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_PATH_BYTES: usize = 200;
pub(crate) const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// A file of a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    /// Its path in the folder of the program, written with `/`.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its SHA-256 checksum as 64 lower-case hex digits.
    pub sha256: String,
}

impl PackageFile {
    /// Opens `path`, if this file is there. As long as it is open nobody can change it or put
    /// another one in its place, as far as the system can do that ([`verify_file`]); a program
    /// can be started all the same.
    ///
    /// # Errors
    ///
    /// [`InstallError::OtherFile`] if another file is there, and [`InstallError::Disk`] if none
    /// can be read.
    pub(crate) fn open_at(&self, path: &Path) -> Result<VerifiedFile, InstallError> {
        verify_file(path, &self.sha256, Some(self.bytes), self.bytes).map_err(|error| match error {
            VerifyError::Io { .. } => InstallError::disk(error),
            _ => InstallError::OtherFile,
        })
    }
}

/// The files of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageList {
    version: Version,
    system: String,
    files: Vec<PackageFile>,
}

/// The list as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(rename = "schema_version")]
    _form: u32,
    version: String,
    system: String,
    files: Vec<PackageFile>,
}

/// The one line of a list every form has.
#[derive(Deserialize)]
struct Form {
    schema_version: u32,
}

/// The form of `path` under which two paths are one file on Windows.
pub(crate) fn key(path: &str) -> String {
    path.to_ascii_lowercase()
}

impl PackageList {
    /// Reads the bytes of a list.
    ///
    /// # Errors
    ///
    /// [`InstallError::NewerForm`] for a list of a later form, and [`InstallError::Damaged`]
    /// for one that is none: every path stays in the folder and is there once, and the three
    /// programs of its system are among them, if this version knows that system.
    pub fn parse(bytes: &[u8]) -> Result<Self, InstallError> {
        let list = Self::of_any_system(bytes)?;
        list.check_programs()?;
        Ok(list)
    }

    /// Reads the bytes of the list in the package for `system` that `statement` was signed for.
    ///
    /// # Errors
    ///
    /// Those of [`PackageList::parse`], and [`InstallError::OtherRelease`] for the list of another
    /// version or system.
    pub(crate) fn of_release(
        bytes: &[u8],
        statement: &Statement,
        system: &System,
    ) -> Result<Self, InstallError> {
        let list = Self::of_any_system(bytes)?;
        // Another system names its programs in its own way, so its list is not asked for ours.
        if list.system != system.name() {
            return Err(InstallError::OtherRelease);
        }
        list.check_programs()?;
        if *list.version() != statement.version {
            return Err(InstallError::OtherRelease);
        }
        Ok(list)
    }

    /// Reads the bytes of a list, whichever programs it names.
    fn of_any_system(bytes: &[u8]) -> Result<Self, InstallError> {
        let form: Form = serde_json::from_slice(bytes).map_err(InstallError::damaged)?;
        if form.schema_version != LIST_FORM {
            return Err(InstallError::NewerForm);
        }
        let written: Written = serde_json::from_slice(bytes).map_err(InstallError::damaged)?;
        let version = Version::parse(&written.version).map_err(InstallError::damaged)?;
        let system = System::named(&written.system);
        let mut files = written.files;
        check_files(&files, system.as_ref()).map_err(InstallError::damaged)?;
        // The list cannot name its own checksum; it is a file of the package all the same.
        files.push(PackageFile {
            path: system
                .map_or(LIST_FILE, |system| system.list_file())
                .to_owned(),
            bytes: bytes.len() as u64,
            sha256: fingerprint(bytes),
        });
        Ok(Self {
            version,
            system: written.system,
            files,
        })
    }

    /// Whether the three programs of its system are among the files, but for one the list cannot
    /// name. Another system names its programs in its own way, and its package is refused by its
    /// name.
    fn check_programs(&self) -> Result<(), InstallError> {
        let Some(system) = System::named(&self.system) else {
            return Ok(());
        };
        for program in system.programs() {
            if !system.is_sealed(program) && self.file(program).is_none() {
                return Err(InstallError::damaged(format!("{program} is missing")));
            }
        }
        Ok(())
    }

    /// The list in `folder`, where the files of a package lie as they are; `None` if there is
    /// none. In the one folder of a Mac it has another place ([`System::list_file`]).
    ///
    /// # Errors
    ///
    /// Those of [`PackageList::parse`], and [`InstallError::Disk`] if it cannot be read.
    pub fn of_folder(folder: &Path) -> Result<Option<Self>, InstallError> {
        Self::at(&folder.join(LIST_FILE))
    }

    /// The list `path`; `None` if there is none.
    ///
    /// # Errors
    ///
    /// Those of [`PackageList::of_folder`].
    pub(crate) fn at(path: &Path) -> Result<Option<Self>, InstallError> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if nothing_at(path, &error) => return Ok(None),
            Err(error) => return Err(InstallError::disk(error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_LIST_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(InstallError::disk)?;
        if bytes.len() as u64 > MAX_LIST_BYTES {
            return Err(InstallError::damaged("the list of its files is too long"));
        }
        Self::parse(&bytes).map(Some)
    }

    /// The version of the package.
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The system the package is for, by its name ([`System::name`]).
    pub fn system(&self) -> &str {
        &self.system
    }

    /// Every file of the package, the list itself at the end.
    pub fn files(&self) -> &[PackageFile] {
        &self.files
    }

    /// The file of the package with the path `path`, or one that is the same on Windows.
    pub(crate) fn file(&self, path: &str) -> Option<&PackageFile> {
        let wanted = key(path);
        self.files.iter().find(|file| key(&file.path) == wanted)
    }

    /// Opens the program `program` in `folder`, if it is that of the package
    /// ([`PackageFile::open_at`]). For one the list cannot name the signature over the whole
    /// program answers, which was checked before.
    pub(crate) fn open_program(
        &self,
        folder: &Path,
        program: &str,
    ) -> Result<VerifiedFile, InstallError> {
        let path = folder.join(program);
        let is_sealed = System::named(&self.system).is_some_and(|system| system.is_sealed(program));
        match self.file(program) {
            Some(file) => file.open_at(&path),
            None if is_sealed => as_it_is(&path).map_err(InstallError::disk),
            None => Err(InstallError::OtherFile),
        }
    }

    /// The bytes of all files together.
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }
}

/// What is wrong with the files of a list for `system`, if anything.
fn check_files(files: &[PackageFile], system: Option<&System>) -> Result<(), String> {
    if files.len() > MAX_FILES {
        return Err(format!("it lists more than {MAX_FILES} files"));
    }
    // Itself, and what a list for this system cannot name.
    let own = system.map_or(LIST_FILE, System::list_file);
    let sealed = system.map_or(&[][..], System::sealed);
    let unnamed: Vec<String> = sealed.iter().chain([&own]).map(|path| key(path)).collect();
    let mut keys = BTreeSet::new();
    let mut total = 0_u64;
    for file in files {
        let path = &file.path;
        check_portable_path(path, MAX_PATH_BYTES)
            .map_err(|fault| format!("the path \"{path}\" is refused: {fault}"))?;
        let key = key(path);
        if unnamed.contains(&key) || key.split('/').next() == Some(UPDATE_FOLDER) {
            return Err(format!("\"{path}\" is no file of a package"));
        }
        if from_hex::<32>(&file.sha256).is_none() {
            return Err(format!("the checksum of \"{path}\" is none"));
        }
        total = total.saturating_add(file.bytes);
        if !keys.insert(key) {
            return Err(format!("\"{path}\" is there twice"));
        }
    }
    if total > MAX_UNPACKED_BYTES {
        return Err("its files are too large".to_owned());
    }
    // A name cannot be a file and the folder of another one.
    for path in &keys {
        let mut above = path.as_str();
        while let Some((folder, _)) = above.rsplit_once('/') {
            if keys.contains(folder) {
                return Err(format!("\"{folder}\" is a file and a folder"));
            }
            above = folder;
        }
    }
    Ok(())
}

/// Unpacks `package`, which `statement` was signed for, into the folder `into`, which must
/// not exist yet, and returns the list of its files. Each file is on the disk before the
/// next one begins, and has the size and the checksum of the list. A disk image is none of the
/// packages this can open.
///
/// `told` gets the bytes unpacked so far and those of the whole package.
///
/// # Errors
///
/// [`InstallError::OtherFile`] if `package` is not the file `statement` names, by its size and
/// its checksum, [`InstallError::OtherRelease`] if the list names another version or system than
/// `statement`, [`InstallError::NewerForm`] and [`InstallError::Damaged`] for a package that
/// cannot be used, [`InstallError::Disk`], and [`UpdateError::Cancelled`] after `stop`.
/// Whatever was unpacked by then stays in `into`; the caller removes it.
pub fn unpack(
    package: VerifiedFile,
    statement: &Statement,
    system: &System,
    into: &Path,
    stop: &CancelSignal,
    told: &mut dyn FnMut(u64, u64),
) -> Result<PackageList, InstallError> {
    if package.size() != statement.bytes || package.sha256() != statement.sha256 {
        return Err(InstallError::OtherFile);
    }
    let mut zip = package.into_file();
    match system.package() {
        PackageKind::Zip => {}
        PackageKind::TarGz => return tar::unpack(zip, statement, system, into, stop, told),
        PackageKind::Image => {
            return Err(InstallError::damaged("only a Mac can open a disk image"));
        }
    }
    let mut entries = entries(&mut zip, statement.bytes).map_err(InstallError::damaged)?;
    let own = entries
        .remove(LIST_FILE)
        .ok_or_else(|| InstallError::damaged("it has no list of its files"))?;
    let mut bytes = Vec::new();
    own.open(&mut zip)
        .and_then(|content| content.take(MAX_LIST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(InstallError::damaged)?;
    if bytes.len() as u64 > MAX_LIST_BYTES {
        return Err(InstallError::damaged("the list of its files is too long"));
    }
    let list = PackageList::of_release(&bytes, statement, system)?;
    let listed = list.files().len() - 1;
    if entries.len() != listed {
        return Err(InstallError::damaged(format!(
            "it holds {} files, its list names {listed}",
            entries.len()
        )));
    }
    fs::create_dir(into).map_err(InstallError::disk)?;
    let total = list.total_bytes();
    let mut done = 0;
    told(done, total);
    for file in list.files() {
        let path = place_of(into, &file.path);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(InstallError::disk)?;
        }
        if file.path == LIST_FILE {
            let keep = WriteOptions { overwrite: false };
            write_atomic(&path, &bytes, keep).map_err(InstallError::disk)?;
        } else {
            let entry = entries.get(&file.path).ok_or_else(|| {
                InstallError::damaged(format!("\"{}\" is missing in it", file.path))
            })?;
            write_file(entry, &mut zip, file, &path, stop)?;
            if system.is_started(&file.path) {
                let_it_start(&path).map_err(InstallError::disk)?;
            }
        }
        done += file.bytes;
        told(done, total);
    }
    Ok(list)
}

/// The place of the file `path`, a checked path written with `/`, in `folder`.
pub(crate) fn place_of(folder: &Path, path: &str) -> PathBuf {
    let mut place = folder.to_path_buf();
    place.extend(path.split('/'));
    place
}

/// Gives the file of a program the right to be started, which a file needs on Unix.
#[cfg(unix)]
pub(crate) fn let_it_start(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// A file needs no right to be started here.
#[cfg(not(unix))]
pub(crate) fn let_it_start(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Unpacks `entry` to `path` and checks that it is `file`.
fn write_file(
    entry: &Entry,
    zip: &mut File,
    file: &PackageFile,
    path: &Path,
    stop: &CancelSignal,
) -> Result<(), InstallError> {
    let content = entry.open(zip).map_err(InstallError::damaged)?;
    write_content(content, file, path, stop)
}

/// Writes `content` to `path` and checks that it is `file`.
pub(crate) fn write_content(
    content: impl Read,
    file: &PackageFile,
    path: &Path,
    stop: &CancelSignal,
) -> Result<(), InstallError> {
    let mut hashing = Hashing {
        content,
        hasher: Sha256::new(),
        stop,
    };
    let limits = WriteLimits::new(file.bytes);
    let keep = WriteOptions { overwrite: false };
    let written = write_atomic_from(path, &mut hashing, keep, &limits);
    if stop.is_cancelled() {
        return Err(UpdateError::Cancelled.into());
    }
    match written {
        Ok(written) => {
            let sha256 = format!("{:x}", hashing.hasher.finalize());
            if written.bytes == file.bytes && sha256 == file.sha256 {
                return Ok(());
            }
            let path = &file.path;
            Err(InstallError::damaged(format!(
                "\"{path}\" is not the file its list names"
            )))
        }
        // More than the list says, or bytes that do not unpack: the package. Else the disk.
        Err(
            error @ WriteError::Io {
                kind:
                    ErrorKind::FileTooLarge
                    | ErrorKind::InvalidInput
                    | ErrorKind::InvalidData
                    | ErrorKind::UnexpectedEof,
                ..
            },
        ) => Err(InstallError::damaged(error)),
        Err(error) => Err(InstallError::disk(error)),
    }
}

/// Hands on `content`, adds it to a checksum, and ends once it is not wanted any more.
struct Hashing<'a, R> {
    content: R,
    hasher: Sha256,
    stop: &'a CancelSignal,
}

impl<R: Read> Read for Hashing<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.stop.is_cancelled() {
            return Err(io::Error::other("it was stopped"));
        }
        let count = self.content.read(buffer)?;
        self.hasher.update(&buffer[..count]);
        Ok(count)
    }
}

// --- The ZIP file --------------------------------------------------------------------------

/// The lengths of the three records without their names, and the marks they begin with.
const END_BYTES: usize = 22;
const CENTRAL_BYTES: usize = 46;
const LOCAL_BYTES: usize = 30;
const END_MARK: &[u8] = b"PK\x05\x06";
const CENTRAL_MARK: &[u8] = b"PK\x01\x02";
const LOCAL_MARK: &[u8] = b"PK\x03\x04";

/// The flag of an encrypted file, and the two methods that are read.
const ENCRYPTED: u16 = 1;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// A file in the ZIP file.
struct Entry {
    /// Its name as it stands there, with the folder.
    name: Vec<u8>,
    method: u16,
    packed: u64,
    /// Where its own record begins.
    start: u64,
}

/// The number of two bytes at `at` in `record`.
fn short(record: &[u8], at: usize) -> io::Result<u16> {
    let bytes = record.get(at..at + 2).ok_or_else(cut_short)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// The number of four bytes at `at` in `record`.
fn long(record: &[u8], at: usize) -> io::Result<u64> {
    let bytes = record.get(at..at + 4).ok_or_else(cut_short)?;
    let number = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    Ok(u64::from(number))
}

fn cut_short() -> io::Error {
    wrong("the ZIP file ends too early")
}

pub(crate) fn wrong(why: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why.into())
}

/// The files of the ZIP file `zip` of `size` bytes, by their path in the folder of the
/// package.
fn entries(zip: &mut File, size: u64) -> io::Result<BTreeMap<String, Entry>> {
    // The last record has no text behind it: the script writes none.
    let at = size.checked_sub(END_BYTES as u64).ok_or_else(cut_short)?;
    let end = read_at(zip, at, END_BYTES)?;
    if !end.starts_with(END_MARK) {
        return Err(wrong("it does not end like a ZIP file"));
    }
    let count = short(&end, 10)?;
    let (length, start) = (long(&end, 12)?, long(&end, 16)?);
    let in_parts = short(&end, 4)? != 0 || short(&end, 6)? != 0 || short(&end, 8)? != count;
    if in_parts || short(&end, 20)? != 0 || start.checked_add(length) != Some(at) {
        return Err(wrong("its directory is not where the file says"));
    }
    let length = usize::try_from(length).map_err(|_| cut_short())?;
    if usize::from(count) > MAX_FILES + 1 || length > MAX_LIST_BYTES as usize {
        return Err(wrong("it holds too many files"));
    }
    let directory = read_at(zip, start, length)?;
    let mut rest = directory.as_slice();
    let mut found = BTreeMap::new();
    for _ in 0..count {
        if !rest.starts_with(CENTRAL_MARK) {
            return Err(wrong("its directory is broken"));
        }
        let (flags, method) = (short(rest, 8)?, short(rest, 10)?);
        let packed = long(rest, 20)?;
        let name_bytes = usize::from(short(rest, 28)?);
        let more = usize::from(short(rest, 30)?) + usize::from(short(rest, 32)?);
        let entry_start = long(rest, 42)?;
        let name = rest
            .get(CENTRAL_BYTES..CENTRAL_BYTES + name_bytes)
            .ok_or_else(cut_short)?;
        let shown = String::from_utf8_lossy(name).into_owned();
        if flags & ENCRYPTED != 0 || ![STORED, DEFLATED].contains(&method) {
            return Err(wrong(format!("\"{shown}\" is packed in an unknown way")));
        }
        let path = shown
            .strip_prefix(FOLDER)
            .filter(|path| check_portable_path(path, MAX_PATH_BYTES).is_ok())
            .ok_or_else(|| wrong(format!("\"{shown}\" does not belong into it")))?;
        let entry = Entry {
            name: name.to_vec(),
            method,
            packed,
            start: entry_start,
        };
        if found.insert(path.to_owned(), entry).is_some() {
            return Err(wrong(format!("\"{shown}\" is there twice")));
        }
        rest = rest
            .get(CENTRAL_BYTES + name_bytes + more..)
            .ok_or_else(cut_short)?;
    }
    if !rest.is_empty() {
        return Err(wrong("its directory holds more than it says"));
    }
    Ok(found)
}

/// Exactly `count` bytes of `zip` from `at` on.
fn read_at(zip: &mut File, at: u64, count: usize) -> io::Result<Vec<u8>> {
    zip.seek(SeekFrom::Start(at))?;
    let mut bytes = vec![0; count];
    zip.read_exact(&mut bytes)?;
    Ok(bytes)
}

impl Entry {
    /// The content of this file of `zip`, unpacked as it is read.
    fn open<'z>(&self, zip: &'z mut File) -> io::Result<Box<dyn Read + 'z>> {
        let record = read_at(zip, self.start, LOCAL_BYTES)?;
        let (name_bytes, more) = (short(&record, 26)?, short(&record, 28)?);
        if !record.starts_with(LOCAL_MARK) || usize::from(name_bytes) != self.name.len() {
            return Err(wrong("a file is not where its directory says"));
        }
        let mut name = vec![0; self.name.len()];
        zip.read_exact(&mut name)?;
        if name != self.name || short(&record, 8)? != self.method {
            return Err(wrong("a file is not the one its directory names"));
        }
        zip.seek(SeekFrom::Current(i64::from(more)))?;
        let packed = zip.take(self.packed);
        Ok(if self.method == STORED {
            Box::new(packed)
        } else {
            Box::new(DeflateDecoder::new(packed))
        })
    }
}
