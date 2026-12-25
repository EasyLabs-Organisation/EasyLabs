//! Every template trains: 20 steps of its recipe on the processor, with a finite loss that
//! is at the end not higher than at the start, and the same numbers for the same seed.
//!
//! The losses compared here are those of two different training batches, so they show
//! that a run works, not what it learns; `learning.rs` measures that on whole files.

mod common;

use common::{in_each_language, library, registry, train};
use easylabs_api::StepReport;

/// The number of steps every template is trained for here.
const STEPS: u64 = 20;

fn bits(reports: &[StepReport]) -> Vec<(u32, u32)> {
    reports
        .iter()
        .map(|report| (report.loss.to_bits(), report.learning_rate.to_bits()))
        .collect()
}

#[test]
fn every_template_trains_its_loss_does_not_rise_and_a_second_run_repeats_it() {
    let registry = registry();
    for (template, language) in in_each_language(&library()) {
        let id = template.id();
        let reports = train(template, language, &registry, STEPS);
        assert_eq!(reports.len() as u64, STEPS);
        assert!(
            reports.iter().all(|report| report.loss.is_finite()),
            "{id}: {reports:?}"
        );
        let (first, last) = (reports[0].loss, reports[reports.len() - 1].loss);
        println!("{id} ({language:?}): loss {first:.4} at step 1, {last:.4} at step {STEPS}");
        assert!(last <= first, "{id}: the loss rose from {first} to {last}");

        let again = train(template, language, &registry, STEPS);
        assert_eq!(
            bits(&reports),
            bits(&again),
            "{id}: the same seed, other numbers"
        );
    }
}
