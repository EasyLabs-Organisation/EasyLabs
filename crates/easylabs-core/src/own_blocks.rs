//! The blocks of a project as the core reads them: which files describe them, the copies a
//! run keeps, and whether they may run. The core never compiles one; the worker does.
//!
//! A project describes a block in one of two forms, both in its folder `blocks`:
//!
//! - `<id>.toml`, a formula in one file ([`project_blocks`](crate::project_blocks));
//! - `<id>.block.json` with the source `<id>.formula` or `<id>.rhai` beside it, a formula or
//!   a script of any kind of block (`easylabs-blocks`).
//!
//! An id that both forms describe is refused: neither file says that the other one counts.
//!
//! A run records one file per block, with its checksum: the file of the first form, or the
//! description of the second, which states the checksum of its source. Its folder keeps
//! copies of all of them, and whatever computes with the run reads only the copies.

use crate::{
    CoreError, Project,
    project::list,
    project_blocks::{BLOCK_SUFFIX, BLOCKS_FOLDER, BlockFile, block_file_path},
    protocol::BlockRef,
};
use easylabs_api::{CheckSettings, Ops, OpsError};
use easylabs_blocks::{
    BlockLimits, BlocksError, CancelSignal, LoadedBlock, MANIFEST_SUFFIX, Trust, block_files,
    check_own_id, load_blocks,
};
use easylabs_ir::{
    BlockId, BlockSource, Graph, Limits, Recipe, fingerprint, read_in_project, resolve_in_project,
};
use easylabs_script::{STACK_BYTES_PER_CALL_LEVEL, ScriptLimits};
use std::{collections::BTreeSet, path::Path};

/// The longest one load of the blocks of a project may take, in milliseconds. It is less
/// than a worker gets for an answer or between two messages, so that the worker can still
/// say which block took too long.
const MAX_LOAD_MILLIS: u64 = 480_000;

/// The most values the tensors of the example of one block may hold together. An example
/// is small by nature: the check runs it thousands of times.
const MAX_EXAMPLE_VALUES: u64 = 1 << 20;

/// The deepest nesting of calls in a script. The stack bounds it, not the profile.
const CALL_DEPTH: usize = 24;
/// The deepest nesting of expressions in a script, which takes room on the same stack.
const EXPRESSION_DEPTH: usize = 64;
/// The call levels the stack of a script is made for: enough for [`CALL_DEPTH`] calls whose
/// expressions are nested [`EXPRESSION_DEPTH`] deep.
const STACK_LEVELS: usize = 128;
/// The most entries of a map, variables and functions of a script.
const SCRIPT_NAMES: usize = 256;

/// The bounds the blocks of a project are read and run under when the project has `limits`.
/// The core and the worker both take them from here, so that what one accepts the other
/// reads.
///
/// A script has no time limit for one call: whether a run reaches its end would depend on
/// the speed of the machine. The count of its operations ends an endless loop, and the work
/// of its tensor operations is counted before they run. What a script may make in one call
/// grows with the trainable numbers a model may have, because one call of an optimizer
/// changes all of them.
pub fn block_limits(limits: &Limits) -> BlockLimits {
    let values = limits.training.max_parameters.saturating_mul(64);
    let script = ScriptLimits {
        max_source_bytes: limits.graph.max_text_bytes.saturating_mul(8),
        max_operations: u64::try_from(limits.formula.max_nodes)
            .unwrap_or(u64::MAX)
            .saturating_mul(5_000),
        max_call_depth: CALL_DEPTH,
        max_expression_depth: EXPRESSION_DEPTH,
        max_string_bytes: limits.graph.max_text_bytes,
        max_array_length: limits.formula.max_nodes.saturating_mul(50),
        max_map_entries: SCRIPT_NAMES,
        max_variables: SCRIPT_NAMES,
        max_functions: SCRIPT_NAMES,
        max_tensor_values: values,
        max_tensor_work: values.saturating_mul(100),
        max_state_values: limits.training.max_parameters.saturating_mul(4),
        max_call_millis: None,
        stack_bytes: STACK_LEVELS * STACK_BYTES_PER_CALL_LEVEL,
    };
    let example = ScriptLimits {
        max_tensor_values: values.min(MAX_EXAMPLE_VALUES),
        ..script
    };
    BlockLimits {
        script,
        ..BlockLimits::new(limits, example, MAX_LOAD_MILLIS)
    }
}

/// Whether `file`, a file a run records of a block, is a description of `easylabs-blocks`
/// and not a formula in one file.
pub fn is_description(file: &str) -> bool {
    file.ends_with(MANIFEST_SUFFIX)
}

/// A block of the project that a graph or a recipe uses.
pub(crate) struct UsedBlock {
    /// The block.
    pub(crate) id: BlockId,
    /// The file a run records of it, inside the project.
    pub(crate) file: String,
    /// The checksum of that file.
    pub(crate) sha256: String,
    /// Every file of it with its bytes, by its path inside the project: what a run copies.
    pub(crate) copies: Vec<(String, Vec<u8>)>,
}

impl UsedBlock {
    /// The block as an order names it, its file inside `folder` of the project, or in the
    /// project itself.
    pub(crate) fn reference(&self, folder: Option<&str>) -> BlockRef {
        BlockRef {
            id: self.id.clone(),
            file: match folder {
                Some(folder) => format!("{folder}/{}", self.file),
                None => self.file.clone(),
            },
            sha256: self.sha256.clone(),
        }
    }

    /// The block as the manifest of a run records it.
    pub(crate) fn record(&self) -> BlockSource {
        BlockSource {
            id: self.id.clone(),
            file: self.file.clone(),
            sha256: self.sha256.clone(),
        }
    }
}

/// The formula in one file that describes the block `id` of `project`, if there is one. Its id
/// may not be one of the family of the engine; the copies in the runs are not held to that,
/// since a run keeps what it was made with.
fn formula_file(
    project: &Path,
    id: &BlockId,
    limits: &Limits,
) -> Result<Option<Vec<u8>>, CoreError> {
    let relative = block_file_path(id);
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    if path.symlink_metadata().is_err() {
        return Ok(None);
    }
    let bytes = read_in_project(
        project,
        &relative,
        limits.graph.max_text_bytes,
        limits.files.max_file_bytes,
    )?;
    let text = std::str::from_utf8(&bytes).map_err(|error| CoreError::BlockFile {
        file: relative.clone(),
        reason: format!("it is not UTF-8 text: {error}"),
        node: None,
    })?;
    BlockFile::from_toml(text, &relative, limits)?;
    check_own_id(id)?;
    Ok(Some(bytes))
}

/// The refusal of the block `id`, which both forms describe.
pub fn described_twice(id: &BlockId) -> CoreError {
    CoreError::BlockFile {
        file: block_file_path(id),
        reason: format!(
            "{} describes a block of the same id; rename or remove one of the two, so that it \
             is clear which one counts",
            description_path(id)
        ),
        node: None,
    }
}

/// The block `id` of `project` with its files, if the project describes it. Nothing of it is
/// compiled or run.
fn own_block(
    project: &Path,
    id: &BlockId,
    limits: &Limits,
) -> Result<Option<UsedBlock>, CoreError> {
    let formula = formula_file(project, id, limits)?;
    let described = block_files(project, id, &block_limits(limits))?;
    match (formula, described) {
        (Some(_), Some(_)) => Err(described_twice(id)),
        (Some(bytes), None) => {
            let file = block_file_path(id);
            Ok(Some(UsedBlock {
                id: id.clone(),
                file: file.clone(),
                sha256: fingerprint(&bytes),
                copies: vec![(file, bytes)],
            }))
        }
        (None, Some(files)) => {
            let record = files.record;
            Ok(Some(UsedBlock {
                id: record.id,
                file: record.description_file.clone(),
                sha256: record.description_sha256,
                copies: vec![
                    (record.description_file, files.description),
                    (record.file, files.source.into_bytes()),
                ],
            }))
        }
        (None, None) => Ok(None),
    }
}

/// The project blocks `graph` and `recipe` use, ordered by id, each with its files. Blocks
/// the project does not describe are blocks of the engine, or missing, which the check of
/// the graph says. The error for a block whose files are not usable names the first node of
/// `graph` that uses it.
pub(crate) fn used_blocks(
    project: &Path,
    graph: &Graph,
    recipe: Option<&Recipe>,
    limits: &Limits,
) -> Result<Vec<UsedBlock>, CoreError> {
    let mut ids: BTreeSet<&BlockId> = graph.nodes.iter().map(|node| &node.block).collect();
    if let Some(recipe) = recipe {
        ids.extend([&recipe.loss.id, &recipe.optimizer.id, &recipe.schedule.id]);
    }
    let mut found = Vec::new();
    for id in ids {
        let block = own_block(project, id, limits).map_err(|error| {
            let user = graph.nodes.iter().find(|node| node.block == *id);
            error.used_by(user.map(|node| &node.id))
        })?;
        found.extend(block);
    }
    Ok(found)
}

/// Refuses to run the blocks `ids` of `project` while the user has not allowed the folder:
/// until then nothing of a project is compiled or run, neither from the project nor from
/// the copies in its runs. Names the first of them.
pub(crate) fn may_run<'i>(
    project: &Project,
    ids: impl IntoIterator<Item = &'i BlockId>,
) -> Result<(), CoreError> {
    if project.effective.profile().is_some() {
        return Ok(());
    }
    match ids.into_iter().next() {
        None => Ok(()),
        Some(id) => Err(not_allowed(id).into()),
    }
}

/// Why the block `id` of a folder the user has not allowed cannot be used.
pub fn not_allowed(id: &BlockId) -> BlocksError {
    BlocksError::NotUsable {
        block: id.clone(),
        state: "a draft: its project is open for reading only until you allow it to run on this \
                computer"
            .to_owned(),
    }
}

/// The formulas in one file of `project`, for an order that lists its blocks. The worker
/// finds the blocks of the other form itself, so that a fault in one of them stays the fault
/// of that block.
pub(crate) fn formula_files(project: &Path, limits: &Limits) -> Result<Vec<BlockRef>, CoreError> {
    list(project, BLOCKS_FOLDER, BLOCK_SUFFIX, limits)?
        .into_iter()
        .map(|file| {
            let bytes = read_in_project(
                project,
                &file,
                limits.graph.max_text_bytes,
                limits.files.max_file_bytes,
            )?;
            let id = file
                .trim_start_matches(&format!("{BLOCKS_FOLDER}/"))
                .trim_end_matches(BLOCK_SUFFIX)
                .to_owned();
            Ok(BlockRef {
                id: BlockId::new(id),
                sha256: fingerprint(&bytes),
                file,
            })
        })
        .collect()
}

/// Checks that the copies of the block `source` in the folder `folder` of the run `run_id`
/// are the files its manifest records: the file it names by its checksum, and the source of a
/// description by the checksum the description states.
pub(crate) fn check_copies(
    project: &Path,
    run_id: &str,
    folder: &str,
    source: &BlockSource,
    limits: &Limits,
) -> Result<(), CoreError> {
    source.read_verified(project, folder, limits)?;
    if !is_description(&source.file) {
        return Ok(());
    }
    let changed = |detail: String| CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail: format!(
            "the copies of the block \"{}\" are not the files the run was made with: {detail}",
            source.id
        ),
    };
    let run = resolve_in_project(project, folder, limits.graph.max_text_bytes)?;
    match block_files(&run, &source.id, &block_limits(limits)) {
        Ok(Some(files)) if files.record.entry() == *source => Ok(()),
        Ok(Some(_)) => Err(changed("the description is another one".to_owned())),
        Ok(None) => Err(changed("the description is missing".to_owned())),
        Err(error) => Err(changed(format!("{} {error}", error.code()))),
    }
}

/// The description of the block `id` inside `project`, `blocks/<id>.block.json`.
pub(crate) fn description_path(id: &BlockId) -> String {
    format!("{BLOCKS_FOLDER}/{id}{MANIFEST_SUFFIX}")
}

/// The block `id` that `project` describes with `easylabs-blocks`, read and not compiled: it
/// is a draft, or rejected for a fault of its files. `None` if there is no such description.
pub(crate) fn read_described(
    project: &Path,
    id: &BlockId,
    limits: &Limits,
) -> Result<Option<LoadedBlock>, BlocksError> {
    let nobody = Trust::Foreign {
        project: String::new(),
        approvals: Vec::new(),
    };
    // Without an approval no block is compiled, so this is never asked.
    let mut no_operations = |_: u64| -> Result<Box<dyn Ops>, OpsError> {
        Err(OpsError::Shape {
            operation: "reading the blocks of a project",
            reason: "nothing is computed here".to_owned(),
        })
    };
    let loaded = load_blocks(
        project,
        std::slice::from_ref(id),
        &block_limits(limits),
        &nobody,
        &mut no_operations,
        &CheckSettings::default(),
        &CancelSignal::new(),
    )?;
    Ok(loaded.get(id).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

    /// Every profile gives bounds the script host can keep, and a freer one never gives less.
    #[test]
    fn every_profile_gives_bounds_a_script_can_run_under() {
        for memory_mib in [2_048, 16_384, 262_144] {
            let hardware = Hardware { memory_mib };
            let [learning, standard, free] = [
                SafetyProfile::Learning,
                SafetyProfile::Standard,
                SafetyProfile::Free,
            ]
            .map(|profile| block_limits(&profile.limits(&hardware)));
            for bounds in [&learning, &standard, &free] {
                assert_eq!(bounds.script.check(), Ok(()));
                assert_eq!(bounds.max_check_values, MAX_EXAMPLE_VALUES);
                assert!(bounds.max_load_check_work >= BlockLimits::RUNS_PER_CHECK);
            }
            for (stricter, freer) in [(&learning, &standard), (&standard, &free)] {
                assert!(stricter.max_blocks <= freer.max_blocks);
                assert!(stricter.max_load_check_work <= freer.max_load_check_work);
                let (stricter, freer) = (&stricter.script, &freer.script);
                assert!(stricter.max_source_bytes <= freer.max_source_bytes);
                assert!(stricter.max_operations <= freer.max_operations);
                assert!(stricter.max_tensor_values <= freer.max_tensor_values);
                assert!(stricter.max_tensor_work <= freer.max_tensor_work);
                assert!(stricter.max_state_values <= freer.max_state_values);
            }
        }
    }

    /// One call of an optimizer changes every trainable number: the largest model of the
    /// learning profile fits, with several operations on each number.
    #[test]
    fn an_optimizer_written_as_a_script_can_change_the_largest_model() {
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        let bounds = block_limits(&limits).script;
        assert!(bounds.max_tensor_values >= limits.training.max_parameters * 32);
        assert!(bounds.max_state_values >= limits.training.max_parameters * 3);
    }
}
