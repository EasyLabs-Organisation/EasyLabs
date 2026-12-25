//! What a load of the project would read and check, worked out before a change, so that
//! what is written can always be loaded again under the same limits.
//!
//! A load reads the blocks in the order of their description files and takes the bytes of
//! each file it keeps from one budget ([`BlockLimits::max_load_bytes`]); a file that does
//! not fit what is left is not read, and its block is rejected. The acceptance checks of
//! the blocks it reads take their work from a second budget
//! ([`BlockLimits::max_load_check_work`]) in the same way. Before a change writes a
//! description and a source, the cost of every block is measured as the load would meet
//! it, once as the project is and once as it would be. The change is refused if a block
//! that fits both budgets now would not fit them afterwards, or if the changed block itself
//! would not.
//!
//! The work of a block is counted as if it were checked whenever its files are read and
//! its source has its checksum. A load checks fewer blocks (not a draft, not one that does
//! not compile), and it sets the same work aside for each. Two things are not known here,
//! because they only show when the block runs: a check that runs a block more often than
//! [`BlockLimits::RUNS_PER_CHECK`] times, and the trainable values a layer declares. Both
//! take from what is left of the work of the load. Nor does this count time.

use crate::{
    BlockLimits, BlockManifest, BlocksError, MANIFEST_SUFFIX,
    example::used_example,
    paths::{self, Budget, Folder, Found},
    project::{collisions, manifest_names},
    rules::{check_manifest, example_values},
    save::read_named,
};
use easylabs_ir::{BlockId, fingerprint};
use std::collections::{BTreeMap, BTreeSet};

/// A read that fails whatever is left of the budget: the file is larger than a file may be,
/// or cannot be read at all. It takes nothing from the budget.
const FAILS: u64 = u64::MAX;

/// What a load spends on one block.
#[derive(Debug, Clone, Default)]
struct Cost {
    /// The bytes it keeps of each file it reads, in the order it reads them.
    reads: Vec<u64>,
    /// The work of its acceptance check, once every file is read.
    work: u64,
}

/// The work that is set aside for the acceptance check of the block described by `manifest`:
/// [`BlockLimits::RUNS_PER_CHECK`] runs of the example it runs ([`used_example`]: its own, or
/// the example of the formula language), each of its steps, at least 1, times
/// [`call_values`]. It follows from the description alone, so no source is compiled to count
/// it.
pub(crate) fn check_work(manifest: &BlockManifest) -> u64 {
    used_example(manifest).map_or(0, |used| {
        BlockLimits::RUNS_PER_CHECK
            .saturating_mul(used.example.steps.max(1))
            .saturating_mul(call_values(manifest))
    })
}

/// The values one call of the block described by `manifest` is given in its check: those of
/// the tensors of the example it runs, at least 1.
pub(crate) fn call_values(manifest: &BlockManifest) -> u64 {
    used_example(manifest).map_or(1, |used| example_values(&used.example).max(1))
}

/// What a load spends on the block described in `name`; see [`crate::load_project`].
fn cost(folder: &Folder, name: &str, limits: &BlockLimits) -> Cost {
    let length = |bytes: usize| u64::try_from(bytes).unwrap_or(FAILS);
    let max = limits.max_file_bytes;
    let bytes = match folder.read_file(name, max) {
        Ok(Found::Bytes(bytes)) => bytes,
        Ok(Found::Missing) => return Cost::default(),
        Err(_) => {
            return Cost {
                reads: vec![FAILS],
                work: 0,
            };
        }
    };
    let mut cost = Cost {
        reads: vec![length(bytes.len())],
        work: 0,
    };
    let file = paths::shown(name);
    let id = name.strip_suffix(MANIFEST_SUFFIX).unwrap_or(name);
    let Ok(manifest) = BlockManifest::from_json(&bytes, &file) else {
        return cost;
    };
    if check_manifest(&manifest, &file, Some(id), limits).is_err() {
        return cost;
    }
    let source = &manifest.source;
    match read_named(
        folder,
        &BlockId::new(id),
        &source.file,
        &source.sha256,
        max,
        &mut Budget::unbounded(),
    ) {
        Ok(read) => {
            cost.reads.push(length(read.text.len()));
            if read.sha256 == source.sha256 {
                cost.work = check_work(&manifest);
            }
        }
        Err(_) => cost.reads.push(FAILS),
    }
    cost
}

/// The descriptions, of `plan` in the order of a load, whose block a load reads whole and
/// checks within the budgets.
fn within<'p>(plan: &'p BTreeMap<String, Cost>, limits: &BlockLimits) -> BTreeSet<&'p str> {
    let mut left = limits.max_load_bytes;
    let mut work_left = limits.max_load_check_work;
    let mut fitting = BTreeSet::new();
    for (name, cost) in plan {
        let mut all = true;
        for &read in &cost.reads {
            if read <= limits.max_file_bytes && read <= left {
                left -= read;
            } else {
                all = false;
                break;
            }
        }
        if !all {
            continue;
        }
        if cost.work <= work_left {
            work_left -= cost.work;
            fitting.insert(name.as_str());
        }
    }
    fitting
}

/// Refuses a change of the block `id` that writes its description `manifest_file` with
/// `bytes` (describing `manifest`) and its source with `text`, if afterwards a load would
/// not read whole and check a block it reads whole and checks now, or this block.
///
/// # Errors
///
/// [`BlocksError::OverLoadBudget`], naming the first file a load would no longer read;
/// [`BlocksError::TooManyBlocks`] and [`BlocksError::Io`] if the folder cannot be listed.
pub(crate) fn check(
    folder: &Folder,
    manifest: &BlockManifest,
    manifest_file: &str,
    bytes: &[u8],
    text: &str,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let mut plan = BTreeMap::new();
    // One more than the limit can be listed: a new block is counted before it is written.
    let names = manifest_names(folder, limits.max_blocks.saturating_add(1))?;
    // A block whose id differs from another one in case only is not read at all.
    let collided = collisions(&names);
    for name in names {
        let cost = if collided.contains_key(&name) {
            Cost::default()
        } else {
            cost(folder, &name, limits)
        };
        plan.insert(name, cost);
    }
    let before: BTreeSet<String> = within(&plan, limits)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let length = |bytes: usize| u64::try_from(bytes).unwrap_or(FAILS);
    let work = if fingerprint(text.as_bytes()) == manifest.source.sha256 {
        check_work(manifest)
    } else {
        0
    };
    plan.insert(
        manifest_file.to_owned(),
        Cost {
            reads: vec![length(bytes.len()), length(text.len())],
            work,
        },
    );
    let after = within(&plan, limits);
    let lost = plan
        .keys()
        .map(String::as_str)
        .find(|name| before.contains(*name) && !after.contains(name))
        .or((!after.contains(manifest_file)).then_some(manifest_file));
    match lost {
        Some(name) => Err(BlocksError::OverLoadBudget {
            block: manifest.id.clone(),
            file: paths::shown(name),
            limit: limits.max_load_bytes,
        }),
        None => Ok(()),
    }
}
