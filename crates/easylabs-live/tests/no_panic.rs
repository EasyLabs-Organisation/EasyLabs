//! No public call of the gateway panics, whatever duration or number it is given: every
//! computation with a moment, a duration or a count is checked or saturates.

mod common;

use common::{Scratch, live, new_project};
use easylabs_core::{MAX_PREVIEW_ITEM_BYTES, MAX_PREVIEW_ITEMS};
use easylabs_workbench::{Core, JobId, TaskContext};
use std::time::Duration;

/// The durations every call that takes one is tried with.
const DURATIONS: [Duration; 6] = [
    Duration::ZERO,
    Duration::from_nanos(1),
    Duration::from_millis(1),
    Duration::from_secs(1),
    Duration::from_secs(u64::MAX),
    Duration::MAX,
];

#[test]
fn waiting_for_the_jobs_ends_for_every_duration_without_a_panic() {
    let scratch = Scratch::new("no-panic-wait");
    let core = live(&scratch.path("home"));
    for limit in DURATIONS {
        assert!(core.wait_for_jobs(limit), "{limit:?}: no job runs");
    }
}

#[test]
fn a_job_number_out_of_every_range_is_refused_without_a_panic() {
    let scratch = Scratch::new("no-panic-job");
    let core = live(&scratch.path("home"));
    for job in [0, 1, u64::MAX] {
        let refused = core.cancel_job(JobId(job));
        assert!(refused.is_err(), "{job}: {refused:?}");
    }
}

#[test]
fn a_preview_of_every_size_is_bounded_without_a_panic() {
    let scratch = Scratch::new("no-panic-preview");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let datasets = core.datasets(&project, &TaskContext::detached()).unwrap();
    let dataset = datasets.first().expect("the template has a dataset");
    let (split, _) = dataset.splits.first().expect("the dataset has a split");
    let name = &dataset.manifest.name;
    for items in [0, 1, usize::MAX] {
        let preview = core.preview_dataset(&project, name, split, items).unwrap();
        assert!(
            preview.items.len() <= items.min(MAX_PREVIEW_ITEMS),
            "{items}"
        );
        if items > 0 {
            assert!(!preview.items.is_empty(), "{items}");
        }
        assert!(
            preview
                .items
                .iter()
                .all(|item| item.len() <= MAX_PREVIEW_ITEM_BYTES),
            "{items}"
        );
    }
}
