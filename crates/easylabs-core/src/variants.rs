//! Variants of the blocks of a project: a copy of a block under a new id that can be
//! changed, compared with the block it was made from, and discarded again.
//!
//! A variant has the form of its original. A block with a description
//! (`blocks/<id>.block.json`) gives a variant of `easylabs-blocks`, whose description names
//! the original and which keeps a copy of its starting point. A formula in one file gives the
//! block file `blocks/<id>.toml` together with the file `blocks/<id>.toml.origin`, which names
//! the block it was made from and its checksum; the worker reads only the first, the second is
//! the core's own record. Only a block that names an original counts as a variant, so
//! discarding never removes a block the user wrote.

use crate::{
    Core, CoreError, Project,
    own_blocks::{block_limits, described_twice, description_path, read_described},
    project::{list, write_new},
    project_blocks::{BLOCKS_FOLDER, BlockFile, block_file_path},
};
use easylabs_api::Registry;
use easylabs_blocks::{
    BlocksError, Created, MANIFEST_SUFFIX, OriginCheck, OriginDoubt, OriginPlace, Original,
    Replicas, SourceDiff, accept_source, block_version, check_own_id, diff_lines,
};
use easylabs_ir::{
    BlockId, Graph, JsonFile, LeftOver, Limits, PathError, ReadError, Recipe, SCHEMA_VERSION,
    check_identifier, fingerprint, read_in_project, read_toml, resolve_in_project,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// The most numbers tried for a variant of one block: a bound of its own, the same in every
/// profile, since the limits of the free profile bound nothing.
const MOST_VARIANTS: u64 = 4_096;

/// The end of the name of the file that records the origin of a variant.
pub const ORIGIN_SUFFIX: &str = ".origin";

/// A variant that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantMade {
    /// The id of the variant.
    pub block: BlockId,
    /// The block it was made from.
    pub origin: BlockId,
    /// The file that holds its source, inside the project: `blocks/<id>.toml`, or
    /// `blocks/<id>.formula` or `.rhai` for a variant with a description.
    pub file: String,
    /// The temporary files of the writes that could not be removed, named by their path
    /// inside the project. The variant is complete; [`easylabs_ir::remove_left_over`] removes
    /// them later. Usually empty.
    pub left_over: Vec<LeftOver>,
}

/// The source of a block of a project, read and not compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockText {
    /// The file that holds it, inside the project.
    pub file: String,
    /// The formula or the script.
    pub text: String,
}

/// How a variant differs from the block it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantChanges {
    /// The block it was made from.
    pub origin: BlockId,
    /// The lines of both sources.
    pub diff: SourceDiff,
    /// Whether the old side of [`VariantChanges::diff`] is the source of that block.
    pub check: OriginCheck,
    /// Whether the old side is that block as it is now, although it changed since the variant
    /// was made. A variant with a description keeps a copy of its starting point and is
    /// always compared with that; a variant in one file keeps none.
    pub against_changed_origin: bool,
}

/// The content of an origin file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OriginFile {
    schema_version: u32,
    /// The block the variant was made from.
    origin: BlockId,
    /// The checksum of the block file it was copied from.
    origin_sha256: String,
}

impl Core {
    /// Copies the block `block` of `project` into a new block that can be changed,
    /// `<block>_variant_<n>` with the smallest free `n`, in the form of the original. A block
    /// called like one of EasyLabs, `std.<name>`, gives `my.<name>_variant_<n>`.
    ///
    /// Only a block of the project has a source a variant can start from; a block of the
    /// engine is computed by the engine itself and is refused. No existing file is
    /// replaced, and a folder open for reading only is not changed.
    pub fn create_variant(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<VariantMade, CoreError> {
        self.create_variant_in(project, block)
            .map_err(self.within(project))
    }

    fn create_variant_in(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<VariantMade, CoreError> {
        let (project, limits) = self.writable(project)?;
        let root = &project.folder;
        let source_file = block_file_path(block);
        check_identifier(block.as_str(), limits.graph.max_identifier_bytes).map_err(|fault| {
            CoreError::Invalid {
                what: format!(
                    "the block id \"{}\"",
                    easylabs_ir::printable(block.as_str())
                ),
                reason: fault.to_string(),
            }
        })?;
        if exists(root, &description_path(block), &limits)? {
            if project.blocks.contains(&source_file) {
                return Err(described_twice(block));
            }
            return write_described_variant(root, &limits, block);
        }
        if !project.blocks.contains(&source_file) {
            return Err(CoreError::Invalid {
                what: format!("the block \"{}\"", block.as_str()),
                reason: format!(
                    "the project has no file {source_file} and no file {}; only a block of \
                     the project has a source to copy, a block of the engine has none",
                    description_path(block)
                ),
            });
        }
        let bytes = read_in_project(
            root,
            &source_file,
            limits.graph.max_text_bytes,
            limits.files.max_file_bytes,
        )?;
        let text = String::from_utf8(bytes.clone()).map_err(|_| CoreError::BlockFile {
            file: source_file.clone(),
            reason: "it is not UTF-8 text".to_owned(),
            node: None,
        })?;
        let original = BlockFile::from_toml(&text, &source_file, &limits)?;
        let origin = OriginFile {
            schema_version: SCHEMA_VERSION,
            origin: block.clone(),
            origin_sha256: fingerprint(&bytes),
        };
        let origin_text = toml::to_string(&origin).map_err(|error| CoreError::Invalid {
            what: "the origin of the variant".to_owned(),
            reason: error.to_string(),
        })?;
        let mut left_over = Vec::new();
        let made = write_variant(
            root,
            &limits,
            block,
            &original,
            &origin_text,
            &mut left_over,
        );
        // A temporary file that went meanwhile is not named any more.
        left_over.retain(|left| fs::symlink_metadata(&left.path).is_ok());
        match made {
            Ok((id, file)) => Ok(VariantMade {
                block: id,
                origin: block.clone(),
                file,
                left_over,
            }),
            Err(error) => Err(error.leaving(left_over)),
        }
    }

    /// Removes the variant `block` of `project` with every file of it.
    ///
    /// Only a variant made by [`create_variant`](Self::create_variant) is removed, never
    /// another block, and not while a graph or a recipe of the project uses it. Runs keep
    /// their own copies of the blocks they used, so no run loses anything. What a discarding
    /// that was broken off left of a variant is removed as well, whatever still names it.
    pub fn discard_variant(&self, project: &Project, block: &BlockId) -> Result<(), CoreError> {
        self.discard_variant_in(project, block)
            .map_err(self.within(project))
    }

    fn discard_variant_in(&self, project: &Project, block: &BlockId) -> Result<(), CoreError> {
        let (project, limits) = self.writable(project)?;
        let root = &project.folder;
        check_identifier(block.as_str(), limits.graph.max_identifier_bytes).map_err(|fault| {
            CoreError::Invalid {
                what: format!(
                    "the block id \"{}\"",
                    easylabs_ir::printable(block.as_str())
                ),
                reason: fault.to_string(),
            }
        })?;
        if exists(root, &description_path(block), &limits)? {
            let bounds = block_limits(&limits);
            let described = read_described(root, block, &limits)?;
            if described
                .and_then(|block| block.manifest)
                .is_some_and(|manifest| manifest.origin.is_none())
            {
                return Err(BlocksError::NotAVariant {
                    block: block.clone(),
                }
                .into());
            }
            refuse_while_used(&project, block, &limits)?;
            let version = block_version(root, block, &bounds)?;
            return Ok(easylabs_blocks::discard_variant(
                root, block, &version, &bounds,
            )?);
        }
        let file = block_file_path(block);
        let origin_path = format!("{file}{ORIGIN_SUFFIX}");
        let not_variant = || CoreError::Invalid {
            what: format!("the block \"{}\"", block.as_str()),
            reason: "it is not a variant made in this project; only variants are discarded"
                .to_owned(),
        };
        // Without the block file the block is gone, and what is left is of a variant whose
        // discarding was broken off.
        let block_is_gone = !exists(root, &file, &limits)?;
        if block_is_gone && easylabs_blocks::discard_remains(root, block)? {
            return Ok(());
        }
        let as_made = block_is_gone || regular_file(root, &file, &limits)?;
        if !as_made || !regular_file(root, &origin_path, &limits)? {
            return Err(not_variant());
        }
        let origin_bytes = read_in_project(
            root,
            &origin_path,
            limits.graph.max_text_bytes,
            limits.files.max_file_bytes,
        )?;
        let readable = std::str::from_utf8(&origin_bytes)
            .ok()
            .and_then(|text| read_toml::<OriginFile>(text).ok());
        if readable.is_none() {
            return Err(not_variant());
        }
        if !block_is_gone {
            refuse_while_used(&project, block, &limits)?;
        }
        // The origin last: it tells a later try that the block was a variant.
        for relative in [&file, &origin_path] {
            let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if easylabs_ir::nothing_at(&path, &error) => {}
                Err(error) => {
                    return Err(CoreError::Invalid {
                        what: format!("the file \"{relative}\""),
                        reason: format!("it could not be removed: {error}"),
                    });
                }
            }
        }
        Ok(())
    }

    /// The block the variant `block` of `project` was made from; `None` if `block` is not
    /// a variant made by [`create_variant`](Self::create_variant) or its origin file cannot
    /// be read. The folder is opened again, so its limits are those it has now, not those
    /// of the value given.
    pub fn variant_origin(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<Option<BlockId>, CoreError> {
        self.variant_origin_in(project, block)
            .map_err(self.within(project))
    }

    fn variant_origin_in(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<Option<BlockId>, CoreError> {
        let project = self.open_project(&project.folder)?;
        let limits = project.limits;
        if check_identifier(block.as_str(), limits.graph.max_identifier_bytes).is_err() {
            return Ok(None);
        }
        if exists(&project.folder, &description_path(block), &limits)? {
            return Ok(read_described(&project.folder, block, &limits)?
                .and_then(|block| block.manifest)
                .and_then(|manifest| manifest.origin)
                .map(|origin| origin.block));
        }
        Ok(origin_file(&project.folder, block, &limits)?.map(|file| file.origin))
    }

    /// The source of the block `block` of `project`, as its file holds it now; `None` if the
    /// project has no such block or its source cannot be read, which
    /// [`blocks`](Self::blocks) says. Nothing of it is compiled, so this also answers for a
    /// folder open for reading only.
    pub fn block_text(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<Option<BlockText>, CoreError> {
        self.block_text_in(project, block)
            .map_err(self.within(project))
    }

    fn block_text_in(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<Option<BlockText>, CoreError> {
        let (root, limits) = (&project.folder, &project.limits);
        if check_identifier(block.as_str(), limits.graph.max_identifier_bytes).is_err() {
            return Ok(None);
        }
        if exists(root, &description_path(block), limits)? {
            let read = read_described(root, block, limits)?;
            return Ok(read.and_then(|block| {
                Some(BlockText {
                    file: block.source_file?,
                    text: block.source?,
                })
            }));
        }
        let file = block_file_path(block);
        Ok(
            formula_of(root, block, limits)?.map(|(formula, _)| BlockText {
                file,
                text: formula.source,
            }),
        )
    }

    /// How the variant `block` of `project` differs from the block it was made from. Nothing
    /// is compiled.
    pub fn variant_changes(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<VariantChanges, CoreError> {
        self.variant_changes_in(project, block)
            .map_err(self.within(project))
    }

    fn variant_changes_in(
        &self,
        project: &Project,
        block: &BlockId,
    ) -> Result<VariantChanges, CoreError> {
        let (root, limits) = (&project.folder, &project.limits);
        let not_variant = || BlocksError::NotAVariant {
            block: block.clone(),
        };
        check_identifier(block.as_str(), limits.graph.max_identifier_bytes)
            .map_err(|_| not_variant())?;
        let bounds = block_limits(limits);
        if exists(root, &description_path(block), limits)? {
            let origin = read_described(root, block, limits)?
                .and_then(|block| block.manifest)
                .and_then(|manifest| manifest.origin)
                .ok_or_else(not_variant)?;
            // No block of the engine has a source or a replica to hold a variant to.
            let compared = easylabs_blocks::variant_diff(
                root,
                block,
                &bounds,
                &Registry::new(),
                &Replicas::new(),
            )?;
            return Ok(VariantChanges {
                origin: origin.block,
                diff: compared.diff,
                check: compared.origin,
                against_changed_origin: false,
            });
        }
        let recorded = origin_file(root, block, limits)?.ok_or_else(not_variant)?;
        let (variant, _) = formula_of(root, block, limits)?.ok_or_else(not_variant)?;
        let Some((original, sha256)) = formula_of(root, &recorded.origin, limits)? else {
            return Err(CoreError::Invalid {
                what: format!("the difference of the variant \"{}\"", block.as_str()),
                reason: format!(
                    "the block it was made from, \"{}\", is no longer in the project, and a \
                     variant in one file keeps no copy of it",
                    easylabs_ir::printable(recorded.origin.as_str())
                ),
            });
        };
        let unchanged = sha256 == recorded.origin_sha256;
        Ok(VariantChanges {
            origin: recorded.origin,
            diff: diff_lines(&original.source, &variant.source, bounds.max_diff_work),
            check: if unchanged {
                OriginCheck::Confirmed {
                    place: OriginPlace::Project,
                    other_params: Vec::new(),
                }
            } else {
                OriginCheck::NotConfirmed {
                    reason: OriginDoubt::OtherSource,
                }
            },
            against_changed_origin: !unchanged,
        })
    }

    /// Takes the sources of the blocks of `project` that an editor changed into their
    /// descriptions, so that they can be checked and used as they are now, and returns those
    /// blocks. Only in a project the user allowed: there an edited file is the user's own,
    /// while in a folder from elsewhere it is not touched.
    ///
    /// A block with another fault stays as it is; [`blocks`](Self::blocks) shows it.
    pub fn accept_edited_blocks(&self, project: &Project) -> Result<Vec<BlockId>, CoreError> {
        self.accept_edited_in(project).map_err(self.within(project))
    }

    fn accept_edited_in(&self, project: &Project) -> Result<Vec<BlockId>, CoreError> {
        let (project, limits) = self.writable(project)?;
        let bounds = block_limits(&limits);
        let mut accepted = Vec::new();
        for file in list(&project.folder, BLOCKS_FOLDER, MANIFEST_SUFFIX, &limits)? {
            let id = file
                .strip_prefix(BLOCKS_FOLDER)
                .and_then(|name| name.strip_prefix('/'))
                .and_then(|name| name.strip_suffix(MANIFEST_SUFFIX))
                .map(BlockId::new);
            let Some(id) = id else { continue };
            match accept_source(&project.folder, &id, &bounds) {
                Ok(true) => accepted.push(id),
                Ok(false) => {}
                Err(
                    error @ (BlocksError::Write { .. }
                    | BlocksError::Busy { .. }
                    | BlocksError::OverLoadBudget { .. }),
                ) => return Err(error.into()),
                Err(_) => {}
            }
        }
        Ok(accepted)
    }

    /// A mark of the files in the folder `blocks` of `project` that differs once one of them
    /// was made, changed or removed. It is taken from their names, sizes and times alone, so
    /// a window can ask often and read the blocks again only when it differs.
    pub fn blocks_mark(&self, project: &Project) -> Result<String, CoreError> {
        blocks_mark(project).map_err(self.within(project))
    }
}

/// See [`Core::blocks_mark`]. Files whose name starts with a dot are those of a change that
/// is being made.
fn blocks_mark(project: &Project) -> Result<String, CoreError> {
    let limits = &project.limits;
    let folder = resolve_in_project(&project.folder, BLOCKS_FOLDER, limits.graph.max_text_bytes)?;
    let failed = |error: &std::io::Error| CoreError::io("reading the folder", &folder, error);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(String::new()),
        Err(error) => return Err(failed(&error)),
    };
    // A block has a few files at most; what lies beyond is not looked at.
    let most = limits.files.max_entries.saturating_mul(8);
    let mut seen = Vec::new();
    for entry in entries.take(most) {
        let entry = entry.map_err(|error| failed(&error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // A file that goes while it is looked at is one that is gone at the next look.
        let Ok(found) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let changed = found
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        seen.push(format!("{name}\n{}\n{changed}\n", found.len()));
    }
    seen.sort();
    Ok(fingerprint(seen.concat().as_bytes()))
}

/// The origin file of the variant `block` in one file, if it has one that can be read.
fn origin_file(
    root: &Path,
    block: &BlockId,
    limits: &Limits,
) -> Result<Option<OriginFile>, CoreError> {
    let origin_path = format!("{}{ORIGIN_SUFFIX}", block_file_path(block));
    if !regular_file(root, &origin_path, limits)? {
        return Ok(None);
    }
    let bytes = read_in_project(
        root,
        &origin_path,
        limits.graph.max_text_bytes,
        limits.files.max_file_bytes,
    )?;
    Ok(std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| read_toml::<OriginFile>(text).ok()))
}

/// The formula in one file that describes `block`, with the checksum of the file, if there is
/// one that can be read.
fn formula_of(
    root: &Path,
    block: &BlockId,
    limits: &Limits,
) -> Result<Option<(BlockFile, String)>, CoreError> {
    let file = block_file_path(block);
    if check_identifier(block.as_str(), limits.graph.max_identifier_bytes).is_err()
        || !regular_file(root, &file, limits)?
    {
        return Ok(None);
    }
    let bytes = read_in_project(
        root,
        &file,
        limits.graph.max_text_bytes,
        limits.files.max_file_bytes,
    )?;
    let read = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| BlockFile::from_toml(text, &file, limits).ok());
    Ok(read.map(|block| (block, fingerprint(&bytes))))
}

/// Refuses to remove `block` while a graph or a recipe of `project` uses it.
fn refuse_while_used(project: &Project, block: &BlockId, limits: &Limits) -> Result<(), CoreError> {
    let read = |file: &str| {
        let read = read_in_project(
            &project.folder,
            file,
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        );
        // A file that cannot be read cannot say whether it uses the block; it is not a
        // reason to keep it, and the check of that file reports its problem.
        match read {
            Err(PathError::Read(ReadError::TooLarge { .. })) => Ok(None),
            other => other.map(Some),
        }
    };
    let used = |what: &str, file: &str| CoreError::Invalid {
        what: format!("the variant \"{}\"", block.as_str()),
        reason: format!(
            "the {what} {} uses it; remove it there first",
            easylabs_ir::printable(file)
        ),
    };
    for file in &project.graphs {
        let graph = read(file)?.and_then(|bytes| Graph::from_json(&bytes).ok());
        if graph.is_some_and(|graph| graph.nodes.iter().any(|node| node.block == *block)) {
            return Err(used("graph", file));
        }
    }
    for file in &project.recipes {
        let recipe = read(file)?.and_then(|bytes| Recipe::from_json(&bytes).ok());
        if recipe.is_some_and(|recipe| {
            [&recipe.loss, &recipe.optimizer, &recipe.schedule]
                .iter()
                .any(|used| used.id == *block)
        }) {
            return Err(used("recipe", file));
        }
    }
    Ok(())
}

/// Whether something is at `relative` inside `root`.
fn exists(root: &std::path::Path, relative: &str, limits: &Limits) -> Result<bool, CoreError> {
    let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
    Ok(path.symlink_metadata().is_ok())
}

/// Whether a regular file (no link, no folder) is at `relative` inside `root`.
fn regular_file(
    root: &std::path::Path,
    relative: &str,
    limits: &Limits,
) -> Result<bool, CoreError> {
    let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
    Ok(path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_file()))
}

/// The id of the variant `number` of `block`. A project can come with a block that is called
/// like one of EasyLabs; its variant starts with `my.` instead, since no block made here may
/// carry such an id.
fn variant_id(block: &BlockId, number: u64) -> BlockId {
    let name = block.as_str();
    let own = match (check_own_id(block), name.split_once('.')) {
        (Err(_), Some((_, rest))) if !rest.is_empty() => format!("my.{rest}"),
        (Err(_), _) => "my.block".to_owned(),
        (Ok(()), _) => name.to_owned(),
    };
    BlockId::new(format!("{own}_variant_{number}"))
}

/// The refusal of a variant of `block` for which every name tried is taken.
fn no_free_id(block: &BlockId) -> CoreError {
    CoreError::Invalid {
        what: format!("a variant of \"{}\"", block.as_str()),
        reason: "no free id was found".to_owned(),
    }
}

/// Makes a variant of `block`, which has a description, under the first free number.
fn write_described_variant(
    root: &Path,
    limits: &Limits,
    block: &BlockId,
) -> Result<VariantMade, CoreError> {
    let bounds = block_limits(limits);
    let mut original = Original::from_project(root, block, &bounds)?;
    original.title = format!("{} (variant)", original.title);
    let ids = (1..=MOST_VARIANTS).map(|number| variant_id(block, number));
    // Its id cannot be that of a block of the engine: `block` is none of them.
    let created = under_free_id(root, limits, ids, |id| {
        easylabs_blocks::create_variant(root, &original, id, &bounds, &Registry::new())
    })?
    .ok_or_else(|| no_free_id(block))?;
    Ok(VariantMade {
        file: format!("{BLOCKS_FOLDER}/{}", created.manifest.source.file),
        block: created.manifest.id,
        origin: block.clone(),
        left_over: created.left_over.into_iter().collect(),
    })
}

/// Lets `create` write a block with a description under the first of `ids` that nothing in the
/// project `root` has, neither a block of either form nor a file without one. `None` if every
/// one of them is taken; the first that is too long for `limits` ends the search.
pub(crate) fn under_free_id(
    root: &Path,
    limits: &Limits,
    ids: impl IntoIterator<Item = BlockId>,
    mut create: impl FnMut(&BlockId) -> Result<Created, BlocksError>,
) -> Result<Option<Created>, CoreError> {
    for id in ids {
        if check_identifier(id.as_str(), limits.graph.max_identifier_bytes).is_err() {
            break;
        }
        let file = block_file_path(&id);
        if exists(root, &file, limits)? || exists(root, &format!("{file}{ORIGIN_SUFFIX}"), limits)?
        {
            continue;
        }
        match create(&id) {
            Ok(created) => return Ok(Some(created)),
            Err(
                BlocksError::IdTaken { .. }
                | BlocksError::FileInTheWay { .. }
                | BlocksError::IdCollides { .. },
            ) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(None)
}

/// Writes the origin and the block file of a new variant of `block`, whose block file is
/// `original`, under the first free number. Returns its id and its block file. The
/// temporary files its writes could not remove are added to `left_over`, except those
/// the error it returns names itself.
fn write_variant(
    root: &Path,
    limits: &Limits,
    block: &BlockId,
    original: &BlockFile,
    origin_text: &str,
    left_over: &mut Vec<LeftOver>,
) -> Result<(BlockId, String), CoreError> {
    for number in 1..=MOST_VARIANTS {
        let id = variant_id(block, number);
        if check_identifier(id.as_str(), limits.graph.max_identifier_bytes).is_err() {
            break;
        }
        let file = block_file_path(&id);
        let origin_path = format!("{file}{ORIGIN_SUFFIX}");
        if exists(root, &file, limits)?
            || exists(root, &origin_path, limits)?
            || exists(root, &description_path(&id), limits)?
        {
            continue;
        }
        let variant = BlockFile {
            id: id.clone(),
            title: format!("{} (variant)", original.title),
            ..original.clone()
        };
        let variant_text = toml::to_string(&variant).map_err(|error| CoreError::Invalid {
            what: format!("the variant \"{}\"", id.as_str()),
            reason: error.to_string(),
        })?;
        // The origin first: a block file without it would not count as a variant.
        let origin_written = match write_new(root, &origin_path, origin_text.as_bytes(), limits) {
            Ok((path, left)) => {
                left_over.extend(left);
                path
            }
            // Only a name another writer took meanwhile is a reason to try the next
            // number; any other failure stays the same with every number.
            Err(error @ CoreError::Publish { .. }) if exists(root, &origin_path, limits)? => {
                left_over.extend(error.left_over().into_iter().cloned());
                continue;
            }
            Err(error) => return Err(error),
        };
        match write_new(root, &file, variant_text.as_bytes(), limits) {
            Ok((_, left)) => {
                left_over.extend(left);
                return Ok((id, file));
            }
            Err(error) => {
                let _ = fs::remove_file(&origin_written);
                if matches!(error, CoreError::Publish { .. }) && exists(root, &file, limits)? {
                    left_over.extend(error.left_over().into_iter().cloned());
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(no_free_id(block))
}

#[cfg(test)]
mod tests {
    use crate::{Core, CoreConfig, PROJECT_FILE, WorkerProgram, WorkerTimes};
    use easylabs_ir::{
        BlockId, Hardware, ProjectFile, RequestedProfile, SafetyProfile, TomlFile,
        faults::{FileSystem, on_this_thread},
    };
    use std::{cell::Cell, fs, io::ErrorKind, path::Path, rc::Rc, time::Duration};

    fn core(settings: &Path) -> Core {
        let wait = Duration::from_secs(3);
        Core::new(CoreConfig {
            settings: settings.to_owned(),
            hardware: Hardware { memory_mib: 16_384 },
            worker: WorkerProgram::new("easylabs-worker-that-does-not-exist"),
            times: WorkerTimes {
                greeting: wait,
                answer: wait,
                silence: wait,
                cancel: wait,
                exit: wait,
            },
        })
    }

    /// The names in `blocks/` of the project in `folder`.
    fn block_files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder.join("blocks"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A project can come from anywhere, its origin files too: one nested more deeply than
    /// the stack holds names no origin, and the program goes on.
    #[test]
    fn an_origin_file_nested_too_deeply_is_no_origin() {
        let root = std::env::temp_dir().join(format!(
            "easylabs-core-variant-nested-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("lab");
        let core = core(&root.join("settings"));
        core.create_project(&folder, "lab", "tiny-bytes").unwrap();
        fs::create_dir_all(folder.join("blocks")).unwrap();
        fs::write(
            folder.join("blocks/double.toml"),
            "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
             summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
        )
        .unwrap();
        let name = vec!["a"; 20].join(".");
        let nested = format!(
            "schema_version = 1\nz = {}1{}",
            format!("{{{name} = ").repeat(70),
            "}".repeat(70)
        );
        fs::write(folder.join("blocks/double.toml.origin"), nested).unwrap();
        let project = core.open_project(&folder).unwrap();
        let double = BlockId::new("double");
        assert!(core.discard_variant(&project, &double).is_err());
        assert!(folder.join("blocks/double.toml").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_write_that_fails_for_another_reason_than_a_taken_name_is_not_tried_again() {
        let root = std::env::temp_dir().join(format!(
            "easylabs-core-variant-faults-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let settings = root.join("settings");
        let folder = root.join("lab");
        let core = core(&settings);
        core.create_project(&folder, "lab", "tiny-bytes").unwrap();
        fs::create_dir_all(folder.join("blocks")).unwrap();
        fs::write(
            folder.join("blocks/double.toml"),
            "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
             summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
        )
        .unwrap();
        // In every profile, the free one included: its limits bound no loop.
        for profile in [SafetyProfile::Learning, SafetyProfile::Free] {
            let path = folder.join(PROJECT_FILE);
            let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
            file.safety_profile = RequestedProfile::new(profile);
            fs::write(&path, file.to_toml().unwrap()).unwrap();
            let project = core.trust_project(&folder, profile).unwrap();
            assert_eq!(project.effective.profile(), Some(profile));
            for kind in [ErrorKind::Unsupported, ErrorKind::PermissionDenied] {
                // No way to give a new file its name works: neither the hard link nor the
                // renames a file system without hard links takes instead.
                let links = Rc::new(Cell::new(0_u32));
                let counted = Rc::clone(&links);
                let no_name = FileSystem {
                    link: Box::new(move |_, _| {
                        counted.set(counted.get() + 1);
                        Err(kind.into())
                    }),
                    rename_free: Box::new(move |_, _| Err(kind.into())),
                    rename: Box::new(move |_, _| Err(kind.into())),
                    ..FileSystem::default()
                };
                let made = on_this_thread(no_name, || {
                    core.create_variant(&project, &BlockId::new("double"))
                });
                let tried = links.get();
                let error = made.unwrap_err();
                assert_eq!(error.code(), "EL-CORE-008", "{profile:?} {kind:?}: {error}");
                assert_eq!(tried, 1, "{profile:?} {kind:?}: tried {tried} times");
                assert_eq!(
                    block_files(&folder),
                    ["double.toml"],
                    "{profile:?} {kind:?}"
                );
            }
        }
        // Without the fault the variant is made, so nothing else was in the way.
        let project = core.open_project(&folder).unwrap();
        core.create_variant(&project, &BlockId::new("double"))
            .unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
