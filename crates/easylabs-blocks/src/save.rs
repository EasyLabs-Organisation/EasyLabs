//! Changing the files of a block so that a fault at any step leaves the block whole: as
//! it was before, or as it was meant to be, never in between.
//!
//! The description is the record of a block: it names the source and the copy of the
//! starting point with their checksums. Every change writes the new content first under a
//! name of its own (`<file>.next`, see `names`), then replaces the description in one
//! step, and only then gives the new content its name. Up to the description, the block is
//! as it was; from the description on, it is as it was meant to be. If giving the new
//! content its name fails, the content stays under `<file>.next`, which has the checksum
//! the description states, and reading finds it there ([`read_named`]).
//!
//! A new block goes the same way with two differences, because until its description is
//! there nothing says whose the names are, and the lock does not keep an editor out: its
//! content waits under a name only this writing uses (`<file>.<process>-<number>.next`),
//! and it gets its final name only if that is free.
//!
//! Every change of a block that exists names the version of the block it is based on
//! ([`block_version`]). It runs under the lock of the folder (see `paths`), reads the
//! version the block has now, and changes nothing if the two differ: an edit of an older
//! state never replaces a newer one, also when two changes run at the same time.

use crate::{
    BlockLimits, BlockManifest, BlocksError, SourceLanguage,
    create::{follow_formula, read_manifest_bytes, readable, within_file_limit},
    names,
    paths::{self, Budget, Folder, Found},
    room,
    rules::{Rules, check_manifest},
};
use easylabs_ir::{BlockId, LeftOver, WriteError, fingerprint};
use std::path::Path;

/// What sets the bytes a version is taken of apart from any other use of the same hash.
const VERSION_DOMAIN: &[u8] = b"easylabs-blocks version 1\n";

/// The version of a block whose description has the bytes `description` and whose source
/// has the text `source`, or none: the SHA-256 of both, each preceded by its length, so
/// that no two states share one.
pub(crate) fn version_of(description: &[u8], source: Option<&str>) -> String {
    let source = source.map(str::as_bytes);
    let mut bytes = Vec::with_capacity(
        VERSION_DOMAIN.len() + 17 + description.len() + source.map_or(0, <[u8]>::len),
    );
    bytes.extend_from_slice(VERSION_DOMAIN);
    bytes.extend_from_slice(&(description.len() as u64).to_le_bytes());
    bytes.extend_from_slice(description);
    match source {
        Some(source) => {
            bytes.push(1);
            bytes.extend_from_slice(&(source.len() as u64).to_le_bytes());
            bytes.extend_from_slice(source);
        }
        None => bytes.push(0),
    }
    fingerprint(&bytes)
}

/// The version of the block `id` of the project at `root` as it is now: the version a
/// change of it has to name ([`write_source`], [`reset_variant`](crate::reset_variant),
/// [`discard_variant`](crate::discard_variant)).
///
/// It covers every byte of the description and of the source a load finds, so any change
/// of either, by EasyLabs or by another program, gives another version. A loaded block
/// carries the version it was loaded at ([`LoadedBlock::version`](crate::LoadedBlock)).
///
/// # Errors
///
/// [`BlocksError::UnknownBlock`] if the project has no such block, and the faults of
/// reading its description and source. A missing source is no fault: it is part of the
/// version.
pub fn block_version(
    root: &Path,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<String, BlocksError> {
    let folder = Folder::open(root)?;
    current(&folder, id, limits).map(|current| current.version)
}

/// The version of a block whose description has the bytes `description` and whose source
/// was read with the result `read`: the one rule by which loading a block and changing it
/// agree on its version. A source that is missing, or that has another name too and so is
/// never read, counts as no source; any other fault of reading the source gives no version,
/// and is returned.
pub(crate) fn version_after<'r>(
    description: &[u8],
    read: &'r Result<Read, BlocksError>,
) -> Result<String, &'r BlocksError> {
    match read {
        Ok(read) => Ok(version_of(description, Some(&read.text))),
        Err(BlocksError::SourceMissing { .. } | BlocksError::OtherNames { .. }) => {
            Ok(version_of(description, None))
        }
        Err(error) => Err(error),
    }
}

/// A block as it is now, read under the lock of a change.
pub(crate) struct Current {
    /// Its description.
    pub manifest: BlockManifest,
    /// Its version.
    pub version: String,
}

/// Reads the block `id` as it is now.
pub(crate) fn current(
    folder: &Folder,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<Current, BlocksError> {
    let (manifest, bytes) = read_manifest_bytes(folder, id, limits)?;
    let read = read_named(
        folder,
        id,
        &manifest.source.file,
        &manifest.source.sha256,
        limits.max_file_bytes,
        &mut Budget::unbounded(),
    );
    let version = version_after(&bytes, &read).map_err(Clone::clone)?;
    Ok(Current { version, manifest })
}

/// Reads the block `id` under the lock of `folder` and refuses a change based on another
/// version than `base`.
pub(crate) fn based_on(
    folder: &Folder,
    id: &BlockId,
    base: &str,
    limits: &BlockLimits,
) -> Result<Current, BlocksError> {
    let current = current(folder, id, limits)?;
    if current.version != base {
        return Err(BlocksError::Outdated { block: id.clone() });
    }
    Ok(current)
}

/// A file of a block as it was read.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    /// The name it was read under, inside the folder `blocks`.
    pub file: String,
    /// Its text.
    pub text: String,
    /// Its SHA-256.
    pub sha256: String,
}

/// Reads the file `name` of the block `block`, which the description says has the
/// checksum `sha256`.
///
/// If the file does not have it, but `<name>.next` has, or the file under which a new block
/// wrote it, a change wrote the description and could not give the new content its name;
/// then that file is read. Otherwise the result is the file `name` as it is, with the
/// checksum it has, or the fault of reading it.
///
/// Only the file that is returned takes its bytes from `budget`: a file that was read and
/// set aside is not kept, so it does not count. Each file is read only if it fits what is
/// left of the budget.
pub(crate) fn read_named(
    folder: &Folder,
    block: &BlockId,
    name: &str,
    sha256: &str,
    max_bytes: u64,
    budget: &mut Budget,
) -> Result<Read, BlocksError> {
    let mut after_named = *budget;
    let named = folder
        .read_text(block, name, max_bytes, &mut after_named)
        .map(|text| Read {
            file: name.to_owned(),
            sha256: fingerprint(text.as_bytes()),
            text,
        });
    if matches!(&named, Ok(read) if read.sha256 == sha256) {
        *budget = after_named;
        return named;
    }
    let waiting = std::iter::once(names::pending(name)).chain(folder.own_pending_files(name));
    for pending in waiting {
        let mut after_pending = *budget;
        if let Ok(Found::Bytes(bytes)) =
            folder.read_file_in(&pending, max_bytes, &mut after_pending)
            && let Ok(text) = String::from_utf8(bytes)
            && fingerprint(text.as_bytes()) == sha256
        {
            *budget = after_pending;
            return Ok(Read {
                file: pending,
                sha256: sha256.to_owned(),
                text,
            });
        }
    }
    if named.is_ok() {
        *budget = after_named;
    }
    named
}

/// Whether writing the description `name` with `bytes` failed for certain.
enum Uncommitted {
    /// It has other content than `bytes`, or none: the change did not happen.
    Surely(BlocksError),
    /// It cannot be read back: the change may have happened or not.
    Perhaps(BlocksError),
}

/// Writes the description `name` of the block `id`: the step that makes a change count.
///
/// A write can report a failure after the file got its new content, for example when the
/// folder cannot be flushed. So after a failure the file is read back: if it has `bytes`,
/// the change happened. A name that is taken is no such failure: the description that has it
/// is another window's, also if it says the same. Returns the temporary file of the write
/// that could not be removed, also when the write reported a failure after the change
/// happened.
fn commit(
    folder: &Folder,
    id: &BlockId,
    name: &str,
    bytes: &[u8],
    overwrite: bool,
    max_bytes: u64,
) -> Result<Option<LeftOver>, Uncommitted> {
    let error = match folder.write_file(id, name, bytes, overwrite) {
        Ok(left_over) => return Ok(left_over),
        Err(error) => error,
    };
    if let BlocksError::Write { error: write, .. } = &error
        && matches!(**write, WriteError::Exists { .. })
    {
        return Err(Uncommitted::Surely(error));
    }
    // The temporary file of this very write can be a second name of it.
    match folder.read_with_other_names(name, max_bytes) {
        Ok(Found::Bytes(found)) if found == bytes => Ok(left_over_of(&error, name)),
        Ok(_) => Err(Uncommitted::Surely(error)),
        Err(_) => Err(Uncommitted::Perhaps(error)),
    }
}

/// The temporary file that the failed write of the file `name` of the folder `blocks`
/// could not remove, named by its path inside the project.
fn left_over_of(error: &BlocksError, name: &str) -> Option<LeftOver> {
    match error {
        BlocksError::Write { error, .. } => error
            .left_over()
            .map(|left| left.clone().beside(&paths::shown(name))),
        _ => None,
    }
}

/// Writes the files of a new block, each `(name, text)`, and then its description `bytes`
/// under `manifest_file`, which must not exist yet.
///
/// The files go first under names only this call uses ([`names::own_pending`]). If the
/// description cannot be written, the block does not exist and these files are removed as
/// far as possible. Once it is written, each file gets its name, which never replaces
/// anything: a file someone saved under the name meanwhile stays, the block is taken back,
/// and the call fails with [`BlocksError::FileInTheWay`]. Returns the temporary file of the
/// description that could not be removed.
pub(crate) fn create_files(
    folder: &Folder,
    id: &BlockId,
    files: &[(&str, &str)],
    manifest_file: &str,
    bytes: &[u8],
    limits: &BlockLimits,
) -> Result<Option<LeftOver>, BlocksError> {
    let files: Vec<Waiting<'_>> = files
        .iter()
        .map(|&(name, text)| Waiting {
            name,
            text,
            pending: names::own_pending(name),
        })
        .collect();
    let remove_pending = || {
        for file in &files {
            let _ = folder.remove_file(&file.pending);
        }
    };
    for file in &files {
        // Nobody else uses the name, so there is nothing to replace.
        let bytes = file.text.as_bytes();
        if let Err(error) = folder.write_file(id, &file.pending, bytes, true) {
            remove_pending();
            return Err(error);
        }
    }
    let left_over = match commit(
        folder,
        id,
        manifest_file,
        bytes,
        false,
        limits.max_file_bytes,
    ) {
        Ok(left_over) => left_over,
        Err(Uncommitted::Surely(error)) => {
            remove_pending();
            return Err(error);
        }
        Err(Uncommitted::Perhaps(error)) => return Err(error),
    };
    // The block exists now. A file that cannot get its free name stays under the name it
    // has, where loading finds it, and the next save puts it in its place.
    let names: Vec<Name> = files.iter().map(|file| file.get_name(folder)).collect();
    let Some(taken) = names.iter().position(|name| *name == Name::Taken) else {
        return Ok(left_over);
    };
    // Someone else's file has a name of the block. The description goes first, and with it
    // the block; while it stays, the block is whole, for nothing it needs was removed.
    if !folder.remove_if_same(manifest_file, bytes) {
        return Ok(left_over);
    }
    for (file, name) in files.iter().zip(&names) {
        if *name == Name::Given {
            let _ = folder.remove_if_same(file.name, file.text.as_bytes());
        }
    }
    remove_pending();
    if left_over.is_some_and(|left| !left.is_only_name()) {
        folder.remove_left_over(manifest_file);
    }
    Err(BlocksError::FileInTheWay {
        block: id.clone(),
        file: files
            .get(taken)
            .map(|file| paths::shown(file.name))
            .unwrap_or_default(),
    })
}

/// What became of the name of a file of a new block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name {
    /// This call gave it to the file.
    Given,
    /// It holds the text of the file. Whether this call gave it is not known.
    HoldsTheText,
    /// The file waits on under the name it has: its own name is free, or loading would not
    /// read what has it.
    Waits,
    /// It holds something else.
    Taken,
}

/// A file of a new block that waits for its name.
struct Waiting<'a> {
    name: &'a str,
    text: &'a str,
    /// The name it has until then, which only this writing uses.
    pending: String,
}

impl Waiting<'_> {
    /// Gives the file its name, unless something has it.
    fn get_name(&self, folder: &Folder) -> Name {
        if folder.name_new_file(&self.pending, self.name).is_ok() {
            return Name::Given;
        }
        let bytes = self.text.as_bytes();
        let limit = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        match folder.read_with_other_names(self.name, limit) {
            Ok(Found::Bytes(found)) if found == bytes => {
                // It got the name although the step reported an error, or someone saved the
                // very same text there. A file that has a name elsewhere too is never loaded,
                // so then the block goes on with its own.
                if folder.same_file(self.name, &self.pending)
                    || matches!(folder.read_file(self.name, limit), Ok(Found::Bytes(_)))
                {
                    let _ = folder.remove_file(&self.pending);
                    Name::HoldsTheText
                } else {
                    Name::Waits
                }
            }
            Ok(Found::Bytes(_)) => Name::Taken,
            Ok(Found::Missing) => Name::Waits,
            Err(_) if folder.holds_another(self.name, bytes.len()) => Name::Taken,
            // It cannot be read now. The block is whole: its text waits under its own name.
            Err(_) => Name::Waits,
        }
    }
}

/// Writes a new source for the block `id` of the project and records its checksum in the
/// description, so that the change counts as made through EasyLabs. The parameters of a
/// formula that can be read follow the formula.
///
/// This is also the way to accept a source that was changed in another editor: write the
/// text that is in the file now.
///
/// `base` is the version of the block the new text is based on: the
/// [`LoadedBlock::version`](crate::LoadedBlock) it was loaded at, or [`block_version`].
/// If the block has another version now, because it was changed since, nothing is written
/// ([`BlocksError::Outdated`]). Two saves never run at the same time, in one process or in
/// two, so of two saves based on the same version exactly one is made.
///
/// Nothing is written either if the project could not be loaded whole afterwards: the
/// description and the source have to fit the limit of a file, and the blocks of the
/// project that a load reads within [`BlockLimits::max_load_bytes`] now, and this block,
/// have to fit it afterwards too ([`BlocksError::OverLoadBudget`]).
///
/// The save is whole or does not happen: the new text is written next to the source the
/// description names, then the description is replaced in one step, and only then does the
/// new text take the place of the old one. If this function returns an error, the block is
/// as it was before. The one exception is a fault whose outcome cannot be told because the
/// description cannot even be read back; then the block is whole either way, as it was or
/// with the new source. If only the last step fails, the function succeeds and the new
/// source stays in `blocks/<source>.next`, where loading finds it; the next save puts it in
/// its place.
///
/// # Errors
///
/// [`BlocksError::UnknownBlock`] if the project has no such block, the faults of reading
/// it, [`BlocksError::Outdated`], [`BlocksError::Invalid`] for a source or description
/// longer than the largest file, [`BlocksError::OverLoadBudget`], and
/// [`BlocksError::Write`] or [`BlocksError::Io`] if a file cannot be written.
pub fn write_source(
    root: &Path,
    id: &BlockId,
    text: &str,
    base: &str,
    limits: &BlockLimits,
) -> Result<BlockManifest, BlocksError> {
    let folder = Folder::lock(root, false)?;
    let current = based_on(&folder, id, base, limits)?;
    save_source(&folder, id, current.manifest, text, limits)
}

/// Writes `text` as the source of the block `id`, whose description is `manifest`, under
/// the lock of `folder`; see [`write_source`].
pub(crate) fn save_source(
    folder: &Folder,
    id: &BlockId,
    manifest: BlockManifest,
    text: &str,
    limits: &BlockLimits,
) -> Result<BlockManifest, BlocksError> {
    let manifest_file = BlockManifest::file_name(id);
    let before = manifest.source.sha256.clone();
    let (manifest, bytes) = with_source(folder, id, manifest, text, limits)?;
    let source = manifest.source.file.clone();
    let pending = names::pending(&source);
    // The file that holds the source the description names now is kept until the new
    // description is written; the new text goes to the other one.
    let live = read_named(
        folder,
        id,
        &source,
        &before,
        limits.max_file_bytes,
        &mut Budget::unbounded(),
    );
    let live_pending = live
        .ok()
        .filter(|read| read.sha256 == before && read.file != source)
        .map(|read| read.file);
    let spare = if live_pending.is_some() {
        &source
    } else {
        &pending
    };
    if let Err(error) = folder.write_file(id, spare, text.as_bytes(), true) {
        // A `.next` file that is not the source must not stay: it could later be taken for
        // one. The source itself, when it is the spare, holds nothing the block needs.
        if live_pending.is_none() {
            let _ = folder.remove_file(&pending);
        }
        return Err(error);
    }
    match commit(
        folder,
        id,
        &manifest_file,
        &bytes,
        true,
        limits.max_file_bytes,
    ) {
        // A write that replaces renames its temporary file; it never leaves one behind. One
        // that stayed when the block was made goes now.
        Ok(_) => folder.remove_left_over(&manifest_file),
        Err(Uncommitted::Surely(error)) => {
            if live_pending.is_none() {
                let _ = folder.remove_file(&pending);
            }
            return Err(error);
        }
        Err(Uncommitted::Perhaps(error)) => return Err(error),
    }
    let _ = match live_pending {
        Some(old) => folder.remove_file(&old),
        None => folder.rename_file(&pending, &source),
    };
    Ok(manifest)
}

/// The description `manifest` of the block `id` with `text` as its source, and its bytes:
/// refused if the project could not be loaded whole with both. Nothing is written.
fn with_source(
    folder: &Folder,
    id: &BlockId,
    mut manifest: BlockManifest,
    text: &str,
    limits: &BlockLimits,
) -> Result<(BlockManifest, Vec<u8>), BlocksError> {
    let manifest_file = BlockManifest::file_name(id);
    let shown = paths::shown(&manifest_file);
    let rules = Rules {
        file: &shown,
        limits,
    };
    within_file_limit(&rules, "source", text.len(), limits)?;
    manifest.source.sha256 = fingerprint(text.as_bytes());
    if manifest.source.language == SourceLanguage::Formula {
        follow_formula(&mut manifest, text, limits);
    }
    check_manifest(&manifest, &shown, Some(id.as_str()), limits)?;
    let bytes = manifest.to_json()?;
    readable(&manifest, &bytes, &rules, limits)?;
    room::check(folder, &manifest, &manifest_file, &bytes, text, limits)?;
    Ok((manifest, bytes))
}

/// Records `text`, which the source file of the block `id` holds already, in its
/// description `manifest`, under the lock of `folder`; the source file is not touched. See
/// [`accept_source`](crate::accept_source).
pub(crate) fn describe_source(
    folder: &Folder,
    id: &BlockId,
    manifest: BlockManifest,
    text: &str,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let manifest_file = BlockManifest::file_name(id);
    let (_, bytes) = with_source(folder, id, manifest, text, limits)?;
    match commit(
        folder,
        id,
        &manifest_file,
        &bytes,
        true,
        limits.max_file_bytes,
    ) {
        Ok(_) => {
            folder.remove_left_over(&manifest_file);
            Ok(())
        }
        Err(Uncommitted::Surely(error) | Uncommitted::Perhaps(error)) => Err(error),
    }
}

/// Removes the description `manifest_file` of the block `id`, the step after which the
/// block is gone; then its `files`, each with the files it waited for its name in. While one
/// of them stays, the later ones stay too, so that the last one tells a later try that there
/// is something left to remove.
///
/// # Errors
///
/// [`BlocksError::Io`] if the description is still there; [`BlocksError::LeftOver`] if it
/// is gone but some of the files are not.
pub(crate) fn remove_block(
    folder: &Folder,
    id: &BlockId,
    manifest_file: &str,
    files: &[String],
) -> Result<(), BlocksError> {
    if let Err(error) = folder.remove_file(manifest_file)
        && folder.taken(manifest_file)
    {
        return Err(error);
    }
    // One that stayed when the block was made; it holds nothing that is still needed.
    folder.remove_left_over(manifest_file);
    let mut left = Vec::new();
    for name in files {
        let mut held = vec![name.clone(), names::pending(name)];
        held.extend(folder.own_pending_files(name));
        let earlier_stays = !left.is_empty();
        for name in held {
            // A removal can report a failure after it took effect; what counts is the folder.
            if !earlier_stays {
                let _ = folder.remove_file(&name);
            }
            if folder.taken(&name) {
                left.push(paths::shown(&name));
            }
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(BlocksError::LeftOver {
            block: id.clone(),
            files: left,
        })
    }
}
