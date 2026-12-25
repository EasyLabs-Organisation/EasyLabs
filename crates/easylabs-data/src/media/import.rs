//! Taking a folder of pictures, sounds or videos into the project as a media dataset.

use crate::{
    DataError, DataLimits, LeftOver,
    dataset::{self, DATA_FOLDER, check_name, is_link, manifest_file, resolve},
    media::{
        manifest::{
            MEDIA_SCHEMA_VERSION, ManifestKind, MediaFile, MediaManifest, MediaTraining, media_file,
        },
        names::{NameFault, check_label, check_media_name, printable},
        skip::MediaSkip,
        sniff::{HEAD_BYTES, Head, MediaFormat, PhotoDetails, Sniffed, sniff},
    },
    progress::{ProgressFn, Reporter, Stage},
    publish::{HashingWriter, NewFiles},
    unfinished,
};
use easylabs_ir::file_name_key;
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

/// Where the labels of the files come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaLabels {
    /// The files have no label.
    None,
    /// The label of a file is the name of the first folder below the source folder it lies
    /// in, as `cats` for `cats/001.png`. Files directly in the source folder have none.
    FirstFolder,
}

/// What to take in as a media dataset.
#[derive(Debug, Clone, Copy)]
pub struct MediaImportRequest<'a> {
    /// The folder to take in, anywhere on the machine. It is read, never changed.
    pub source: &'a Path,
    /// The project folder.
    pub project: &'a Path,
    /// The name of the new dataset; an identifier.
    pub name: &'a str,
    /// Where the labels come from.
    pub labels: MediaLabels,
}

/// A file or folder of the source that was not taken, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedFile {
    /// Its name below the source folder, with every control or deceptive character written
    /// as `<U+XXXX>`.
    pub name: String,
    /// Why it was not taken.
    pub reason: MediaSkip,
}

/// A file that was taken in whose extension does not fit its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionMismatch {
    /// Its name within the dataset.
    pub name: String,
    /// Its format, as its content shows: the format it was taken in as.
    pub format: MediaFormat,
}

/// How many pictures carry details about how they were made (see [`PhotoDetails`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetailsCount {
    /// Pictures with such details.
    pub found: u64,
    /// Pictures in which none of the known details were found.
    pub none_found: u64,
    /// Pictures that could not be checked without decoding them.
    pub not_checked: u64,
}

impl DetailsCount {
    pub(crate) fn add(&mut self, details: Option<PhotoDetails>) {
        match details {
            Some(PhotoDetails::Found) => self.found += 1,
            Some(PhotoDetails::NoneFound) => self.none_found += 1,
            Some(PhotoDetails::NotChecked) => self.not_checked += 1,
            None => {}
        }
    }
}

/// What a media import made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaImportReport {
    /// The manifest of the new dataset, as written.
    pub manifest: MediaManifest,
    /// The path of the manifest inside the project folder, `data/<name>.json`.
    pub manifest_file: String,
    /// The number of files taken in.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
    /// Files and folders that were not taken, with the reason, at most `limits.max_listed`.
    pub skipped: Vec<SkippedFile>,
    /// How many were not taken, all of them.
    pub skipped_count: u64,
    /// Files taken in whose extension does not fit their content, at most
    /// `limits.max_listed`.
    pub mismatched: Vec<ExtensionMismatch>,
    /// How many such files there are, all of them.
    pub mismatched_count: u64,
    /// How many pictures carry details about where and with which device they were made.
    pub photo_details: DetailsCount,
    /// Files without a label when labels were asked for.
    pub unlabeled: u64,
    /// Temporary files that could not be removed once the files had their names; see
    /// [`ImportReport::left_over`](crate::ImportReport::left_over). Usually empty.
    pub left_over: Vec<LeftOver>,
}

/// Takes the folder `request.source` into the project as the media dataset `request.name`.
///
/// The folder and its subfolders, at most `limits.media.max_depth` deep, are looked at in
/// the order of their names. A file is taken in if its content is a picture, a sound or a
/// video of a known format ([`MediaFormat`]): the format is told from its first bytes, never
/// from its name, and a name whose extension does not fit is reported in `mismatched`.
/// Everything else is skipped and named in the report with its reason ([`MediaSkip`]):
/// links, junctions and other redirections, which are never followed; names that break the
/// rules of names (no `..`, no device name, no data stream, no control or deceptive
/// character, nothing that differs only in case from a file taken before); files too large,
/// too deep, empty, damaged, programs and anything unknown. Nothing outside the source folder
/// is read, nothing outside `data` of the project is written.
///
/// Each file is copied to `data/<name>/<number>.<extension>` and the manifest
/// `data/<name>.json` written last with the size and SHA-256 checksum of every copy. Nothing
/// of the source is changed or left out of a copy: a photo keeps its EXIF block, and the
/// report counts the pictures that carry one. The manifest holds no folder of the machine,
/// no user name and no time of a file.
///
/// A source that holds more than `limits.media.max_files` media files, more than
/// `limits.media.max_total_bytes` together, or more than `limits.media.max_source_entries`
/// entries is refused as a whole before anything is written. Like a text import, the
/// import writes its journal `data/.<name>.journal` first, which names every file before it
/// is created; it replaces nothing; after an error or a cancel through `progress` nothing of
/// it is left; and if the program is ended on the way, what is left is listed as unfinished
/// and removed by [`remove_unfinished`](crate::remove_unfinished), never used as a dataset.
pub fn import_media(
    request: &MediaImportRequest<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<MediaImportReport, DataError> {
    limits.check()?;
    let MediaImportRequest {
        source,
        project,
        name,
        labels,
    } = *request;
    check_name(name, limits)?;
    let (root, folder_shown) = source_folder(source)?;
    unfinished::refuse_taken(project, name, limits)?;

    let mut walk = Walk {
        limits,
        labels,
        root: &root,
        folder_shown: &folder_shown,
        seen: 0,
        files: Vec::new(),
        taken: BTreeMap::new(),
        skipped: Listed::new(limits.max_listed),
        head: Vec::with_capacity(HEAD_BYTES),
    };
    walk.collect(progress)?;
    let Walk {
        files: mut candidates,
        mut skipped,
        mut head,
        ..
    } = walk;
    if candidates.is_empty() {
        return Err(DataError::NoMedia {
            folder: folder_shown,
            skipped: skipped.count,
        });
    }
    let planned = candidates.iter().fold(0_u64, |total, candidate| {
        total.saturating_add(candidate.size)
    });
    if planned > limits.media.max_total_bytes {
        return Err(DataError::MediaTooLarge {
            folder: folder_shown,
            limit: limits.media.max_total_bytes,
        });
    }
    candidates.sort_by(|one, other| one.name.cmp(&other.name));

    let (data_folder, made) = dataset::ensure_project_folder(project, DATA_FOLDER, limits)?;
    let mut created = NewFiles::begin(project, name, made.then_some(data_folder), limits)?;
    // A temporary file that stays is named with the error of a step that fails.
    let step = (|| -> Result<MediaImportReport, DataError> {
        created.holds_media()?;
        let dataset_folder = format!("{DATA_FOLDER}/{name}");
        created.create_folder(&resolve(project, &dataset_folder, limits)?, &dataset_folder)?;

        let mut reporter = Reporter::new(progress, Stage::Copying, planned);
        reporter.report(0)?;
        let mut copy = Copy {
            limits,
            project,
            name,
            root: &root,
            files: Vec::new(),
            total: 0,
            done: 0,
            mismatched: Listed::new(limits.max_listed),
            details: DetailsCount::default(),
            unlabeled: 0,
        };
        for candidate in &candidates {
            if let Err(reason) = copy.one(candidate, &mut head, &mut created, &mut reporter)? {
                skipped.add(candidate.name.clone(), reason);
            }
        }
        reporter.report(planned)?;
        let Copy {
            files,
            total,
            mismatched,
            details,
            unlabeled,
            ..
        } = copy;
        if files.is_empty() {
            return Err(DataError::NoMedia {
                folder: folder_shown,
                skipped: skipped.count,
            });
        }
        let manifest = MediaManifest {
            schema_version: MEDIA_SCHEMA_VERSION,
            kind: ManifestKind::Media,
            name: name.to_owned(),
            training: MediaTraining::NotPossibleYet,
            files,
        };
        let manifest_shown = manifest_file(name);
        manifest.check_size(limits)?;
        manifest
            .check(name, limits)
            .map_err(|reason| DataError::MediaManifest {
                file: manifest_shown.clone(),
                reason,
            })?;
        let bytes = manifest.to_json()?;
        created.write_small(
            &resolve(project, &manifest_shown, limits)?,
            &bytes,
            &manifest_shown,
        )?;
        Ok(MediaImportReport {
            files: manifest.files.len() as u64,
            manifest,
            manifest_file: manifest_shown,
            bytes: total,
            skipped: skipped.items,
            skipped_count: skipped.count,
            mismatched: mismatched.items,
            mismatched_count: mismatched.count,
            photo_details: details,
            unlabeled: if labels == MediaLabels::None {
                0
            } else {
                unlabeled
            },
            left_over: Vec::new(),
        })
    })();
    match step {
        Ok(mut report) => {
            report.left_over = created.keep()?;
            Ok(report)
        }
        Err(error) => Err(error.leaving(created.abandon())),
    }
}

/// The source folder `source`, resolved, and how messages name it. A link is
/// [`DataError::LinkedFolder`], anything else that is no folder [`DataError::NotAFolder`].
pub(super) fn source_folder(source: &Path) -> Result<(PathBuf, String), DataError> {
    let shown = outside_name(source);
    let found = source
        .symlink_metadata()
        .map_err(|error| DataError::io_at(&shown, "reading its metadata", &error))?;
    if is_link(&found) {
        return Err(DataError::LinkedFolder { folder: shown });
    }
    if !found.is_dir() {
        return Err(DataError::NotAFolder { path: shown });
    }
    let root = fs::canonicalize(source)
        .map_err(|error| DataError::io_at(&shown, "resolving the folder", &error))?;
    Ok((root, shown))
}

/// How messages name `path`, a folder outside the project: by its last name only, so that
/// no message shows the folders of the machine above it.
fn outside_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "the source folder".to_owned(),
        |name| printable(&name.to_string_lossy()),
    )
}

/// The first items of a list, at most `max`, and how many there were.
struct Listed<T> {
    items: Vec<T>,
    count: u64,
    max: usize,
}

impl<T> Listed<T> {
    fn new(max: usize) -> Self {
        Self {
            items: Vec::new(),
            count: 0,
            max,
        }
    }

    fn push(&mut self, item: T) {
        self.count += 1;
        if self.items.len() < self.max {
            self.items.push(item);
        }
    }
}

impl Listed<SkippedFile> {
    fn add(&mut self, name: String, reason: MediaSkip) {
        self.push(SkippedFile { name, reason });
    }
}

/// What tells a file apart from another one that took its place: on Unix its device and
/// inode, which an open file can be compared with. Windows opens no link at all
/// ([`open_source`]), so there it holds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    #[cfg(unix)]
    device_and_inode: (u64, u64),
}

/// The identity of the file `metadata` describes.
fn identity(metadata: &Metadata) -> Identity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Identity {
            device_and_inode: (metadata.dev(), metadata.ino()),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        Identity {}
    }
}

/// Whether `opened`, the metadata of an open file, is the file `identity` names.
fn same_file(opened: &Metadata, identity: Identity) -> bool {
    self::identity(opened) == identity
}

/// A media file found in the source.
struct Candidate {
    /// Its name below the source folder, with `/`.
    name: String,
    /// Its path.
    path: PathBuf,
    /// Its label.
    label: Option<String>,
    /// Its size when it was looked at.
    size: u64,
    /// What its head showed.
    head: Head,
    /// Which file it was.
    identity: Identity,
}

/// `FILE_FLAG_OPEN_REPARSE_POINT`: open a link or other reparse point itself instead of
/// what it points to.
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_SHARE_READ`: others may read the file while it is open, not change it.
#[cfg(windows)]
const SHARE_READ: u32 = 1;

/// Opens the file at `path` of the source for reading, never through a link: `Ok(None)` if
/// what is there now is no regular file, is not the file `identity` names, or lies outside
/// the source folder `root`. On Windows no other program can change the file while it is
/// open.
fn open_source(path: &Path, identity: Identity, root: &Path) -> std::io::Result<Option<File>> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .share_mode(SHARE_READ)
            .open(path)?
    };
    #[cfg(not(windows))]
    let file = File::open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || is_link(&opened) || !same_file(&opened, identity) {
        return Ok(None);
    }
    // A folder on the way that was swapped for a link since it was looked at leads
    // somewhere else.
    if !fs::canonicalize(path)?.starts_with(root) {
        return Ok(None);
    }
    Ok(Some(file))
}

/// Reads the first [`HEAD_BYTES`] of `file` into `head`.
fn read_head(file: &mut File, head: &mut Vec<u8>) -> std::io::Result<()> {
    head.clear();
    file.by_ref().take(HEAD_BYTES as u64).read_to_end(head)?;
    Ok(())
}

/// The walk through the source folder.
struct Walk<'a> {
    limits: &'a DataLimits,
    labels: MediaLabels,
    root: &'a Path,
    folder_shown: &'a str,
    /// The entries looked at so far.
    seen: usize,
    /// The media files found.
    files: Vec<Candidate>,
    /// The names taken, by their key without case.
    taken: BTreeMap<String, String>,
    skipped: Listed<SkippedFile>,
    /// A buffer for the head of a file.
    head: Vec<u8>,
}

impl Walk<'_> {
    /// Looks at the source folder and its subfolders, folder by folder, in the order of
    /// their names.
    fn collect(&mut self, progress: &mut ProgressFn<'_>) -> Result<(), DataError> {
        let media = &self.limits.media;
        let most = media.max_source_entries;
        let mut reporter = Reporter::new(progress, Stage::Collecting, most as u64);
        reporter.report(0)?;
        let mut folders = VecDeque::from([(self.root.to_path_buf(), String::new(), 0_usize)]);
        while let Some((folder, prefix, depth)) = folders.pop_front() {
            let shown = if prefix.is_empty() {
                self.folder_shown.to_owned()
            } else {
                printable(&prefix)
            };
            let mut entries: Vec<(OsString, PathBuf)> = Vec::new();
            let listed = fs::read_dir(&folder).and_then(|listing| {
                for entry in listing {
                    let entry = entry?;
                    self.seen += 1;
                    if self.seen > most {
                        return Ok(false);
                    }
                    entries.push((entry.file_name(), entry.path()));
                }
                Ok(true)
            });
            match listed {
                Ok(true) => {}
                Ok(false) => {
                    return Err(DataError::TooManySourceEntries {
                        folder: self.folder_shown.to_owned(),
                        limit: most,
                    });
                }
                // The chosen folder itself has to be readable; a subfolder that is not is
                // skipped and named, like a file that cannot be read.
                Err(error) if prefix.is_empty() => {
                    return Err(DataError::io_at(&shown, "listing the folder", &error));
                }
                Err(error) => {
                    self.skipped.add(
                        shown,
                        MediaSkip::Unreadable {
                            detail: error.to_string(),
                        },
                    );
                    continue;
                }
            }
            entries.sort();
            for (raw, path) in entries {
                let joined = |part: &str| {
                    if prefix.is_empty() {
                        part.to_owned()
                    } else {
                        format!("{prefix}/{part}")
                    }
                };
                let Some(part) = raw.to_str() else {
                    self.skipped.add(
                        joined(&printable(&raw.to_string_lossy())),
                        MediaSkip::NameNotUnicode,
                    );
                    continue;
                };
                let name = joined(part);
                self.look_at(name, &path, depth, &mut folders)?;
            }
            reporter.report(self.seen as u64)?;
        }
        Ok(())
    }

    /// Looks at the entry `name` at `path`, `depth` folders below the source folder: a
    /// folder is queued in `folders`, a media file is taken, anything else is skipped with
    /// its reason. More media files than the limit is [`DataError::TooManyMediaFiles`].
    fn look_at(
        &mut self,
        name: String,
        path: &Path,
        depth: usize,
        folders: &mut VecDeque<(PathBuf, String, usize)>,
    ) -> Result<(), DataError> {
        match self.examine(&name, path, depth) {
            Found::Skip(reason) => self.skipped.add(printable(&name), reason),
            Found::Folder => folders.push_back((path.to_path_buf(), name, depth + 1)),
            Found::Media(candidate) => {
                if self.files.len() >= self.limits.media.max_files {
                    return Err(DataError::TooManyMediaFiles {
                        folder: self.folder_shown.to_owned(),
                        limit: self.limits.media.max_files,
                    });
                }
                self.taken.insert(file_name_key(&name), name);
                self.files.push(candidate);
            }
        }
        Ok(())
    }

    /// What the entry `name` at `path`, `depth` folders below the source folder, is.
    fn examine(&mut self, name: &str, path: &Path, depth: usize) -> Found {
        let media = self.limits.media;
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                return Found::Skip(MediaSkip::Unreadable {
                    detail: error.to_string(),
                });
            }
        };
        if is_link(&metadata) {
            return Found::Skip(MediaSkip::Link);
        }
        if let Err(fault) = check_media_name(name, &media) {
            return Found::Skip(match fault {
                NameFault::TooLong { limit } => MediaSkip::NameTooLong { limit },
                NameFault::Invalid { reason } => MediaSkip::InvalidName { reason },
                NameFault::Deceptive { character } => MediaSkip::DeceptiveName { character },
            });
        }
        if metadata.is_dir() {
            if depth >= media.max_depth {
                return Found::Skip(MediaSkip::TooDeep {
                    limit: media.max_depth,
                });
            }
            return Found::Folder;
        }
        if !metadata.is_file() {
            return Found::Skip(MediaSkip::NotAFile);
        }
        if let Some(other) = self.taken.get(&file_name_key(name)) {
            return Found::Skip(MediaSkip::NameCase {
                other: other.clone(),
            });
        }
        let label = match self.labels {
            MediaLabels::FirstFolder if depth > 0 => {
                let first = name.split('/').next().unwrap_or_default();
                if let Err(reason) = check_label(first, &media) {
                    return Found::Skip(MediaSkip::InvalidLabel { reason });
                }
                Some(first.to_owned())
            }
            MediaLabels::FirstFolder | MediaLabels::None => None,
        };
        let size = metadata.len();
        if size == 0 {
            return Found::Skip(MediaSkip::Empty);
        }
        if size > media.max_file_bytes {
            return Found::Skip(MediaSkip::TooLarge {
                limit: media.max_file_bytes,
            });
        }
        let identity = identity(&metadata);
        match open_source(path, identity, self.root) {
            Ok(Some(mut file)) => {
                if let Err(error) = read_head(&mut file, &mut self.head) {
                    return Found::Skip(MediaSkip::Unreadable {
                        detail: error.to_string(),
                    });
                }
            }
            Ok(None) => return Found::Skip(MediaSkip::Link),
            Err(error) => {
                return Found::Skip(MediaSkip::Unreadable {
                    detail: error.to_string(),
                });
            }
        }
        let head = match sniff(&self.head, size) {
            Sniffed::Media(head) => head,
            Sniffed::Damaged(format) => {
                return Found::Skip(MediaSkip::Damaged {
                    format: format_name(format).to_owned(),
                });
            }
            Sniffed::Executable => return Found::Skip(MediaSkip::Executable),
            Sniffed::Unknown => return Found::Skip(MediaSkip::Unknown),
        };
        Found::Media(Candidate {
            name: name.to_owned(),
            path: path.to_path_buf(),
            label,
            size,
            head,
            identity,
        })
    }
}

/// What an entry of the source folder is.
enum Found {
    /// Something that is not taken, and why.
    Skip(MediaSkip),
    /// A folder to look into.
    Folder,
    /// A media file.
    Media(Candidate),
}

/// The name of `format` as people write it.
pub(crate) fn format_name(format: MediaFormat) -> &'static str {
    match format {
        MediaFormat::Png => "PNG",
        MediaFormat::Jpeg => "JPEG",
        MediaFormat::Gif => "GIF",
        MediaFormat::Webp => "WebP",
        MediaFormat::Heif => "HEIF",
        MediaFormat::Avif => "AVIF",
        MediaFormat::Wav => "WAV",
        MediaFormat::Flac => "FLAC",
        MediaFormat::Mp3 => "MP3",
        MediaFormat::Ogg => "Ogg",
        MediaFormat::M4a => "M4A",
        MediaFormat::Mp4 => "MP4",
    }
}

/// The copying of the files found.
struct Copy<'a> {
    limits: &'a DataLimits,
    project: &'a Path,
    name: &'a str,
    root: &'a Path,
    files: Vec<MediaFile>,
    total: u64,
    done: u64,
    mismatched: Listed<ExtensionMismatch>,
    details: DetailsCount,
    unlabeled: u64,
}

impl Copy<'_> {
    /// Copies `candidate` into the dataset, or returns why it was skipped after all.
    fn one(
        &mut self,
        candidate: &Candidate,
        head: &mut Vec<u8>,
        created: &mut NewFiles,
        reporter: &mut Reporter<'_, '_>,
    ) -> Result<Result<(), MediaSkip>, DataError> {
        let media = &self.limits.media;
        let mut file = match open_source(&candidate.path, candidate.identity, self.root) {
            Ok(Some(file)) => file,
            Ok(None) => {
                self.done = self.done.saturating_add(candidate.size);
                return Ok(Err(MediaSkip::Changed));
            }
            Err(error) => {
                self.done = self.done.saturating_add(candidate.size);
                return Ok(Err(MediaSkip::Unreadable {
                    detail: error.to_string(),
                }));
            }
        };
        let size = file.metadata().map_or(0, |metadata| metadata.len());
        let read = read_head(&mut file, head);
        if read.is_err()
            || size != candidate.size
            || sniff(head, size) != Sniffed::Media(candidate.head)
        {
            self.done = self.done.saturating_add(candidate.size);
            return Ok(Err(MediaSkip::Changed));
        }
        let Head {
            format,
            size: sides,
            details,
        } = candidate.head;
        let number = self.files.len() + 1;
        let shown = media_file(self.name, number, format);
        let target = resolve(self.project, &shown, self.limits)?;
        let temporary = created.temporary(&target, &shown)?;
        let mut writer = HashingWriter::new(temporary.file, temporary.path, temporary.shown);
        writer.write(head)?;
        let mut copied = head.len() as u64;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(DataError::io_at(
                        &printable(&candidate.name),
                        "reading the file",
                        &error,
                    ));
                }
            };
            copied = copied.saturating_add(count as u64);
            if copied > media.max_file_bytes {
                return Err(DataError::TooLarge {
                    file: printable(&candidate.name),
                    limit: media.max_file_bytes,
                });
            }
            writer.write(buffer.get(..count).unwrap_or_default())?;
            reporter.advance(self.done.saturating_add(copied))?;
        }
        let finished = writer.finish()?;
        self.total = self.total.saturating_add(finished.bytes);
        if self.total > media.max_total_bytes {
            return Err(DataError::MediaTooLarge {
                folder: outside_name(self.root),
                limit: media.max_total_bytes,
            });
        }
        self.done = self.done.saturating_add(candidate.size);
        created.written(&finished.shown, finished.bytes, &finished.sha256)?;
        created.publish(&finished.path, &finished.shown, &target, &shown)?;
        let extension = Path::new(&candidate.name)
            .extension()
            .and_then(|extension| extension.to_str());
        if extension.is_some_and(|extension| !format.fits_extension(extension)) {
            self.mismatched.push(ExtensionMismatch {
                name: candidate.name.clone(),
                format,
            });
        }
        self.details.add(details);
        if candidate.label.is_none() {
            self.unlabeled += 1;
        }
        self.files.push(MediaFile {
            name: candidate.name.clone(),
            file: shown,
            kind: format.kind(),
            format,
            bytes: finished.bytes,
            sha256: finished.sha256,
            label: candidate.label.clone(),
            width: sides.map(|(width, _)| width),
            height: sides.map(|(_, height)| height),
            photo_details: details,
        });
        Ok(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DatasetRef, check_media, list_datasets,
        media::sniff::tests::png_bytes,
        publish::crash,
        remove_left_over, remove_unfinished,
        unfinished::{State, state},
    };
    use easylabs_ir::{Hardware, SafetyProfile};
    use std::ops::ControlFlow;

    fn limits() -> DataLimits {
        DataLimits {
            project: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            max_file_bytes: 1 << 20,
            max_line_bytes: 1 << 10,
            max_entries: 1 << 16,
            max_listed: 8,
            media: crate::MediaLimits {
                max_files: 256,
                max_file_bytes: 1 << 20,
                max_total_bytes: 1 << 24,
                max_name_bytes: 256,
                max_label_bytes: 64,
                max_depth: 4,
                max_source_entries: 1_024,
            },
        }
    }

    fn go(_: crate::Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    /// A new folder with an empty `project` folder and a `source` folder of three pictures.
    struct Scratch {
        root: PathBuf,
        project: PathBuf,
        source: PathBuf,
    }

    impl Scratch {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("easylabs-data-media-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let project = root.join("project");
            let source = root.join("source");
            fs::create_dir_all(&project).unwrap();
            fs::create_dir_all(source.join("sub")).unwrap();
            fs::write(source.join("a.png"), png_bytes(1, 2, &[])).unwrap();
            fs::write(source.join("b.png"), png_bytes(3, 4, &[])).unwrap();
            fs::write(source.join("sub").join("c.png"), png_bytes(5, 6, &[])).unwrap();
            Self {
                root,
                project,
                source,
            }
        }

        fn dataset(&self) -> DatasetRef<'_> {
            DatasetRef {
                project: &self.project,
                name: "m",
            }
        }

        fn import(&self) -> Result<(), DataError> {
            let request = MediaImportRequest {
                source: &self.source,
                project: &self.project,
                name: "m",
                labels: MediaLabels::FirstFolder,
            };
            import_media(&request, &limits(), &mut go).map(|_| ())
        }

        /// Every file and folder below the project folder, relative, sorted.
        fn tree(&self) -> Vec<String> {
            fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let relative = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    if path.is_dir() {
                        found.push(format!("{relative}/"));
                        walk(root, &path, found);
                    } else {
                        found.push(relative);
                    }
                }
            }
            let mut found = Vec::new();
            walk(&self.project, &self.project, &mut found);
            found.sort();
            found
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_media_import_ended_anywhere_is_never_a_dataset_and_is_removed_completely() {
        for at in 0.. {
            let scratch = Scratch::new("crash");
            crash::arm(at);
            let result = scratch.import();
            let places = crash::disarm();
            if result.is_ok() {
                assert!(at >= places, "{at}: the step ran past its end");
                // The journal, the folder, three copies and the manifest each take places.
                assert!(at >= 30, "{at}");
                return;
            }
            assert_eq!(result, Err(DataError::Cancelled), "{at}");
            let listed = list_datasets(&scratch.project, &limits()).unwrap();
            let listed = listed.datasets.iter().find(|listed| listed.name == "m");
            match state(&scratch.project, "m", &limits()).unwrap() {
                State::Finished => {
                    assert!(listed.unwrap().manifest.is_ok(), "{at}");
                    check_media(&scratch.dataset(), &limits(), &mut go).unwrap();
                    remove_left_over(&scratch.dataset(), &limits()).unwrap();
                    assert!(
                        scratch
                            .tree()
                            .iter()
                            .all(|path| !path.ends_with(".tmp") && !path.ends_with(".journal")),
                        "{at}: {:?}",
                        scratch.tree()
                    );
                }
                State::Unfinished => {
                    // Never usable: no step reads it as a dataset.
                    let error = listed.unwrap().manifest.as_ref().unwrap_err();
                    assert_eq!(error.code(), "EL-DATA-019", "{at}");
                    assert!(check_media(&scratch.dataset(), &limits(), &mut go).is_err());
                    assert_eq!(scratch.import().unwrap_err().code(), "EL-DATA-019", "{at}");
                    assert!(remove_unfinished(&scratch.dataset(), &limits()).unwrap() >= 1);
                    let left = scratch.tree();
                    assert!(left.is_empty() || left == ["data/"], "{at}: {left:?}");
                    scratch.import().unwrap();
                }
                State::Missing => {
                    assert!(listed.is_none(), "{at}");
                    let left = scratch.tree();
                    assert!(left.is_empty() || left == ["data/"], "{at}: {left:?}");
                    scratch.import().unwrap();
                }
                State::Foreign(path) => panic!("{at}: {path} is foreign"),
            }
        }
    }
}
