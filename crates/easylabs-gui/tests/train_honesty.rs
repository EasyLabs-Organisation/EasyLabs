//! The area says what it does not know instead of passing on a wrong picture: a loss that
//! is no number, a stalled run, a silent run, a run whose worker vanished; and numbers in
//! the form of the language.

mod common;
mod train_support;

use easylabs_i18n::Language;
use easylabs_ir::Event;
use easylabs_workbench::JobMessage;
use train_support::{Setup, lab, standard, started, step};

#[test]
fn a_loss_that_is_no_number_is_named_and_never_called_rising() {
    let mut lab = lab("train-nan", Setup::default(), standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![started("run-1", 0), step(1, 2.0), step(2, f64::NAN)],
    );
    lab.expect("Loss not a number (NaN), no direction, because the loss is not a number.");
    lab.expect("The loss is not a number");
    lab.expect("1 step has no usable number as its loss, step 2: not a number (NaN).");
    assert!(!lab.shows("rising"));

    lab.send(0, vec![step(3, f64::INFINITY)]);
    lab.expect("Loss infinitely large (+Inf), no direction");
    lab.expect("Lower the learning rate to a tenth");
}

#[test]
fn a_stalled_run_has_an_unknown_time_left_not_zero() {
    let mut lab = lab("train-stall", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.clock.set(1_000);
    lab.send(0, vec![step(2, 1.5)]);
    lab.expect("About 1 min left.");

    lab.clock.set(501_000);
    lab.harness.step();
    lab.harness.run();
    lab.expect("Time left unknown: no step came for 8 min.");
    assert!(!lab.shows("left."), "no count-down while nothing comes");
    lab.expect("No sign of life from the run");
    lab.expect("The run has sent nothing for 8 min.");
}

#[test]
fn a_job_that_ends_without_a_word_is_reported() {
    let mut lab = lab("train-lost", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.source.crash(0);
    lab.harness.step();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The run ended without saying why");
    lab.expect("stopped at step 1 without an end");
    assert!(!lab.shows("Run run-1: running"));
}

#[test]
fn a_failure_of_the_run_shows_its_code_and_what_may_help() {
    let mut lab = lab("train-failed", Setup::default(), standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            JobMessage::Event(Event::Failed {
                step: 1,
                code: "EL-ENGINE-999".to_owned(),
                message: "out of memory\u{202e}".to_owned(),
            }),
            JobMessage::Ended(easylabs_workbench::JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The run stopped with an error at step 1");
    lab.expect("Stopped with an error at step 1 (EL-ENGINE-999).");
}

#[test]
fn german_numbers_have_a_comma_groups_and_small_values_stay_visible() {
    let setup = Setup {
        language: Language::De,
        steps: 2_000,
        ..Setup::default()
    };
    let mut lab = lab("train-german", setup, standard);
    lab.click("Training starten");
    lab.send(
        0,
        vec![started("run-1", 0), step(1, 2.0), step(1_240, 0.000_012_34)],
    );
    lab.expect("Schritt 1.240 von 2.000");
    lab.expect("Verlust 1,234e-5, sinkt.");
}
