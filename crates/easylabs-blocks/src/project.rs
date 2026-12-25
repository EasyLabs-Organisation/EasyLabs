//! Loading the blocks of a project folder, entering them into a registry, and listing the
//! sources a run uses.

use crate::{
    BlockLimits, BlockManifest, BlockState, BlocksError, DraftReason, LoadedBlock, MANIFEST_SUFFIX,
    Rejection, Trust, approval_fingerprint,
    build::CompiledBlock,
    metered, names,
    paths::{self, Budget, Folder, Found},
    room,
    rules::check_manifest,
    save::{self, version_after},
    watch::{CancelSignal, Meter, Stop, Watch},
};
use easylabs_api::{BlockKind, CheckSettings, GradientCheck, MakeOps, Registry};
use easylabs_ir::{BlockId, BlockSource, file_name_key, fingerprint};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// The blocks of one project folder, each with its state.
#[derive(Debug, Clone, Default)]
pub struct ProjectBlocks {
    blocks: Vec<LoadedBlock>,
}

/// What [`ProjectBlocks::register_into`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegisterReport {
    /// The blocks that were entered, ordered by id.
    pub registered: Vec<BlockId>,
    /// The accepted blocks that were refused, each with the reason.
    pub refused: Vec<(BlockId, BlocksError)>,
}

/// What a run records of one block of the project: both files that decide what the block
/// computes.
///
/// The source alone does not: the defaults and ranges of the parameters of a script, for
/// example, stand in the description only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSource {
    /// The block.
    pub id: BlockId,
    /// The source file as it was read, `blocks/<source file>`: the place of its copy inside
    /// the run folder.
    pub file: String,
    /// The SHA-256 of the source that was checked.
    pub sha256: String,
    /// The description file, `blocks/<id>.block.json`: the place of its copy inside the run
    /// folder.
    pub description_file: String,
    /// The SHA-256 of the description as it was read.
    pub description_sha256: String,
    /// The [`approval_fingerprint`] of the two: one value that differs as soon as either
    /// does.
    pub fingerprint: String,
}

impl RunSource {
    /// The entry of the block for [`RunManifest::blocks`](easylabs_ir::RunManifest::blocks).
    ///
    /// It names the description, not the source. The description states the checksum of
    /// the source, so its own checksum pins both files, and two runs whose blocks differ in
    /// anything never have the same entry. A run folder keeps copies of both files; whoever
    /// reads them checks the description against this entry and the source against the
    /// description.
    pub fn entry(&self) -> BlockSource {
        BlockSource {
            id: self.id.clone(),
            file: self.description_file.clone(),
            sha256: self.description_sha256.clone(),
        }
    }
}

/// Loads every block of the project at `root`.
///
/// Every file `blocks/<id>.block.json` is read, its source is read and compared with the
/// checksum the description states, and, where `trust` allows it, compiled and run through
/// the acceptance check ([`check_block`](easylabs_api::check_block)) with the tensor
/// operations of `make_ops`. A fault in one block becomes the state of that block and never
/// keeps the others from loading. A project without a folder `blocks` has no blocks.
///
/// A block whose id starts with `std.`, in any case of the letters, is read and rejected
/// with [`BlocksError::ReservedId`]: only the blocks that ship with EasyLabs are called so,
/// and a block of a project could pass for one of them.
///
/// All descriptions and sources together are read up to [`BlockLimits::max_load_bytes`];
/// a block whose files go beyond it is rejected with [`BlocksError::LoadBudget`]. The
/// acceptance checks of all blocks together do at most
/// [`BlockLimits::max_load_check_work`]; a block whose check would go beyond it is rejected
/// with [`BlocksError::CheckBudget`].
///
/// # Time
///
/// A load compiles and runs programs of the project, and one check calls a block thousands
/// of times, so a load can take as long as [`BlockLimits::max_load_millis`] says. **Never
/// call it on the thread of a user interface**: give it a thread of its own, or a process
/// of its own as for a training, and keep a clone of `cancel` to end it.
///
/// When the time is over, the blocks accepted so far stay accepted. The one whose check is
/// running and those after it are rejected with [`BlocksError::LoadTime`]; their
/// descriptions and sources are read all the same, so that they can be shown and changed.
/// The time and `cancel` are looked at before a block is compiled and before every run of
/// it, for an optimizer or a schedule before every step. What is under way is finished
/// first: at most the few calls of one run, each as long as
/// [`ScriptLimits::max_call_millis`](easylabs_script::ScriptLimits::max_call_millis) allows.
///
/// # Errors
///
/// Only faults of the whole folder: it cannot be listed, it is a link, or it holds more
/// descriptions than [`BlockLimits::max_blocks`]; and [`BlocksError::LoadCancelled`] if
/// `cancel` was given.
pub fn load_project(
    root: &Path,
    limits: &BlockLimits,
    trust: &Trust,
    make_ops: &mut MakeOps<'_>,
    settings: &CheckSettings,
    cancel: &CancelSignal,
) -> Result<ProjectBlocks, BlocksError> {
    load(root, None, limits, trust, make_ops, settings, cancel)
}

/// Loads the blocks `ids` of the project at `root` as [`load_project`] does, and no other:
/// nothing of the others is read, compiled or run. A block the project does not describe is
/// not in the result.
///
/// # Errors
///
/// As [`load_project`].
pub fn load_blocks(
    root: &Path,
    ids: &[BlockId],
    limits: &BlockLimits,
    trust: &Trust,
    make_ops: &mut MakeOps<'_>,
    settings: &CheckSettings,
    cancel: &CancelSignal,
) -> Result<ProjectBlocks, BlocksError> {
    load(root, Some(ids), limits, trust, make_ops, settings, cancel)
}

/// [`load_project`], or with `only` [`load_blocks`].
fn load(
    root: &Path,
    only: Option<&[BlockId]>,
    limits: &BlockLimits,
    trust: &Trust,
    make_ops: &mut MakeOps<'_>,
    settings: &CheckSettings,
    cancel: &CancelSignal,
) -> Result<ProjectBlocks, BlocksError> {
    let watch = Watch::start(cancel, limits.max_load_millis);
    let folder = Folder::open(root)?;
    if !folder.exists() {
        return Ok(ProjectBlocks::default());
    }
    let mut names = manifest_names(&folder, limits.max_blocks)?;
    let collisions = collisions(&names);
    if let Some(ids) = only {
        names.retain(|name| ids.iter().any(|id| *name == BlockManifest::file_name(id)));
    }
    let mut loader = Loader {
        folder: &folder,
        limits,
        trust,
        make_ops,
        settings,
        budget: Budget::new(limits.max_load_bytes),
        work_left: limits.max_load_check_work,
        watch,
        collisions,
    };
    let mut blocks = Vec::with_capacity(names.len());
    for name in &names {
        if cancel.is_cancelled() {
            break;
        }
        blocks.push(loader.load_one(name));
    }
    // The check of the last block may have been cut short, which says nothing about it.
    if cancel.is_cancelled() {
        return Err(BlocksError::LoadCancelled);
    }
    Ok(ProjectBlocks { blocks })
}

/// The names of the description files of the folder `blocks`, sorted.
///
/// Counting stops at the first name beyond `limit`: then the folder holds too many
/// blocks ([`BlocksError::TooManyBlocks`]), and no more names are kept.
pub(crate) fn manifest_names(folder: &Folder, limit: usize) -> Result<Vec<String>, BlocksError> {
    folder.names(|name| name.ends_with(MANIFEST_SUFFIX), limit)
}

/// The description files of `names` whose id differs from the id of another one in case
/// only, each with that other id. On Windows and macOS, where file names do not differ by
/// case, the files of such blocks would be the same files, so none of them is loaded.
pub(crate) fn collisions(names: &[String]) -> BTreeMap<String, BlockId> {
    let id = |name: &str| {
        name.strip_suffix(MANIFEST_SUFFIX)
            .unwrap_or(name)
            .to_owned()
    };
    let mut by_key: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for name in names {
        by_key
            .entry(file_name_key(&id(name)))
            .or_default()
            .push(name);
    }
    let mut found = BTreeMap::new();
    for group in by_key.values().filter(|group| group.len() > 1) {
        for (index, name) in group.iter().enumerate() {
            let other = group[usize::from(index == 0)];
            found.insert((*name).clone(), BlockId::new(id(other)));
        }
    }
    found
}

/// What one load of a project works with.
struct Loader<'a, 'o> {
    folder: &'a Folder,
    limits: &'a BlockLimits,
    trust: &'a Trust,
    make_ops: &'a mut MakeOps<'o>,
    settings: &'a CheckSettings,
    /// What is left of the bytes the load may read.
    budget: Budget,
    /// What is left of the work the acceptance checks of the load may do.
    work_left: u64,
    /// The time of the load and the signal that ends it.
    watch: Watch,
    /// The descriptions whose id differs from another one in case only; see [`collisions`].
    collisions: BTreeMap<String, BlockId>,
}

impl Loader<'_, '_> {
    /// Loads the block described in the file `name`.
    fn load_one(&mut self, name: &str) -> LoadedBlock {
        let id = name.strip_suffix(MANIFEST_SUFFIX).unwrap_or(name);
        let mut loaded = LoadedBlock {
            id: BlockId::new(id),
            manifest_file: paths::shown(name),
            manifest_sha256: None,
            manifest: None,
            source: None,
            source_sha256: None,
            source_file: None,
            approval_fingerprint: None,
            version: None,
            state: BlockState::Draft {
                reason: DraftReason::NotApproved,
            },
            compiled: None,
        };
        loaded.state = match self.fill(&mut loaded, name) {
            Ok(state) => state,
            Err(error) => BlockState::Rejected {
                rejection: Rejection::from(&error),
            },
        };
        loaded
    }

    /// Reads, compiles and checks the block of `loaded`, filling in what it found on the
    /// way.
    fn fill(&mut self, loaded: &mut LoadedBlock, name: &str) -> Result<BlockState, BlocksError> {
        if let Some(other) = self.collisions.get(name) {
            return Err(BlocksError::IdCollides {
                block: loaded.id.clone(),
                other: other.clone(),
            });
        }
        let (folder, limits) = (self.folder, self.limits);
        let max = limits.max_file_bytes;
        let bytes = match folder.read_file_in(name, max, &mut self.budget)? {
            Found::Bytes(bytes) => bytes,
            Found::Missing => {
                return Err(BlocksError::Io {
                    path: loaded.manifest_file.clone(),
                    operation: "read",
                    detail: "the file disappeared while the folder was read".to_owned(),
                });
            }
        };
        loaded.manifest_sha256 = Some(fingerprint(&bytes));
        let manifest = BlockManifest::from_json(&bytes, &loaded.manifest_file)?;
        loaded.manifest = Some(manifest.clone());
        check_manifest(
            &manifest,
            &loaded.manifest_file,
            Some(loaded.id.as_str()),
            limits,
        )?;
        let read = save::read_named(
            folder,
            &loaded.id,
            &manifest.source.file,
            &manifest.source.sha256,
            max,
            &mut self.budget,
        );
        // The version a change of the block names: also for a block whose source is
        // missing or was changed elsewhere, so that such a block can be written again.
        loaded.version = version_after(&bytes, &read).ok();
        let read = read?;
        let source_file = paths::shown(&read.file);
        let (text, sha256) = (read.text, read.sha256);
        loaded.source = Some(text.clone());
        loaded.source_sha256 = Some(sha256.clone());
        loaded.source_file = Some(source_file.clone());
        if sha256 != manifest.source.sha256 {
            return Err(BlocksError::SourceChanged {
                block: loaded.id.clone(),
                file: source_file,
                expected: manifest.source.sha256.clone(),
                found: sha256,
            });
        }
        let approved = approval_fingerprint(&bytes, text.as_bytes());
        loaded.approval_fingerprint = Some(approved.clone());
        // Before the trust is asked: nobody should have to decide on a block that can
        // never be used.
        names::check_own_id(&loaded.id)?;
        if let Err(reason) = self.trust.allows(&loaded.id, &approved) {
            return Ok(BlockState::Draft { reason });
        }
        let stopped = |stop: Stop| match stop {
            Stop::Cancelled => BlocksError::LoadCancelled,
            Stop::Time => BlocksError::LoadTime {
                block: manifest.id.clone(),
                limit_millis: limits.max_load_millis,
            },
            Stop::Work => BlocksError::CheckBudget {
                block: manifest.id.clone(),
                limit: limits.max_load_check_work,
            },
        };
        self.watch.look().map_err(stopped)?;
        // The work set aside for the check follows from the description, so a block beyond
        // what is left is refused before it is compiled.
        let set_aside = room::check_work(&manifest);
        let Some(others) = self.work_left.checked_sub(set_aside) else {
            return Err(stopped(Stop::Work));
        };
        let compiled = CompiledBlock::compile(&manifest, &text, &source_file, limits)?;
        let block = compiled.block()?;
        let meter = Arc::new(Meter::new(self.watch.clone(), self.work_left));
        let values = room::call_values(&manifest);
        let checked = metered::check(block, values, self.make_ops, self.settings, &meter);
        self.work_left = meter.left().min(others);
        // A check that was cut short says nothing about the block.
        if let Some(stop) = meter.stopped() {
            return Err(stopped(stop));
        }
        let report = checked.map_err(|error| BlocksError::Check {
            block: loaded.id.clone(),
            file: source_file,
            error: Box::new(error),
        })?;
        loaded.compiled = Some(compiled);
        let derived = matches!(manifest.kind, BlockKind::Layer | BlockKind::Loss);
        let values = report.values;
        Ok(match report.gradient {
            GradientCheck::NotRun { reason } if derived => BlockState::GradientUnchecked { reason },
            gradient => BlockState::Accepted { gradient, values },
        })
    }
}

impl ProjectBlocks {
    /// Every block, ordered by the name of its description file.
    pub fn blocks(&self) -> &[LoadedBlock] {
        &self.blocks
    }

    /// The block with this id.
    pub fn get(&self, id: &BlockId) -> Option<&LoadedBlock> {
        self.blocks.iter().find(|block| &block.id == id)
    }

    /// Enters every accepted block into `registry`, so that a graph or recipe can use it
    /// like a built-in one.
    ///
    /// Drafts, rejected blocks and blocks with an unchecked gradient are left out. An
    /// accepted block whose id the registry holds already, for example a built-in block,
    /// is refused with [`BlocksError::Conflict`] and leaves the registered block alone.
    pub fn register_into(&self, registry: &mut Registry) -> RegisterReport {
        let mut report = RegisterReport::default();
        let usable = self.blocks.iter().filter(|block| block.state.is_usable());
        for loaded in usable {
            let Some(compiled) = &loaded.compiled else {
                continue;
            };
            let id = loaded.id.clone();
            if registry.get(&id).is_some() {
                report
                    .refused
                    .push((id.clone(), BlocksError::Conflict { block: id }));
                continue;
            }
            let entered = compiled.block().and_then(|block| {
                registry
                    .register(block)
                    .map_err(|error| BlocksError::Registry {
                        block: id.clone(),
                        error: Box::new(error),
                    })
            });
            match entered {
                Ok(()) => report.registered.push(id),
                Err(error) => report.refused.push((id, error)),
            }
        }
        report.registered.sort();
        report
    }

    /// What a run that uses the blocks `used`, built from `registry`, records: one
    /// [`RunSource`] per block of this project, ordered by id; [`RunSource::entry`] is what
    /// goes into its manifest. Ids of other blocks, such as built-in ones, are skipped:
    /// those are pinned by the version of the engine. An id that starts with `std.` always
    /// is that of a built-in block, also if the project holds a (rejected) block with it.
    ///
    /// A block of the project is named only if `registry` holds exactly this block under
    /// its id (the same description, parameters, ports and source), so that the run uses
    /// the source it names.
    ///
    /// # Errors
    ///
    /// [`BlocksError::NotUsable`] if a used block of the project is not accepted, and
    /// [`BlocksError::RegistryDiffers`] if `registry` holds another block under its id, or
    /// none.
    pub fn run_sources(
        &self,
        registry: &Registry,
        used: &[BlockId],
    ) -> Result<Vec<RunSource>, BlocksError> {
        let mut sources = BTreeMap::new();
        for id in used {
            let Some(loaded) = self.get(id).filter(|_| !names::is_built_in(id)) else {
                continue;
            };
            // A block that compiled has both checksums: they were taken before.
            let (Some(compiled), Some(description), Some(both), true) = (
                &loaded.compiled,
                &loaded.manifest_sha256,
                &loaded.approval_fingerprint,
                loaded.state.is_usable(),
            ) else {
                return Err(BlocksError::NotUsable {
                    block: id.clone(),
                    state: loaded.state.describe(),
                });
            };
            let ours = compiled.block()?;
            if registry.get(id).is_none_or(|entry| entry.spec != ours.spec) {
                return Err(BlocksError::RegistryDiffers { block: id.clone() });
            }
            let manifest = compiled.manifest();
            sources.insert(
                id.clone(),
                RunSource {
                    id: id.clone(),
                    file: compiled.source_file().to_owned(),
                    sha256: manifest.source.sha256.clone(),
                    description_file: loaded.manifest_file.clone(),
                    description_sha256: description.clone(),
                    fingerprint: both.clone(),
                },
            );
        }
        Ok(sources.into_values().collect())
    }
}
