//! The learning rate belongs to the schedule of a recipe, never to its optimizer: the field
//! shows and changes the one of the schedule, and so does the fix after a bad loss.

mod common;
mod train_support;

use easylabs_api::{BlockKind, BlockSpec, GradientCheck, ParamKind, ParamSpec};
use easylabs_gui::areas::TrainAbilities;
use easylabs_ir::{BlockId, BlockUse, DeviceChoice, Event, ParamValue, Recipe, SCHEMA_VERSION};
use easylabs_workbench::{Acceptance, BlockInfo, Core as _, JobEnd, JobMessage};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use std::collections::BTreeMap;
use std::path::Path;
use train_support::{Lab, Setup, TestSource, interrupted, lab, standard, started, step};

/// The learning rate the schedule of `recipe` states.
#[track_caller]
fn rate(recipe: &Recipe) -> f64 {
    assert!(
        !recipe.optimizer.params.contains_key("lr"),
        "no optimizer that ships knows a learning rate"
    );
    match recipe.schedule.params.get("lr") {
        Some(ParamValue::Float(value)) => *value,
        other => panic!("the schedule states no learning rate: {other:?}"),
    }
}

#[test]
fn the_field_shows_and_changes_the_rate_of_the_schedule() {
    let mut lab = lab("train-rate-field", Setup::default(), standard);
    lab.open_more();
    lab.unfold("Advanced: learning rate, loss and more");
    let field = lab
        .harness
        .get_by_role_and_label(Role::TextInput, "Learning rate");
    assert_eq!(field.value().as_deref(), Some("0.01"));
    field.focus();
    field.type_text("5");
    lab.harness.run();
    lab.click("Start training");
    let calls = lab.calls();
    let starts = &calls.starts;
    assert_eq!(starts.len(), 1);
    assert_ne!(rate(&starts[0].0), 0.01, "the typed rate goes into the run");
}

#[test]
fn the_fix_after_a_bad_loss_lowers_the_rate_of_the_schedule() {
    let mut lab = lab("train-rate-fix", Setup::default(), standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![started("run-1", 0), step(1, 2.0), step(2, f64::NAN)],
    );
    lab.click("Lower the learning rate to a tenth");
    lab.send(0, vec![JobMessage::Ended(JobEnd::Finished)]);
    common::wait_until_idle(&mut lab.harness);
    lab.click("Start training");
    let calls = lab.calls();
    let starts = &calls.starts;
    assert_eq!(starts.len(), 2);
    assert_eq!(rate(&starts[0].0), 0.01);
    assert!((rate(&starts[1].0) - 0.001).abs() < 1e-12);
}

/// Once the run has ended, one click lowers the rate and starts the next run with it. A second
/// run that breaks starts nothing by itself.
#[test]
fn after_the_end_the_fix_starts_again_with_a_tenth_of_the_rate() {
    let mut lab = lab("train-rate-restart", Setup::default(), standard);
    lab.open_more();
    lab.unfold("Advanced: learning rate, loss and more");
    let breaks = |lab: &mut Lab, job: usize, run: &str| {
        lab.send(
            job,
            vec![
                started(run, 0),
                step(1, 2.0),
                step(2, f64::NAN),
                JobMessage::Ended(JobEnd::Finished),
            ],
        );
        common::wait_until_idle(&mut lab.harness);
    };
    lab.click("Start training");
    breaks(&mut lab, 0, "run-1");
    assert!(!lab.shows("Lower the learning rate to a tenth"));
    lab.click("Restart with a lower learning rate");
    assert_eq!(shown_rate(&lab).as_deref(), Some("0.001"));
    breaks(&mut lab, 1, "run-2");
    lab.expect("Restart with a lower learning rate");
    let calls = lab.calls();
    let rates: Vec<f64> = calls
        .starts
        .iter()
        .map(|(recipe, _)| rate(recipe))
        .collect();
    assert_eq!(rates.len(), 2, "{rates:?}");
    assert_eq!(rates[0], 0.01);
    assert!((rates[1] - 0.001).abs() < 1e-12);
}

/// A run that broke on the graphics card starts again on the processor with one click.
#[test]
fn after_the_end_a_run_on_the_graphics_card_starts_again_on_the_processor() {
    let mut lab = lab("train-cpu-restart", Setup::default(), |core, mut recipe| {
        recipe.device = DeviceChoice::Gpu;
        TestSource::new(core, recipe)
    });
    lab.click("Start training");
    let begun = Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "gpu".to_owned(),
        inputs_sha256: None,
    };
    let broken = Event::Failed {
        step: 1,
        code: "EL-ENGINE-999".to_owned(),
        message: "out of memory".to_owned(),
    };
    lab.send(
        0,
        vec![
            JobMessage::Event(begun),
            step(1, 2.0),
            JobMessage::Event(broken),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.click("Restart on the processor");
    let calls = lab.calls();
    let devices: Vec<DeviceChoice> = calls
        .starts
        .iter()
        .map(|(recipe, _)| recipe.device)
        .collect();
    assert_eq!(devices, [DeviceChoice::Gpu, DeviceChoice::Cpu]);
}

/// A run of the list that broke is started again only from its own recipe. With another one on
/// screen the next run would not be that run once more, so the fix changes the recipe there and
/// starts nothing.
#[test]
fn a_run_is_started_again_only_from_its_own_recipe() {
    const FOLDER: &str = "Q:/nowhere/demo";
    const AGAIN: &str = "Restart with a lower learning rate";
    const ONLY_LOWER: &str = "Lower the learning rate to a tenth";
    for (test, own_recipe, offered, other, starts) in [
        ("train-rate-own", true, AGAIN, ONLY_LOWER, 1),
        ("train-rate-other", false, ONLY_LOWER, AGAIN, 0),
    ] {
        let (entry, mut log) = interrupted("run-1", 2);
        log.events.push(Event::Step {
            step: 3,
            loss: f64::NAN,
            learning_rate: 0.01,
        });
        let setup = Setup {
            folder: Some(FOLDER.into()),
            ..Setup::default()
        };
        let mut lab = lab(test, setup, move |core, recipe| {
            let mut made_from = recipe.clone();
            if !own_recipe {
                made_from.seed += 1;
            }
            let project = core.open_project(Path::new(FOLDER)).unwrap();
            let made = core.start_run(&project, &made_from, false).unwrap();
            assert_eq!(made.run, entry.run, "the run the list shows");
            core.pump();
            standard(core, recipe)
                .with_run(entry, log, Some(10))
                .naming_runs("run-2")
        });
        lab.open_more();
        lab.unfold("Advanced: learning rate, loss and more");
        lab.expect(offered);
        assert!(!lab.shows(other), "{test}: “{other}” is offered");
        lab.click(offered);
        assert_eq!(lab.calls().starts.len(), starts, "{test}");
        assert_eq!(shown_rate(&lab).as_deref(), Some("0.001"), "{test}");
    }
}

/// A schedule of the project that is called `title`, passed its checks and takes `params`.
fn schedule(id: &str, title: &str, params: Vec<ParamSpec>) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, BlockKind::Schedule, title, "What it does.")
        },
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

/// The learning rate a schedule cannot do without.
fn needed_rate() -> ParamSpec {
    ParamSpec::required("lr", ParamKind::Float, "The learning rate.")
}

/// The value the field for the learning rate shows.
fn shown_rate(lab: &Lab) -> Option<String> {
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Learning rate")
        .value()
}

/// Chooses the schedule called `title` in the recipe.
fn choose_schedule(lab: &mut Lab, title: &str) {
    let label = "Learning rate schedule";
    lab.harness
        .get_by_role_and_label(Role::ComboBox, label)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::ComboBox, label)
        .click();
    lab.harness.run();
    lab.click(title);
}

#[test]
fn without_a_recipe_file_the_rate_is_stated_at_the_schedule_too() {
    let setup = Setup {
        expert: true,
        ..Setup::default()
    };
    let mut lab = lab("train-rate-no-file", setup, |core, recipe| {
        TestSource::new(core, recipe).with_abilities(TrainAbilities {
            read_recipes: false,
            all_phases: true,
            resume_with_consent: true,
        })
    });
    lab.expect("the window starts from simple values");
    assert_eq!(shown_rate(&lab).as_deref(), Some("0.01"));
    // Only the person knows the dataset.
    let data = lab
        .harness
        .get_by_role_and_label(Role::TextInput, "Dataset file");
    data.scroll_to_me();
    data.focus();
    data.type_text("data/tiny.json");
    lab.harness.run();
    lab.click("Start training");
    let calls = lab.calls();
    let starts = &calls.starts;
    assert_eq!(starts.len(), 1);
    assert_eq!(rate(&starts[0].0), 0.01);
}

#[test]
fn the_rate_stays_when_another_schedule_that_takes_one_is_chosen() {
    let setup = Setup {
        expert: true,
        blocks: vec![
            schedule("std.constant", "Constant rate", vec![needed_rate()]),
            schedule("std.cosine", "Cosine decay", vec![needed_rate()]),
        ],
        ..Setup::default()
    };
    let mut lab = lab("train-rate-kept", setup, |core, mut recipe| {
        let stated = ParamValue::Float(0.25);
        recipe.schedule.params.insert("lr".to_owned(), stated);
        TestSource::new(core, recipe)
    });
    choose_schedule(&mut lab, "Cosine decay");
    assert_eq!(shown_rate(&lab).as_deref(), Some("0.25"));
    lab.click("Start training");
    let calls = lab.calls();
    let starts = &calls.starts;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].0.schedule.id, BlockId::new("std.cosine"));
    assert_eq!(rate(&starts[0].0), 0.25);
}

#[test]
fn no_fix_is_offered_for_a_rate_that_does_not_exist() {
    let setup = Setup {
        expert: true,
        blocks: vec![schedule("my.fixed", "Fixed", Vec::new())],
        ..Setup::default()
    };
    let mut lab = lab("train-rate-none", setup, |core, mut recipe| {
        recipe.schedule = BlockUse {
            id: BlockId::new("my.fixed"),
            params: BTreeMap::new(),
        };
        TestSource::new(core, recipe)
    });
    lab.expect("This schedule has no learning rate");
    lab.click("Start training");
    lab.send(
        0,
        vec![started("run-1", 0), step(1, 2.0), step(2, f64::NAN)],
    );
    // The warning is there, without a button that would change nothing.
    lab.expect("not a number");
    assert!(!lab.shows("Lower the learning rate to a tenth"));
}
