//! Writing a new block into a project, and reading the files of one.

use crate::{
    BlockLimits, BlockManifest, BlocksError, ExampleFile, InputFile, MANIFEST_SUFFIX, OriginFile,
    OutputFile, ParamFile, SourceLanguage, SourceRef,
    build::{FORMULA_INPUT, FORMULA_OUTPUT},
    names,
    paths::{self, Folder, Found},
    project::manifest_names,
    room,
    rules::{Rules, check_manifest},
    save,
    text::shown_text,
};
use easylabs_api::{BlockKind, InputSource, Registry};
use easylabs_ir::{BlockId, LeftOver, SCHEMA_VERSION, file_name_key, fingerprint};
use std::path::Path;

/// A block to be written into a project.
#[derive(Debug, Clone, PartialEq)]
pub struct NewBlock {
    /// The id; it has to be free in the project and in the registry.
    pub id: BlockId,
    /// The kind.
    pub kind: BlockKind,
    /// A short name for people.
    pub title: String,
    /// What the block does, in everyday language.
    pub summary: String,
    /// The language of the source.
    pub language: SourceLanguage,
    /// The source text.
    pub source: String,
    /// The parameters. For a formula that can be read, they are taken from the formula;
    /// only the range and "advanced" of a parameter of the same name are kept from here.
    pub params: Vec<ParamFile>,
    /// The inputs of a layer. A layer formula gets `x` if this is empty.
    pub inputs: Vec<InputFile>,
    /// The outputs of a layer. A layer formula gets `out` if this is empty.
    pub outputs: Vec<OutputFile>,
    /// The example of the acceptance check; a script needs one.
    pub example: Option<ExampleFile>,
}

/// What writing a new block did.
#[derive(Debug, Clone, PartialEq)]
pub struct Created {
    /// The description of the new block.
    pub manifest: BlockManifest,
    /// The temporary file of the description, if it could not be removed once the block
    /// was written, named by its path inside the project. The block is whole and
    /// loads all the same; the next change of the block removes the file, and so does
    /// [`easylabs_ir::remove_left_over`]. Usually `None`.
    pub left_over: Option<LeftOver>,
}

/// Writes a new block into the project at `root`: its source as `blocks/<id>.formula` or
/// `blocks/<id>.rhai`, and its description as `blocks/<id>.block.json`.
///
/// The source does not have to compile: a block in progress is written and shows its fault
/// when the project is loaded. The description has to follow the rules of the format.
///
/// The block is created whole or not at all: the source is written under a name only this
/// call uses first, the description last, and only then does the source get its name. If
/// this function returns an error, the project has no new block (a fault whose outcome
/// cannot be told because the description cannot be read back excepted). A file of the new
/// block that no description names is never replaced, also not one that someone saves while
/// the block is made: then the block is taken back. Of two windows that make a block of the
/// same name at the same moment, one makes it whole and the other gets an error.
///
/// Returns the description, and the temporary file of the description if it could not be
/// removed ([`Created::left_over`]).
///
/// # Errors
///
/// [`BlocksError::IdTaken`] if `taken` (the registry of built-in blocks) or the project
/// has the id; [`BlocksError::ReservedId`] if the id starts with `std.`, as only those of
/// the built-in blocks do; [`BlocksError::FileInTheWay`] if a file of the new block is
/// there already; [`BlocksError::Invalid`] for a description that breaks a rule;
/// [`BlocksError::Write`] if a file cannot be written.
pub fn create_block(
    root: &Path,
    block: &NewBlock,
    limits: &BlockLimits,
    taken: &Registry,
) -> Result<Created, BlocksError> {
    write_new(root, block, None, limits, taken)
}

/// Writes a new block, and for a variant its origin with the text of the copy of its
/// starting point. The description is written last: until then the block does not exist.
pub(crate) fn write_new(
    root: &Path,
    block: &NewBlock,
    start: Option<(OriginFile, &str)>,
    limits: &BlockLimits,
    taken: &Registry,
) -> Result<Created, BlocksError> {
    let file = BlockManifest::file_name(&block.id);
    let rules = Rules {
        file: &paths::shown(&file),
        limits,
    };
    rules.identifier("id", block.id.as_str())?;
    if taken.get(&block.id).is_some() {
        return Err(BlocksError::IdTaken {
            block: block.id.clone(),
            place: "a registered block",
        });
    }
    names::check_own_id(&block.id)?;
    let source_file = names::source(&block.id, block.language);
    rules.file_name(&file)?;
    rules.file_name(&source_file)?;
    let mut manifest = BlockManifest {
        schema_version: SCHEMA_VERSION,
        id: block.id.clone(),
        kind: block.kind,
        title: block.title.clone(),
        summary: block.summary.clone(),
        source: SourceRef {
            language: block.language,
            file: source_file.clone(),
            sha256: fingerprint(block.source.as_bytes()),
        },
        params: block.params.clone(),
        inputs: block.inputs.clone(),
        outputs: block.outputs.clone(),
        example: block.example.clone(),
        origin: start.as_ref().map(|(origin, _)| origin.clone()),
    };
    if block.language == SourceLanguage::Formula {
        follow_formula(&mut manifest, &block.source, limits);
        if block.kind == BlockKind::Layer
            && manifest.inputs.is_empty()
            && manifest.outputs.is_empty()
        {
            manifest.inputs = vec![InputFile {
                name: FORMULA_INPUT.to_owned(),
                summary: "The tensor the formula is applied to.".to_owned(),
                from: InputSource::Node,
            }];
            manifest.outputs = vec![OutputFile {
                name: FORMULA_OUTPUT.to_owned(),
                summary: "The result, in the shape of the input.".to_owned(),
            }];
        }
    }
    check_manifest(&manifest, rules.file, Some(block.id.as_str()), limits)?;
    within_file_limit(&rules, "source", block.source.len(), limits)?;
    let mut files = vec![(source_file.as_str(), block.source.as_str())];
    if let Some((origin, start)) = &start {
        within_file_limit(&rules, "origin", start.len(), limits)?;
        files.insert(0, (origin.start_file.as_str(), *start));
    }
    let bytes = manifest.to_json()?;
    readable(&manifest, &bytes, &rules, limits)?;
    // From here on the project is looked at and changed under the lock of a change.
    let folder = Folder::lock(root, true)?;
    unique_in_any_case(&folder, &block.id, limits)?;
    free(&folder, &block.id)?;
    room_for_one_more(&folder, limits)?;
    room::check(&folder, &manifest, &file, &bytes, &block.source, limits)?;
    let left_over = save::create_files(&folder, &block.id, &files, &file, &bytes, limits)?;
    Ok(Created {
        manifest,
        left_over,
    })
}

/// Refuses a description the project could not read back under `limits`: longer than a
/// file may be, or not read as the same description.
pub(crate) fn readable(
    manifest: &BlockManifest,
    bytes: &[u8],
    rules: &Rules<'_>,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    within_file_limit(rules, "(whole file)", bytes.len(), limits)?;
    let read = BlockManifest::from_json(bytes, rules.file)?;
    check_manifest(&read, rules.file, Some(manifest.id.as_str()), limits)?;
    if &read != manifest {
        return Err(rules.invalid(
            "(whole file)",
            "it does not read back as the description that was written",
        ));
    }
    Ok(())
}

/// Refuses an id that differs from the id of a block of the project in case only: on
/// Windows and macOS, where file names do not differ by case, both would have the same files.
fn unique_in_any_case(
    folder: &Folder,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let key = file_name_key(id.as_str());
    let names = manifest_names(folder, limits.max_blocks.saturating_add(1))?;
    let other = names
        .iter()
        .filter_map(|name| name.strip_suffix(MANIFEST_SUFFIX))
        .find(|other| *other != id.as_str() && file_name_key(other) == key);
    match other {
        Some(other) => Err(BlocksError::IdCollides {
            block: id.clone(),
            other: BlockId::new(other),
        }),
        None => Ok(()),
    }
}

/// Refuses a new block if the project holds as many as it may already.
fn room_for_one_more(folder: &Folder, limits: &BlockLimits) -> Result<(), BlocksError> {
    let count = manifest_names(folder, limits.max_blocks)?.len();
    if count >= limits.max_blocks {
        return Err(BlocksError::TooManyBlocks {
            found: count.saturating_add(1),
            limit: limits.max_blocks,
        });
    }
    Ok(())
}

/// Refuses an id the project uses, and a file with the name of a file of the block `id`
/// that no description names: it is not replaced, because it could be someone's work.
pub(crate) fn free(folder: &Folder, id: &BlockId) -> Result<(), BlocksError> {
    let manifest = BlockManifest::file_name(id);
    if folder.taken(&manifest) {
        return Err(BlocksError::IdTaken {
            block: id.clone(),
            place: "a block of the project",
        });
    }
    // A file `<name>.next` belongs to the writing of `<name>` and is replaced by the next
    // save.
    let in_the_way = names::all(id)
        .into_iter()
        .find(|name| !names::is_pending(name) && folder.taken(name));
    match in_the_way {
        Some(name) => Err(BlocksError::FileInTheWay {
            block: id.clone(),
            file: paths::shown(&name),
        }),
        None => Ok(()),
    }
}

/// Refuses a text longer than the largest file of the project.
pub(crate) fn within_file_limit(
    rules: &Rules<'_>,
    field: &str,
    length: usize,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    if u64::try_from(length)
        .ok()
        .is_none_or(|length| length > limits.max_file_bytes)
    {
        return Err(rules.invalid(
            field,
            format!(
                "it is {length} bytes long, the limit is {}",
                limits.max_file_bytes
            ),
        ));
    }
    Ok(())
}

/// Takes the parameters of a formula that can be read into the description: names,
/// kinds, defaults and sentences from the formula, range and "advanced" from a parameter
/// of the same name already described. A formula that cannot be read changes nothing.
pub(crate) fn follow_formula(manifest: &mut BlockManifest, source: &str, limits: &BlockLimits) {
    let Ok(formula) = easylabs_formula::compile(source, manifest.kind, &limits.formula) else {
        return;
    };
    manifest.params = formula
        .params()
        .iter()
        .map(|spec| {
            let mut param = ParamFile::from(spec);
            // A comment may hold what no description may: a tab, a space that does not break.
            // It must not keep the block from being saved.
            param.summary = match shown_text(&param.summary, limits.max_text_bytes) {
                empty if empty.is_empty() => {
                    format!("The parameter \"{}\" of the formula.", spec.name)
                }
                summary => summary,
            };
            if let Some(before) = manifest
                .params
                .iter()
                .find(|before| before.name == spec.name)
            {
                param.range = before.range;
                param.advanced = before.advanced;
            }
            param
        })
        .collect();
}

/// Reads and checks the description of the block `id` of the project.
///
/// # Errors
///
/// [`BlocksError::UnknownBlock`] if there is none, and every fault of reading it.
pub(crate) fn read_manifest(
    folder: &Folder,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<BlockManifest, BlocksError> {
    read_manifest_bytes(folder, id, limits).map(|(manifest, _)| manifest)
}

/// Reads and checks the description of the block `id`, and hands out its bytes too.
pub(crate) fn read_manifest_bytes(
    folder: &Folder,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<(BlockManifest, Vec<u8>), BlocksError> {
    let file = BlockManifest::file_name(id);
    let shown = paths::shown(&file);
    let rules = Rules {
        file: &shown,
        limits,
    };
    rules.identifier("id", id.as_str())?;
    rules.file_name(&file)?;
    let bytes = match folder.read_file(&file, limits.max_file_bytes)? {
        Found::Bytes(bytes) => bytes,
        Found::Missing => return Err(BlocksError::UnknownBlock { block: id.clone() }),
    };
    let manifest = BlockManifest::from_json(&bytes, &shown)?;
    check_manifest(&manifest, &shown, Some(id.as_str()), limits)?;
    Ok((manifest, bytes))
}

/// Reads the source of a block and checks it against the checksum of its description.
pub(crate) fn read_source(
    folder: &Folder,
    manifest: &BlockManifest,
    limits: &BlockLimits,
) -> Result<String, BlocksError> {
    let read = save::read_named(
        folder,
        &manifest.id,
        &manifest.source.file,
        &manifest.source.sha256,
        limits.max_file_bytes,
        &mut paths::Budget::unbounded(),
    )?;
    if read.sha256 != manifest.source.sha256 {
        return Err(BlocksError::SourceChanged {
            block: manifest.id.clone(),
            file: paths::shown(&read.file),
            expected: manifest.source.sha256.clone(),
            found: read.sha256,
        });
    }
    Ok(read.text)
}
