//! The difference between the environments two runs were made in, from their manifests.

use super::values::{SettingChange, setting};
use easylabs_ir::{BlockSource, RunManifest, SafetyProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How the source of a block changed. Sources are told apart by their SHA-256 checksum,
/// which the manifest pins; a block built into the engine has no source file and is pinned
/// by the engine version instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceDiff {
    /// The run has a copy of the source and the other did not.
    Added {
        /// The path of the copy inside the run folder.
        file: String,
        /// The checksum.
        sha256: String,
    },
    /// The other run had a copy of the source and this one does not.
    Removed {
        /// The path of the copy inside the run folder.
        file: String,
        /// The checksum.
        sha256: String,
    },
    /// Both runs have a source and its checksum differs.
    Changed {
        /// The path of the copy before.
        old_file: String,
        /// The path of the copy after.
        new_file: String,
        /// The checksum before.
        old_sha256: String,
        /// The checksum after.
        new_sha256: String,
    },
}

/// A block whose source differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceChange {
    /// The id of the block.
    pub block: String,
    /// What differs.
    pub change: SourceDiff,
}

/// The difference between the environments of two runs.
///
/// The name and the creation time of a run are not part of it: they differ for every pair
/// of runs and say nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentDiff {
    /// The settings that changed, in a fixed order: `engine.name`, `engine.version`,
    /// `device`, `profile`, `dataset_sha256`, `start_sha256`.
    pub settings: Vec<SettingChange>,
    /// The blocks whose sources differ, in the order of their ids.
    pub block_sources: Vec<SourceChange>,
}

impl EnvironmentDiff {
    /// Whether the two environments are the same.
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.block_sources.is_empty()
    }
}

fn profile_name(profile: SafetyProfile) -> &'static str {
    match profile {
        SafetyProfile::Learning => "learning",
        SafetyProfile::Standard => "standard",
        SafetyProfile::Free => "free",
    }
}

/// Compares the environments two manifests record: engine, device, safety profile, the
/// fingerprints of the data and of the start weights, and the sources of the blocks.
pub fn diff_manifests(old: &RunManifest, new: &RunManifest) -> EnvironmentDiff {
    // Every field is named, so that a new one does not compile until someone decided whether
    // it is a difference.
    let RunManifest {
        // They name the file and the run, and say nothing about how it was made.
        schema_version: _,
        run_id: _,
        created_utc: _,
        // The recipe and the graph are compared by what they say.
        recipe_sha256: _,
        graph_sha256: _,
        dataset_sha256,
        blocks,
        engine,
        device,
        profile,
        // What a run was allowed to do, not what it did.
        free_profile_confirmed: _,
        limits: _,
        start,
        // Files that belong to the run itself; what they were made from is compared here.
        files: _,
    } = old;
    // The recipe may name "the last checkpoint" of a run that went on since: only the
    // fingerprint tells whether two runs began with the same weights. A run without a start
    // differs in its recipe already.
    let start = start.as_ref().zip(new.start.as_ref());
    let settings = [
        setting("engine.name", engine.name.clone(), new.engine.name.clone()),
        setting(
            "engine.version",
            engine.version.clone(),
            new.engine.version.clone(),
        ),
        setting("device", device.clone(), new.device.clone()),
        setting(
            "profile",
            profile_name(*profile).into(),
            profile_name(new.profile).into(),
        ),
        setting(
            "dataset_sha256",
            dataset_sha256.clone(),
            new.dataset_sha256.clone(),
        ),
        start
            .and_then(|(old, new)| setting("start_sha256", old.sha256.clone(), new.sha256.clone())),
    ]
    .into_iter()
    .flatten()
    .collect();
    EnvironmentDiff {
        settings,
        block_sources: source_changes(blocks, &new.blocks),
    }
}

fn source_changes(old: &[BlockSource], new: &[BlockSource]) -> Vec<SourceChange> {
    let index = |sources: &[BlockSource]| -> BTreeMap<String, BlockSource> {
        sources
            .iter()
            .map(|source| (source.id.as_str().to_owned(), source.clone()))
            .collect()
    };
    let (before, after) = (index(old), index(new));
    let mut blocks: Vec<&String> = before.keys().chain(after.keys()).collect();
    blocks.sort_unstable();
    blocks.dedup();
    blocks
        .into_iter()
        .filter_map(|block| {
            let change = match (before.get(block), after.get(block)) {
                (Some(old), Some(new)) if old.sha256 != new.sha256 => SourceDiff::Changed {
                    old_file: old.file.clone(),
                    new_file: new.file.clone(),
                    old_sha256: old.sha256.clone(),
                    new_sha256: new.sha256.clone(),
                },
                (Some(old), None) => SourceDiff::Removed {
                    file: old.file.clone(),
                    sha256: old.sha256.clone(),
                },
                (None, Some(new)) => SourceDiff::Added {
                    file: new.file.clone(),
                    sha256: new.sha256.clone(),
                },
                _ => return None,
            };
            Some(SourceChange {
                block: block.clone(),
                change,
            })
        })
        .collect()
}
