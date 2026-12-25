//! "Create variant": a copy of another block in the project, which remembers where it
//! came from, can be compared with its starting point, reset to it and discarded.

use crate::{
    BlockLimits, BlockManifest, BlocksError, Created, ExampleFile, InputFile, NewBlock, OriginFile,
    OriginKind, OutputFile, ParamFile, SourceLanguage, VariantDiff,
    create::{read_manifest, read_source, write_new},
    diff_lines, names,
    origin::check_origin,
    paths::{self, Folder},
    save,
};
use easylabs_api::{Block, BlockKind, BlockSpec, Registry, Source};
use easylabs_ir::{BlockId, fingerprint};
use std::{collections::BTreeMap, path::Path};

/// What can be changed about a block, for the library to show before anyone asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editability {
    /// Its source can be copied into the project and changed there.
    Source(SourceLanguage),
    /// It is native, but a script that behaves like it can be the starting point.
    ScriptReplica,
    /// It is native; a changed version needs Rust.
    RustOnly,
}

/// A script that behaves like a native block, offered as the starting point of a variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replica {
    /// The native block it stands for.
    pub block: BlockId,
    /// The script. It takes the parameters, ports and example of the native block.
    pub source: String,
    /// What differs from the native block, for example its speed, in one or two sentences.
    pub note: String,
}

/// The script replicas a program offers, by the id of the native block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replicas {
    by_block: BTreeMap<BlockId, Replica>,
}

impl Replicas {
    /// No replicas.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a replica; one for the same native block is replaced.
    pub fn add(&mut self, replica: Replica) {
        self.by_block.insert(replica.block.clone(), replica);
    }

    /// The replica of the native block `block`.
    pub fn get(&self, block: &BlockId) -> Option<&Replica> {
        self.by_block.get(block)
    }
}

/// Whether and how the block described by `spec` can be changed.
pub fn editability(spec: &BlockSpec, replicas: &Replicas) -> Editability {
    match &spec.source {
        Source::Formula(_) => Editability::Source(SourceLanguage::Formula),
        Source::Script(_) => Editability::Source(SourceLanguage::Script),
        Source::Native if replicas.get(&spec.id).is_some() => Editability::ScriptReplica,
        Source::Native => Editability::RustOnly,
    }
}

/// The block a variant starts from: everything the variant copies.
#[derive(Debug, Clone, PartialEq)]
pub struct Original {
    /// The block.
    pub id: BlockId,
    /// Which version of it: the version of EasyLabs, or `project`.
    pub version: String,
    /// How the variant comes from it.
    pub how: OriginKind,
    /// The kind.
    pub kind: BlockKind,
    /// Its title.
    pub title: String,
    /// Its summary.
    pub summary: String,
    /// The language the variant is written in.
    pub language: SourceLanguage,
    /// The source the variant starts with.
    pub source: String,
    /// The SHA-256 of the source of the original itself: its formula or script, or the
    /// replica script of a native block.
    pub sha256: String,
    /// The parameters.
    pub params: Vec<ParamFile>,
    /// The inputs of a layer.
    pub inputs: Vec<InputFile>,
    /// The outputs of a layer.
    pub outputs: Vec<OutputFile>,
    /// The example of the acceptance check.
    pub example: Option<ExampleFile>,
}

impl Original {
    /// The original as a block of a registry describes it, at `version`.
    ///
    /// # Errors
    ///
    /// [`BlocksError::NoEditableSource`] for a native block; see [`Original::from_replica`].
    pub fn from_block(block: &Block, version: &str) -> Result<Self, BlocksError> {
        let (language, source) = match &block.spec.source {
            Source::Formula(text) => (SourceLanguage::Formula, text.clone()),
            Source::Script(text) => (SourceLanguage::Script, text.clone()),
            Source::Native => {
                return Err(BlocksError::NoEditableSource {
                    block: block.spec.id.clone(),
                    replica_available: false,
                });
            }
        };
        Ok(Self::described(
            block,
            version,
            OriginKind::Variant,
            language,
            source,
        ))
    }

    /// The script replica of the native block `block` as the starting point.
    ///
    /// # Errors
    ///
    /// [`BlocksError::Mismatch`] if the replica stands for another block.
    pub fn from_replica(
        block: &Block,
        replica: &Replica,
        version: &str,
    ) -> Result<Self, BlocksError> {
        if replica.block != block.spec.id {
            return Err(BlocksError::Mismatch {
                block: block.spec.id.clone(),
                reason: format!("the replica stands for the block \"{}\"", replica.block),
            });
        }
        let source = replica.source.clone();
        Ok(Self::described(
            block,
            version,
            OriginKind::Replica,
            SourceLanguage::Script,
            source,
        ))
    }

    fn described(
        block: &Block,
        version: &str,
        how: OriginKind,
        language: SourceLanguage,
        source: String,
    ) -> Self {
        let spec = &block.spec;
        Self {
            id: spec.id.clone(),
            version: version.to_owned(),
            how,
            kind: spec.kind,
            title: spec.title.clone(),
            summary: spec.summary.clone(),
            language,
            sha256: fingerprint(source.as_bytes()),
            source,
            params: spec.params.iter().map(ParamFile::from).collect(),
            inputs: spec
                .inputs
                .iter()
                .map(|input| InputFile {
                    name: input.name.clone(),
                    summary: input.summary.clone(),
                    from: input.source,
                })
                .collect(),
            outputs: spec
                .outputs
                .iter()
                .map(|output| OutputFile {
                    name: output.name.clone(),
                    summary: output.summary.clone(),
                })
                .collect(),
            example: Some(ExampleFile::from(&block.example)),
        }
    }

    /// The block `id` of the project at `root` as the original, at the version `project`.
    ///
    /// # Errors
    ///
    /// The faults of reading the description and the source, including a source that does
    /// not match its checksum.
    pub fn from_project(
        root: &Path,
        id: &BlockId,
        limits: &BlockLimits,
    ) -> Result<Self, BlocksError> {
        Self::from_folder(&Folder::open(root)?, id, limits)
    }

    /// As [`Original::from_project`], for a folder that is held open already.
    pub(crate) fn from_folder(
        folder: &Folder,
        id: &BlockId,
        limits: &BlockLimits,
    ) -> Result<Self, BlocksError> {
        let manifest = read_manifest(folder, id, limits)?;
        let source = read_source(folder, &manifest, limits)?;
        Ok(Self {
            id: manifest.id,
            version: "project".to_owned(),
            how: OriginKind::Variant,
            kind: manifest.kind,
            title: manifest.title,
            summary: manifest.summary,
            language: manifest.source.language,
            sha256: manifest.source.sha256,
            source,
            params: manifest.params,
            inputs: manifest.inputs,
            outputs: manifest.outputs,
            example: manifest.example,
        })
    }
}

/// Creates the variant `new_id` of `original` in the project at `root`.
///
/// The source of the original is copied twice: as the source of the variant, and as the
/// copy of the starting point (`blocks/<new_id>.<ext>.origin`), which comparing and
/// resetting use and which is never changed. The original itself is not touched.
/// Like [`create_block`](crate::create_block), the variant is created whole or not at all.
///
/// # Errors
///
/// The errors of [`create_block`](crate::create_block), among them
/// [`BlocksError::IdTaken`] if `taken` or the project has the id.
pub fn create_variant(
    root: &Path,
    original: &Original,
    new_id: &BlockId,
    limits: &BlockLimits,
    taken: &Registry,
) -> Result<Created, BlocksError> {
    let start = names::start(new_id, original.language);
    let origin = OriginFile {
        block: original.id.clone(),
        version: original.version.clone(),
        how: original.how,
        sha256: original.sha256.clone(),
        start_file: start,
        start_sha256: fingerprint(original.source.as_bytes()),
    };
    let block = NewBlock {
        id: new_id.clone(),
        kind: original.kind,
        title: original.title.clone(),
        summary: original.summary.clone(),
        language: original.language,
        source: original.source.clone(),
        params: original.params.clone(),
        inputs: original.inputs.clone(),
        outputs: original.outputs.clone(),
        example: original.example.clone(),
    };
    write_new(
        root,
        &block,
        Some((origin, &original.source)),
        limits,
        taken,
    )
}

/// The description and the origin of the variant `id`.
fn variant(
    folder: &Folder,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<(BlockManifest, OriginFile), BlocksError> {
    let manifest = read_manifest(folder, id, limits)?;
    origin_of(manifest)
}

/// The description and the origin of the variant described by `manifest`.
fn origin_of(manifest: BlockManifest) -> Result<(BlockManifest, OriginFile), BlocksError> {
    match manifest.origin.clone() {
        Some(origin) => Ok((manifest, origin)),
        None => Err(BlocksError::NotAVariant {
            block: manifest.id.clone(),
        }),
    }
}

/// The copy of the starting point of a variant, checked against its checksum.
fn start_text(
    folder: &Folder,
    id: &BlockId,
    origin: &OriginFile,
    limits: &BlockLimits,
) -> Result<String, BlocksError> {
    let read = save::read_named(
        folder,
        id,
        &origin.start_file,
        &origin.start_sha256,
        limits.max_file_bytes,
        &mut paths::Budget::unbounded(),
    )?;
    if read.sha256 != origin.start_sha256 {
        return Err(BlocksError::StartChanged {
            block: id.clone(),
            file: paths::shown(&read.file),
            expected: origin.start_sha256.clone(),
            found: read.sha256,
        });
    }
    Ok(read.text)
}

/// The difference between the starting point of the variant `id` and its source now,
/// line by line, and whether that starting point is the source of the block the variant
/// names.
///
/// The starting point is a file of the project. A project from elsewhere can call its
/// block a variant of a built-in one and bring a starting point of its own, so the starting
/// point is held to the source the named block has in `known`, the registry of the program
/// (for a native block, to its script in `replicas`), or, if `known` has no such block, in
/// the project. [`VariantDiff::origin`] says what came of it, and
/// [`VariantDiff::is_original`] whether the variant still is the block it names.
///
/// # Errors
///
/// [`BlocksError::NotAVariant`] for a block without origin, [`BlocksError::Invalid`] if the
/// description itself says that the starting point is not the source of the original,
/// [`BlocksError::StartChanged`] if the copy of the starting point was changed, and the
/// faults of reading.
pub fn variant_diff(
    root: &Path,
    id: &BlockId,
    limits: &BlockLimits,
    known: &Registry,
    replicas: &Replicas,
) -> Result<VariantDiff, BlocksError> {
    let folder = Folder::open(root)?;
    let (manifest, origin) = variant(&folder, id, limits)?;
    let start = start_text(&folder, id, &origin, limits)?;
    let now = save::read_named(
        &folder,
        id,
        &manifest.source.file,
        &manifest.source.sha256,
        limits.max_file_bytes,
        &mut paths::Budget::unbounded(),
    )?;
    let originals = (known, replicas);
    Ok(VariantDiff {
        origin: check_origin(&folder, &manifest, &origin, &start, limits, originals),
        diff: diff_lines(&start, &now.text, limits.max_diff_work),
    })
}

/// Puts the source of the variant `id` back to its starting point. Title, summary, the
/// parameters of a script and the example stay as they are; the parameters of a formula
/// follow the formula.
///
/// The starting point is the copy the project holds, whether or not it is confirmed to be
/// the source of the block the variant names (see [`variant_diff`]).
///
/// `base` is the version of the variant the reset is based on, as for
/// [`write_source`](crate::write_source): a variant changed since is not reset.
///
/// # Errors
///
/// As [`variant_diff`], [`BlocksError::Outdated`], and the errors of
/// [`write_source`](crate::write_source).
pub fn reset_variant(
    root: &Path,
    id: &BlockId,
    base: &str,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let folder = Folder::lock(root, false)?;
    let current = save::based_on(&folder, id, base, limits)?;
    let (manifest, origin) = origin_of(current.manifest)?;
    let start = start_text(&folder, id, &origin, limits)?;
    save::save_source(&folder, id, manifest, &start, limits).map(|_| ())
}

/// Removes the variant `id`: its description, its source, a source that was being saved,
/// and the copy of its starting point. These files belong to the variant alone (see the
/// rules of the description), so the original and every other block keep all their files.
/// A block that is no variant is not removed.
///
/// The description goes first: from then on the block is gone, and a file that cannot be
/// removed afterwards belongs to no block. If the description cannot be removed, nothing
/// is.
///
/// `base` is the version of the variant the removal is based on, as for
/// [`write_source`](crate::write_source): a variant changed since is not removed.
///
/// # Errors
///
/// [`BlocksError::UnknownBlock`], [`BlocksError::NotAVariant`], the faults of reading,
/// [`BlocksError::Outdated`], [`BlocksError::Io`] if the description cannot be removed
/// (the variant is still there), and [`BlocksError::LeftOver`] if it was removed but other
/// files of it were not.
pub fn discard_variant(
    root: &Path,
    id: &BlockId,
    base: &str,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let folder = Folder::lock(root, false)?;
    let current = save::based_on(&folder, id, base, limits)?;
    let (manifest, origin) = origin_of(current.manifest)?;
    save::remove_block(
        &folder,
        id,
        &BlockManifest::file_name(id),
        &[manifest.source.file, origin.start_file],
    )
}

/// Removes what [`discard_variant`] left of the variant `id` when it was broken off after the
/// description was gone, and says whether there was anything. Only a variant has a copy of a
/// starting point, so without one, or with a description, nothing is removed.
///
/// # Errors
///
/// [`BlocksError::Io`] and [`BlocksError::Busy`] if the folder cannot be changed, and
/// [`BlocksError::LeftOver`] if some of the files are still there; it can be tried again.
pub fn discard_remains(root: &Path, id: &BlockId) -> Result<bool, BlocksError> {
    let folder = Folder::lock(root, false)?;
    let manifest_file = BlockManifest::file_name(id);
    if folder.taken(&manifest_file) {
        return Ok(false);
    }
    let mut found = false;
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        let start = names::start(id, language);
        if folder.taken(&start) {
            found = true;
            let files = [names::source(id, language), start];
            save::remove_block(&folder, id, &manifest_file, &files)?;
        }
    }
    Ok(found)
}
