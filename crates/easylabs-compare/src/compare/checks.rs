//! What is checked before any number is computed: the options, the variants, and whether the
//! runs can be compared at all.

use super::types::{BlockReason, Blocker, Caveat, CompareOptions, Variant};
use crate::{
    BlockRole, CompareError, CompareLimits, DiffOptions, LossCurve, RunRecord, RunState, Smoothing,
    diff_runs, text::preview,
};
use easylabs_ir::DeviceChoice;
use std::collections::BTreeSet;

/// The runs of one variant, ordered by seed and run id so that the order the caller used
/// changes nothing.
pub(super) struct Group<'a> {
    pub label: &'a str,
    pub runs: Vec<&'a RunRecord>,
}

pub(super) fn validate_options(options: &CompareOptions) -> Result<(), CompareError> {
    if !(options.confidence > 0.0 && options.confidence < 1.0) {
        return Err(CompareError::InvalidOption {
            option: "confidence",
            reason: "it has to be a number above 0 and below 1",
        });
    }
    if options.min_runs_per_variant < 2 {
        return Err(CompareError::InvalidOption {
            option: "min_runs_per_variant",
            reason: "it has to be at least 2, because a spread needs two runs",
        });
    }
    if options.smoothing != Smoothing::None {
        LossCurve::new(Vec::new())?.smoothed(&options.smoothing)?;
    }
    Ok(())
}

pub(super) fn validate_variants<'a>(
    variants: &'a [Variant],
    limits: &CompareLimits,
) -> Result<Vec<Group<'a>>, CompareError> {
    if variants.len() < 2 {
        return Err(CompareError::TooFewVariants {
            found: variants.len(),
        });
    }
    if variants.len() > limits.max_variants {
        return Err(CompareError::TooManyVariants {
            found: variants.len(),
            maximum: limits.max_variants,
        });
    }
    let mut labels = BTreeSet::new();
    for variant in variants {
        if variant.label.is_empty() || !labels.insert(variant.label.as_str()) {
            return Err(CompareError::InvalidLabel {
                label: preview(&variant.label),
            });
        }
        if variant.runs.is_empty() {
            return Err(CompareError::EmptyVariant {
                label: preview(&variant.label),
            });
        }
    }
    let total: usize = variants.iter().map(|variant| variant.runs.len()).sum();
    if total > limits.max_runs {
        return Err(CompareError::TooManyRuns {
            found: total,
            maximum: limits.max_runs,
        });
    }
    let mut seen = BTreeSet::new();
    for run in variants.iter().flat_map(|variant| &variant.runs) {
        if !seen.insert(run.run_id()) {
            return Err(CompareError::DuplicateRun {
                run_id: preview(run.run_id()),
            });
        }
    }
    Ok(variants
        .iter()
        .map(|variant| {
            let mut runs: Vec<&RunRecord> = variant.runs.iter().collect();
            runs.sort_by(|a, b| (a.recipe().seed, a.run_id()).cmp(&(b.recipe().seed, b.run_id())));
            Group {
                label: &variant.label,
                runs,
            }
        })
        .collect())
}

/// The reasons that stop the comparison of numbers, found before any is computed: runs of a
/// variant that are not repeats of each other, runs without a loss, and variants that were
/// not made on the same data, for the same number of steps, with the same loss.
pub(super) fn find_blockers(
    groups: &[Group<'_>],
    limits: &CompareLimits,
) -> Result<Vec<Blocker>, CompareError> {
    let mut blockers = Vec::new();
    for group in groups {
        let first = group.runs[0];
        for run in &group.runs[1..] {
            let mut diff = diff_runs(first, run, &DiffOptions { ignore_seed: true }, limits)?;
            // Where a run computed is not what it computed.
            diff.environment
                .settings
                .retain(|setting| setting.name != "device" && setting.name != "profile");
            if !diff.is_empty() {
                blockers.push(Blocker {
                    a: group.label.to_owned(),
                    b: None,
                    reason: BlockReason::InconsistentVariant {
                        run_id: run.run_id().to_owned(),
                        diff,
                    },
                });
            }
        }
    }
    for group in groups {
        for run in &group.runs {
            if run.curve().points().is_empty() {
                blockers.push(Blocker {
                    a: group.label.to_owned(),
                    b: None,
                    reason: BlockReason::NoLossPoints {
                        run_id: run.run_id().to_owned(),
                    },
                });
            }
        }
    }
    for (index, first) in groups.iter().enumerate() {
        for second in &groups[index + 1..] {
            pair_blockers(first, second, limits, &mut blockers)?;
        }
    }
    Ok(blockers)
}

fn pair_blockers(
    first: &Group<'_>,
    second: &Group<'_>,
    limits: &CompareLimits,
    blockers: &mut Vec<Blocker>,
) -> Result<(), CompareError> {
    let (a, b) = (first.runs[0], second.runs[0]);
    let mut push = |reason| {
        blockers.push(Blocker {
            a: first.label.to_owned(),
            b: Some(second.label.to_owned()),
            reason,
        });
    };
    if a.manifest().dataset_sha256 != b.manifest().dataset_sha256 {
        push(BlockReason::DifferentData {
            a_sha256: a.manifest().dataset_sha256.clone(),
            b_sha256: b.manifest().dataset_sha256.clone(),
        });
    }
    if a.recipe().steps != b.recipe().steps {
        push(BlockReason::DifferentSteps {
            a_steps: a.recipe().steps,
            b_steps: b.recipe().steps,
        });
    }
    let diff = diff_runs(a, b, &DiffOptions { ignore_seed: true }, limits)?;
    let preference = diff
        .recipe
        .settings
        .into_iter()
        .find(|setting| setting.name == "preference");
    let change = diff
        .recipe
        .blocks
        .into_iter()
        .find(|block| block.role == BlockRole::Loss);
    let loss_ids = [a.recipe().loss.id.as_str(), b.recipe().loss.id.as_str()];
    let source = diff
        .environment
        .block_sources
        .into_iter()
        .find(|source| loss_ids.contains(&source.block.as_str()));
    // Runs on preference pairs do not use the loss of their recipes.
    let on_pairs = a.recipe().preference.is_some() && b.recipe().preference.is_some();
    let (change, source) = if on_pairs {
        (None, None)
    } else {
        (change, source)
    };
    if change.is_some() || source.is_some() || preference.is_some() {
        push(BlockReason::DifferentLoss {
            change,
            source,
            preference,
        });
    }
    Ok(())
}

/// The things to keep in mind that do not stop the comparison.
pub(super) fn find_caveats(groups: &[Group<'_>]) -> Vec<Caveat> {
    let mut caveats = Vec::new();
    for run in groups.iter().flat_map(|group| &group.runs) {
        let summary = run.summary();
        let planned = run.recipe().steps;
        if summary.state != RunState::Finished || summary.steps_done < planned {
            caveats.push(Caveat::RunNotFinished {
                run_id: run.run_id().to_owned(),
                state: summary.state,
                steps_done: summary.steps_done,
                planned_steps: planned,
            });
        }
    }
    for (index, first) in groups.iter().enumerate() {
        for second in &groups[index + 1..] {
            let (a, b) = (first.runs[0], second.runs[0]);
            let (a_label, b_label) = (first.label.to_owned(), second.label.to_owned());
            if a.recipe().batch != b.recipe().batch {
                caveats.push(Caveat::DifferentBatchSize {
                    a: a_label.clone(),
                    b: b_label.clone(),
                    a_batch: a.recipe().batch,
                    b_batch: b.recipe().batch,
                });
            }
            if device_kind(a.recipe().device) != device_kind(b.recipe().device) {
                caveats.push(Caveat::DifferentDevice {
                    a: a_label.clone(),
                    b: b_label.clone(),
                });
            }
            if a.manifest().engine != b.manifest().engine {
                caveats.push(Caveat::DifferentEngine {
                    a: a_label,
                    b: b_label,
                });
            }
        }
    }
    caveats
}

fn device_kind(choice: DeviceChoice) -> u8 {
    match choice {
        DeviceChoice::Cpu => 0,
        DeviceChoice::Gpu => 1,
    }
}
