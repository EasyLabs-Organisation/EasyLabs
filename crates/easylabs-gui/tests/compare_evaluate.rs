//! Evaluating runs on data in the area Compare: what is preselected and why, every state of
//! the evaluation, what the numbers rest on, groups of seeds with and without an interval,
//! two groups against each other, and the whole way by keyboard.

mod common;
mod compare_support;

use compare_support::{
    MadeRun, RunsCore, Setup, choose, open, open_details, recipe, run, shows, variant, wait,
    without_seconds,
};
use easylabs_egui_kit::testing::{assert_idle, assert_named};
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_ir::{
    BlockId, DatasetFormat, DatasetManifest, DatasetSplit, LossMeasure, SCHEMA_VERSION,
    StartWeights,
};
use easylabs_workbench::{
    CoreFailure, CoreMethod, DatasetInfo, EvaluationInfo, FakeEvaluate, FakeSeedGroup, Milestone,
    RunId, RunState, SeedGroupId, SeedGroupInfo, SeedMember, SplitIntegrity,
};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;

type Window = Harness<'static, App>;

/// The dataset `name`, described by `data/<name>.json`, with the parts `parts`.
fn dataset(name: &str, parts: &[&str]) -> DatasetInfo {
    DatasetInfo {
        file: format!("data/{name}.json"),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format: DatasetFormat::Text,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: parts
                .iter()
                .map(|part| DatasetSplit {
                    name: (*part).to_owned(),
                    file: format!("data/{name}/{part}.txt"),
                    sha256: "ab".repeat(32),
                    bytes: 2048,
                })
                .collect(),
        },
        splits: parts
            .iter()
            .map(|part| ((*part).to_owned(), SplitIntegrity::Verified))
            .collect(),
    }
}

/// What the core measures for `run`: a quarter of 768 guesses right.
fn info(run: &str, loss: f64) -> EvaluationInfo {
    EvaluationInfo {
        run: RunId::new(run),
        step: 4,
        dataset: "tiny".to_owned(),
        split: "validation".to_owned(),
        loss,
        correct: Some(192),
        positions: 768,
        sequences: 48,
        trained_on: false,
        other_data: false,
        start_unknown: false,
        pairs: None,
        measure: LossMeasure {
            loss: Some(recipe(1, 0.001).loss),
            loss_sha256: None,
            from_pairs: false,
            data_sha256: "0".repeat(64),
        },
    }
}

fn two_runs() -> Vec<MadeRun> {
    vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(2, 0.003), &[4.0, 3.5, 3.0, 2.5]),
    ]
}

/// Sets what the core measures.
fn measures(core: &RunsCore, results: Vec<EvaluationInfo>) {
    core.inner.fake_evaluate(|evaluate| {
        *evaluate = FakeEvaluate {
            results: Some(results),
            asked: Vec::new(),
        }
    });
}

/// The window with `runs`, the dataset the runs learned from with `parts`, and a core that
/// measures `losses`.
fn window(
    test: &str,
    runs: Vec<MadeRun>,
    parts: &[&str],
    losses: &[(&str, f64)],
) -> (Window, Arc<RunsCore>) {
    let (harness, core) = open(test, Setup::new(runs));
    core.set_datasets(vec![dataset("other", &["train"]), dataset("tiny", parts)]);
    measures(
        &core,
        losses.iter().map(|(run, loss)| info(run, *loss)).collect(),
    );
    (harness, core)
}

/// Presses the control `label` once it is in view, and goes on for a few frames only.
fn press(harness: &mut Window, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(role, label).click();
    harness.run_steps(3);
}

/// Presses the button `label` and waits until the work it started has ended.
fn click(harness: &mut Window, label: &str) {
    press(harness, Role::Button, label);
    wait(harness);
}

/// Picks `entry` from the list `list`.
fn pick(harness: &mut Window, list: &str, entry: &str) {
    press(harness, Role::ComboBox, list);
    harness.get_by_role_and_label(Role::Button, entry).click();
    wait(harness);
}

fn is_off(harness: &Window, label: &str) -> bool {
    harness
        .get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

const OPEN: &str = "Check on unseen data…";

/// Opens the evaluation of runs on data, which stands behind "…" above the table of runs.
#[track_caller]
fn enter(harness: &mut Window) {
    click(harness, "More for the runs");
    click(harness, OPEN);
}
const BACK: &str = "Back to the comparison";
const GROUPS: &str = "Groups with several seeds";

#[test]
fn chosen_runs_are_evaluated_on_held_out_data_and_say_what_the_numbers_rest_on() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-runs", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    enter(&mut harness);
    assert!(shows(&harness, "Unseen data is the part of the dataset"));
    click(&mut harness, "Check now (2)");
    assert!(shows(&harness, "Loss 2.5."));
    assert!(shows(&harness, "Loss 1.25."));
    assert!(shows(
        &harness,
        "Based on 48 examples with 768 places in all."
    ));
    assert!(shows(&harness, "The model guessed right in 25%"));
    assert!(shows(&harness, "Checkpoint after step 4."));
    assert!(shows(&harness, "Each number comes from a single run."));
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked.len(), 2);
    for (_, choice) in &asked {
        assert_eq!(choice.dataset_file.as_deref(), Some("data/tiny.json"));
        assert_eq!(choice.split, "validation");
        assert_eq!(choice.step, None);
    }
    let reached = &harness.state().state().milestones;
    assert!(reached.contains(&Milestone::EvaluatedARun));
    assert_named(&harness);
    assert_idle(&mut harness);
    // The comparison is still there behind it.
    click(&mut harness, BACK);
    assert!(!shows(&harness, "Loss 1.25."));
    assert!(shows(&harness, "Not decided yet"));
}

/// The simple view calls a dataset that has a title by it, here as in the recipe.
#[test]
fn a_dataset_with_a_title_is_called_by_it() {
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-title", two_runs(), &parts, &[("a-1", 2.5)]);
    let mut titled = dataset("tiny", &parts);
    titled.manifest.title = Some("Example sentences".to_owned());
    core.set_datasets(vec![titled]);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    click(&mut harness, "Check now (1)");
    assert!(shows(
        &harness,
        "On the part “For checking” of the dataset “Example sentences”."
    ));
}

#[test]
fn a_number_that_rests_on_a_single_example_says_so() {
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-one-example", two_runs(), &parts, &[]);
    let single = EvaluationInfo {
        correct: Some(4),
        positions: 16,
        sequences: 1,
        ..info("a-1", 2.5)
    };
    measures(&core, vec![single]);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    click(&mut harness, "Check now (1)");
    assert!(shows(&harness, "Loss 2.5."));
    assert!(shows(
        &harness,
        "Based on the only example there is, with 16 places."
    ));
    assert!(shows(&harness, "take the number as a rough direction only"));
    assert!(!shows(&harness, "Based on 1 examples"));
}

#[test]
fn without_a_held_out_part_none_is_preselected_and_a_sentence_says_why() {
    let losses = [("a-1", 2.5)];
    let (mut harness, core) = window("evaluate-no-part", two_runs(), &["train"], &losses);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    assert!(shows(&harness, "This dataset has no unseen data"));
    assert!(shows(
        &harness,
        "in the area “Data” with “Keep a part as unseen data…”"
    ));
    assert!(shows(&harness, "Choose a part of the dataset first."));
    assert!(is_off(&harness, "Check now (1)"));
    // The part the run learned from can be chosen, with a warning.
    pick(&mut harness, "Part", "For learning");
    assert!(shows(&harness, "This is the data the run was trained on"));
    assert!(!is_off(&harness, "Check now (1)"));
    click(&mut harness, "Check now (1)");
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked[0].1.split, "train");
}

#[test]
fn a_part_held_back_later_is_not_called_unseen() {
    let losses = [("a-1", 2.5)];
    let test = "evaluate-other-dataset";
    let (mut harness, core) = window(test, two_runs(), &["train"], &losses);
    let parts = ["train", "validation"];
    let datasets = vec![dataset("tiny", &["train"]), dataset("tiny_parts", &parts)];
    core.set_datasets(datasets);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    let other = "The run, or one it goes on from, learned from another dataset.";
    assert!(!shows(&harness, other));
    pick(&mut harness, "Dataset", "tiny_parts");
    assert!(shows(&harness, other));
    assert!(!shows(&harness, "Unseen data is the part of the dataset"));
}

#[test]
fn a_run_that_goes_on_from_another_is_held_to_what_that_one_learned_too() {
    let mut first = recipe(1, 0.001);
    first.data = "data/story.json".to_owned();
    let mut next = recipe(2, 0.001);
    next.start = Some(StartWeights::Run {
        run: "a-1".to_owned(),
        step: None,
    });
    let runs = vec![
        run("a-1", first, &[4.0, 3.0]),
        run("b-1", next, &[3.0, 2.0]),
    ];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-built-on", runs, &parts, &[]);
    core.set_datasets(vec![dataset("story", &["train"]), dataset("tiny", &parts)]);
    choose(&mut harness, "b-1");
    enter(&mut harness);
    // The part held out of its own dataset may have been made from what `a-1` learned.
    let other = "The run, or one it goes on from, learned from another dataset.";
    assert!(shows(&harness, other));
    // And what `a-1` learned from is known to it for certain.
    pick(&mut harness, "Dataset", "story");
    pick(&mut harness, "Part", "For learning");
    assert!(!shows(&harness, other));
    assert!(shows(
        &harness,
        "This is the data the run was trained on, or a run it goes on from"
    ));
}

#[test]
fn a_run_that_goes_on_from_a_deleted_one_may_know_the_part() {
    let mut next = recipe(2, 0.001);
    next.start = Some(StartWeights::Run {
        run: "a-1".to_owned(),
        step: None,
    });
    let runs = vec![
        run("b-1", next, &[3.0, 2.0]),
        run("c-1", recipe(1, 0.001), &[4.0, 3.0]),
    ];
    let parts = ["train", "validation"];
    let (mut harness, _core) = window("evaluate-built-on-gone", runs, &parts, &[]);
    choose(&mut harness, "b-1");
    enter(&mut harness);
    let gone = "A run this one goes on from is no longer in the project";
    assert!(shows(&harness, gone));
    // Its own data is known to it for certain.
    pick(&mut harness, "Part", "For learning");
    assert!(!shows(&harness, gone));
    assert!(shows(&harness, "This is the data the run was trained on"));
}

#[test]
fn a_loss_on_data_the_model_may_know_says_so_beside_the_number() {
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-may-know", two_runs(), &parts, &[]);
    let other = "The run, or one it goes on from, learned from another dataset.";
    let gone = "A run this one goes on from is no longer in the project";
    let own = "This is the data the run was trained on, or a run it goes on from";
    choose(&mut harness, "a-1");
    enter(&mut harness);
    for (trained_on, other_data, start_unknown, shown) in [
        (false, false, false, None),
        (false, false, true, Some(gone)),
        (false, true, true, Some(other)),
        (true, true, true, Some(own)),
    ] {
        measures(
            &core,
            vec![EvaluationInfo {
                trained_on,
                other_data,
                start_unknown,
                ..info("a-1", 2.5)
            }],
        );
        click(&mut harness, "Check now (1)");
        assert!(shows(&harness, "Loss 2.5."));
        for text in [other, gone, own] {
            assert_eq!(shows(&harness, text), shown == Some(text), "{text}");
        }
    }
}

#[test]
fn an_earlier_checkpoint_can_be_chosen_for_a_single_run_only() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-step", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    press(
        &mut harness,
        Role::DisclosureTriangle,
        "Advanced: checkpoint",
    );
    wait(&mut harness);
    pick(&mut harness, "Checkpoint", "after step 4");
    click(&mut harness, "Check now (1)");
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked[0].1.step, Some(4));
    // With a second run the choice is gone, and does not go on unseen for both.
    choose(&mut harness, "b-1");
    click(&mut harness, "Check now (2)");
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked.len(), 3);
    assert!(asked[1..].iter().all(|(_, choice)| choice.step.is_none()));
}

#[test]
fn a_part_whose_file_changed_cannot_be_evaluated_on() {
    let losses = [("a-1", 2.5)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-changed", two_runs(), &parts, &losses);
    let mut damaged = dataset("tiny", &parts);
    damaged.splits[1].1 = SplitIntegrity::Missing;
    core.set_datasets(vec![damaged]);
    choose(&mut harness, "a-1");
    enter(&mut harness);
    assert!(shows(&harness, "The file of this part is missing"));
    assert!(is_off(&harness, "Check now (1)"));
}

#[test]
fn runs_that_cannot_be_evaluated_say_why() {
    let mut runs = two_runs();
    runs[0].summary.has_checkpoint = false;
    runs[1].summary.state = RunState::Running;
    let (mut harness, _core) = window("evaluate-not-ready", runs, &["train"], &[]);
    enter(&mut harness);
    assert!(shows(&harness, "No run is selected"));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    assert!(shows(&harness, "a-1: has no checkpoint"));
    assert!(shows(&harness, "b-1: still runs."));
}

#[test]
fn an_evaluation_shows_its_progress_and_can_be_stopped() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-stop", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    enter(&mut harness);
    core.inner.hold(CoreMethod::EvaluateRun);
    press(&mut harness, Role::Button, "Check now (2)");
    assert!(shows(&harness, "Checking a-1 (1 of 2)"));
    // The view and the status bar both offer to cancel the task.
    harness
        .get_all_by_role_and_label(Role::Button, "Cancel")
        .next()
        .unwrap()
        .click();
    wait(&mut harness);
    assert!(shows(&harness, "The check was stopped."));
    core.inner.release(CoreMethod::EvaluateRun);
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.len());
    assert_eq!(asked, 1, "the second run was never asked for");
    // It can be started again.
    click(&mut harness, "Check now (2)");
    assert!(shows(&harness, "Loss 1.25."));
}

/// Two runs of one minute and one of the next. The table tells the first two apart by their
/// seconds.
const OF_A_MINUTE: [(&str, &str); 3] = [
    ("run-20261223-015105", "Run of 23 Dec, 01:51:05"),
    ("run-20261223-015148", "Run of 23 Dec, 01:51:48"),
    ("run-20261223-015230", "Run of 23 Dec, 01:52"),
];

fn runs_of_a_minute() -> Vec<MadeRun> {
    let seeds = OF_A_MINUTE.iter().zip(1..);
    seeds
        .map(|((name, _), seed)| run(name, recipe(seed, 0.001), &[4.0, 3.0, 2.0, 1.0]))
        .collect()
}

#[test]
fn a_check_calls_a_run_as_the_table_does() {
    let parts = ["train", "validation"];
    let (one, called) = OF_A_MINUTE[0];
    let losses = [(one, 1.25)];
    let (mut harness, core) = window("evaluate-as-in-table", runs_of_a_minute(), &parts, &losses);
    // The other run of the minute is not checked, but it stands in the table.
    choose(&mut harness, called);
    enter(&mut harness);
    core.inner.hold(CoreMethod::EvaluateRun);
    press(&mut harness, Role::Button, "Check now (1)");
    let running = format!("Checking {called} (1 of 1)");
    assert!(shows(&harness, &running), "“{running}” is shown");
    core.inner.release(CoreMethod::EvaluateRun);
    wait(&mut harness);
    assert!(shows(&harness, "Loss 1.25."));
    assert_eq!(without_seconds(&harness, "23 Dec, 01:51"), [""; 0]);
}

#[test]
fn the_runs_of_a_group_are_called_as_in_the_table() {
    let parts = ["train", "validation"];
    let losses = OF_A_MINUTE.map(|(name, _)| (name, 1.25));
    let runs = runs_of_a_minute();
    let members: Vec<(u64, Option<&MadeRun>)> = (1..).zip(runs.iter().map(Some)).collect();
    let groups = vec![group("group-a", &members)];
    let (mut harness, core) = window("evaluate-group-in-table", runs.clone(), &parts, &losses);
    core.set_groups(groups);
    enter(&mut harness);
    click(&mut harness, GROUPS);
    pick(&mut harness, "Group to check", "group-a");
    click(&mut harness, "Check the finished runs (3)");
    press(&mut harness, Role::DisclosureTriangle, "Each run by itself");
    wait(&mut harness);
    for (_, called) in OF_A_MINUTE {
        let line = format!("{called}: Loss 1.25.");
        assert!(shows(&harness, &line), "“{line}” is shown");
    }
}

#[test]
fn a_run_that_cannot_be_evaluated_keeps_no_other_from_it() {
    // The core knows nothing of a-1.
    let losses = [("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, _core) = window("evaluate-one-fails", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    enter(&mut harness);
    click(&mut harness, "Check now (2)");
    assert!(shows(&harness, "Not checked (EL-WB-101)."));
    assert!(shows(&harness, "The check did not work"));
    assert!(shows(&harness, "Loss 1.25."));
}

/// A checkpoint of an earlier version of the built-in blocks gives no number, and the card
/// names that reason instead of the general one for checkpoints.
#[test]
fn a_checkpoint_of_other_built_in_blocks_is_refused_with_its_reason() {
    let losses = [("a-1", 2.5)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-other-blocks", two_runs(), &parts, &losses);
    let failure = CoreFailure::other(
        "EL-ENGINE-029",
        "checkpoint \"step4.safetensors\": was written for this model and recipe, but by an \
         earlier version of the built-in blocks (EL-ENGINE-029)",
    );
    core.inner
        .set_failure(CoreMethod::EvaluateRun, Some(failure));
    choose(&mut harness, "a-1");
    enter(&mut harness);
    click(&mut harness, "Check now (1)");
    assert!(shows(&harness, "Not checked (EL-ENGINE-029)."));
    assert!(shows(
        &harness,
        "The checkpoint was written by an earlier version of the built-in blocks"
    ));
    assert!(!shows(&harness, "Loss 2.5."));
}

#[test]
fn datasets_that_cannot_be_read_or_are_missing_say_so() {
    let (mut harness, core) = window("evaluate-datasets", two_runs(), &["train"], &[]);
    let failure = CoreFailure::other("EL-WB-101", "the data folder is gone");
    core.inner.set_failure(CoreMethod::Datasets, Some(failure));
    choose(&mut harness, "a-1");
    enter(&mut harness);
    assert!(shows(&harness, "The datasets could not be read"));
    assert!(is_off(&harness, "Check now (1)"));
    core.inner.set_failure(CoreMethod::Datasets, None);
    core.set_datasets(Vec::new());
    click(&mut harness, "Try again");
    assert!(shows(&harness, "The project has no dataset yet."));
    assert!(is_off(&harness, "Check now (1)"));
}

/// The group `name` of `members`: seed and run, none for a seed not started yet.
fn group(name: &str, members: &[(u64, Option<&MadeRun>)]) -> SeedGroupInfo {
    SeedGroupInfo {
        group: SeedGroupId::new(name),
        graph: "graphs/tiny.json".to_owned(),
        steps: 4,
        members: members
            .iter()
            .map(|(seed, run)| SeedMember {
                seed: *seed,
                run: run.map(|run| run.summary.clone()),
                finished: run.is_some(),
            })
            .collect(),
    }
}

/// The window with the evaluation of groups open: the group `group-a` of the runs a-1, a-2
/// and a-3, and `group-b` of b-1, b-2 and b-3 with the same seeds.
fn group_window(test: &str, losses: &[(&str, f64)]) -> (Window, Arc<RunsCore>) {
    let a = variant("a", 0.001, &[1.0, 1.2, 1.1]);
    let b = variant("b", 0.003, &[0.5, 0.72, 0.61]);
    let members = |runs: &[MadeRun]| -> Vec<(u64, Option<MadeRun>)> {
        let seeds = 1..=runs.len() as u64;
        seeds.zip(runs.iter().cloned().map(Some)).collect()
    };
    let made = |name: &str, runs: &[MadeRun]| {
        let members = members(runs);
        let borrowed: Vec<(u64, Option<&MadeRun>)> = members
            .iter()
            .map(|(seed, run)| (*seed, run.as_ref()))
            .collect();
        group(name, &borrowed)
    };
    let groups = vec![made("group-a", &a), made("group-b", &b)];
    let runs: Vec<MadeRun> = a.into_iter().chain(b).collect();
    let parts = ["train", "validation"];
    let (mut harness, core) = window(test, runs, &parts, losses);
    core.set_groups(groups);
    enter(&mut harness);
    (harness, core)
}

const LOSSES: [(&str, f64); 6] = [
    ("a-1", 1.0),
    ("a-2", 1.2),
    ("a-3", 1.1),
    ("b-1", 0.5),
    ("b-2", 0.72),
    ("b-3", 0.61),
];

#[test]
fn a_group_of_three_runs_gives_a_mean_with_its_interval() {
    let (mut harness, core) = group_window("evaluate-group", &LOSSES);
    click(&mut harness, GROUPS);
    pick(&mut harness, "Group to check", "group-a");
    click(&mut harness, "Check the finished runs (3)");
    // The half width: t = 4.3027 for two degrees of freedom, times 0.1 / √3.
    assert!(shows(
        &harness,
        "Mean loss with its 95% interval: 1.1 ± 0.2484"
    ));
    assert!(shows(&harness, "Based on: 3 of 3 runs"));
    assert!(shows(&harness, "Based on 48 examples"));
    assert!(shows(&harness, "Spread: 0.1"));
    assert!(shows(&harness, "Range: 1 to 1.2"));
    assert!(!shows(&harness, "Do the two groups differ?"));
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|(_, choice)| choice.split == "validation"));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn two_groups_are_compared_and_their_curves_shown_with_the_design_of_their_seeds() {
    let (mut harness, _core) = group_window("evaluate-pair", &LOSSES);
    click(&mut harness, GROUPS);
    pick(&mut harness, "Group to check", "group-a");
    pick(&mut harness, "Compare with", "group-b");
    click(&mut harness, "Check the finished runs (6)");
    assert!(shows(&harness, "Do the two groups differ?"));
    assert!(shows(&harness, "Yes. Group group-b has the lower loss"));
    assert!(shows(&harness, "group-b minus group-a: -0.49."));
    assert!(shows(&harness, "Both groups have the same seeds"));
    click(&mut harness, "Compare the loss curves of both groups");
    assert!(shows(&harness, "6 of 6 selected"));
    open_details(&mut harness);
    assert!(shows(&harness, "Variant A: a-1, a-2, a-3 (seeds 1, 2, 3)"));
}

#[test]
fn two_groups_whose_losses_were_measured_in_different_ways_get_a_reason_and_no_verdict() {
    let (mut harness, core) = group_window("evaluate-other-loss", &LOSSES);
    click(&mut harness, GROUPS);
    pick(&mut harness, "Group to check", "group-a");
    pick(&mut harness, "Compare with", "group-b");
    type Change = fn(&mut LossMeasure);
    let changes: [(Change, &str); 4] = [
        (
            |measure| measure.loss.as_mut().unwrap().id = BlockId::new("own.loss"),
            "the groups use different losses",
        ),
        (
            |measure| measure.loss_sha256 = Some("1".repeat(64)),
            "the groups use different losses",
        ),
        (
            |measure| measure.data_sha256 = "1".repeat(64),
            "the groups were measured on different data",
        ),
        (
            |measure| measure.from_pairs = true,
            "one group learned from preference pairs",
        ),
    ];
    for (change, reason) in changes {
        let known = LOSSES.map(|(run, loss)| {
            let mut info = info(run, loss);
            if run.starts_with("b-") {
                change(&mut info.measure);
            }
            info
        });
        measures(&core, known.to_vec());
        click(&mut harness, "Check the finished runs (6)");
        assert!(shows(&harness, reason), "{reason}");
        assert!(!shows(&harness, "has the lower loss"), "{reason}");
        assert!(!shows(&harness, "group-b minus group-a"), "{reason}");
    }
}

#[test]
fn a_group_that_carries_no_interval_says_why_and_names_the_runs_not_counted() {
    let runs = variant("a", 0.001, &[1.0, 1.2]);
    let parts = ["train", "validation"];
    let losses = [("a-1", 1.0), ("a-2", 1.2)];
    let whole = group("group-a", &[(1, Some(&runs[0])), (2, Some(&runs[1]))]);
    let open_group = group("group-b", &[(1, Some(&runs[0])), (9, None)]);
    let (mut harness, core) = window("evaluate-few", runs, &parts, &losses);
    core.set_groups(vec![whole, open_group]);
    enter(&mut harness);
    click(&mut harness, GROUPS);
    pick(&mut harness, "Group to check", "group-a");
    click(&mut harness, "Check the finished runs (2)");
    assert!(shows(&harness, "Mean loss: 1.1"));
    assert!(shows(
        &harness,
        "No interval yet: 2 runs say very little about the spread; it takes at least 3."
    ));
    pick(&mut harness, "Group to check", "group-b");
    click(&mut harness, "Check the finished runs (1)");
    assert!(shows(&harness, "Based on: 1 of 2 runs"));
    assert!(shows(&harness, "One run has no spread."));
    assert!(shows(
        &harness,
        "Not counted: seed 9. It has not been started yet."
    ));
    assert!(shows(&harness, "The numbers are of the counted runs only."));
}

#[test]
fn a_group_evaluated_on_its_training_data_is_warned_about() {
    let (mut harness, core) = group_window("evaluate-group-trained", &LOSSES);
    let known = LOSSES.map(|(run, loss)| EvaluationInfo {
        trained_on: true,
        ..info(run, loss)
    });
    measures(&core, known.to_vec());
    click(&mut harness, GROUPS);
    assert!(!shows(&harness, "This is the data the run was trained on"));
    click(&mut harness, "Check the finished runs (3)");
    assert!(shows(&harness, "This is the data the run was trained on"));
}

#[test]
fn groups_have_a_view_for_none_for_a_failure_and_for_one_that_is_broken() {
    let (mut harness, core) = window("evaluate-no-groups", two_runs(), &["train"], &[]);
    // A core that offers no groups.
    enter(&mut harness);
    click(&mut harness, GROUPS);
    assert!(shows(&harness, "The groups could not be read"));
    core.set_groups(Vec::new());
    click(&mut harness, "Try again");
    assert!(shows(&harness, "No groups yet"));
    // The hint names the part of the area Train that both arrangements show.
    assert!(shows(&harness, "“Several seeds”"));
    // One group cannot be read; the other can, and has no finished run.
    let failure = CoreFailure::other("EL-CORE-106", "the file is cut off");
    core.set_groups(vec![group("group-a", &[(1, None)])]);
    core.inner.fake_seed_groups(|known| {
        known.groups = Some(vec![FakeSeedGroup::new("group-x", recipe(1, 0.001), &[1])]);
    });
    core.inner.set_failure(CoreMethod::SeedGroup, Some(failure));
    click(&mut harness, "The selected runs");
    click(&mut harness, GROUPS);
    assert!(shows(&harness, "The group group-x could not be read"));
    assert!(shows(&harness, "0 of 1 runs finished"));
    assert!(shows(&harness, "No run of this group is finished yet"));
    assert!(is_off(&harness, "Check the finished runs (0)"));
}

#[test]
fn the_way_in_and_back_goes_by_keyboard_and_keeps_the_focus() {
    let losses = [("a-1", 2.5)];
    let (mut harness, _core) = window("evaluate-keys", two_runs(), &["train"], &losses);
    let focused = |harness: &Window, label: &str| {
        let button = harness.get_by_role_and_label(Role::Button, label);
        button.accesskit_node().is_focused()
    };
    harness
        .get_by_role_and_label(Role::Button, "More for the runs")
        .focus();
    harness.key_press(Key::Enter);
    wait(&mut harness);
    harness.key_press(Key::ArrowDown);
    wait(&mut harness);
    assert!(focused(&harness, OPEN));
    harness.key_press(Key::Enter);
    wait(&mut harness);
    assert!(focused(&harness, BACK));
    harness.key_press(Key::Enter);
    wait(&mut harness);
    assert!(harness.query_by_label(BACK).is_none());
    // Back where the way began.
    assert!(focused(&harness, "More for the runs"));
}

#[test]
fn the_german_view_writes_german_numbers() {
    let mut setup = Setup::new(two_runs());
    setup.settings = Box::new(|settings| settings.language = Some(Language::De));
    let (mut harness, core) = open("evaluate-german", setup);
    core.set_datasets(vec![dataset("tiny", &["train", "validation"])]);
    measures(&core, vec![info("a-1", 2.25)]);
    choose(&mut harness, "a-1");
    click(&mut harness, "Mehr zu den Läufen");
    click(&mut harness, "Auf ungesehenen Daten prüfen …");
    click(&mut harness, "Jetzt prüfen (1)");
    assert!(shows(&harness, "Verlust 2,25."));
    assert!(shows(
        &harness,
        "Auf dem Teil „Zum Prüfen“ des Datensatzes „tiny“."
    ));
    assert!(shows(&harness, "Beruht auf 48 Beispielen"));
}

/// The pane of a run in the area Train leads straight to the check of this one run on data
/// it has not seen, whatever was chosen in the area Compare before.
#[test]
fn a_run_in_the_area_train_leads_to_its_evaluation() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, _core) = window("evaluate-from-train", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    common::press(&mut harness, egui::Modifiers::CTRL, Key::Num4);
    wait(&mut harness);
    harness
        .get_all_by_role(Role::Button)
        .find(|button| {
            let label = button.accesskit_node().label();
            label.is_some_and(|label| label.starts_with("b-1 · finished"))
        })
        .expect("the list of runs shows the run")
        .click();
    wait(&mut harness);
    click(&mut harness, "Check on unseen data…");
    assert_eq!(
        harness.state().state().area,
        easylabs_workbench::Area::Compare
    );
    assert!(shows(&harness, "Check on unseen data"));
    // Nothing more to click: the check runs on the part held back.
    assert!(shows(&harness, "Loss 1.25."));
    assert!(!shows(&harness, "Loss 2.5."));

    // What was ticked before stays ticked, and this run came to it.
    let ticked = |harness: &Window, run: &str| {
        let row = harness.get_by_role_and_label(Role::CheckBox, run);
        row.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(ticked(&harness, "a-1"), "the choice to compare is gone");
    assert!(ticked(&harness, "b-1"));
    assert!(shows(&harness, "Only this run is checked."));
    click(&mut harness, "Check all ticked runs");
    assert!(shows(&harness, "Check now (2)"));
    assert!(!shows(&harness, "Only this run is checked."));
}

#[test]
fn the_button_of_the_result_checks_the_runs_on_unseen_data_at_once() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let parts = ["train", "validation"];
    let (mut harness, core) = window("evaluate-at-once", two_runs(), &parts, &losses);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    click(&mut harness, "Check on unseen data");
    assert!(shows(&harness, "Loss 2.5."));
    assert!(shows(&harness, "Loss 1.25."));
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|(_, choice)| choice.split == "validation"));
}

#[test]
fn without_a_held_out_part_the_button_of_the_result_starts_nothing() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let (mut harness, core) = window("evaluate-not-at-once", two_runs(), &["train"], &losses);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    click(&mut harness, "Check on unseen data");
    assert!(shows(&harness, "Choose a part of the dataset first."));
    let asked = core.inner.fake_evaluate(|evaluate| evaluate.asked.clone());
    assert!(
        asked.is_empty(),
        "nothing is checked on what the runs learned"
    );
}

#[test]
fn going_back_from_the_check_keeps_the_focus_on_the_button_of_the_result() {
    let losses = [("a-1", 2.5), ("b-1", 1.25)];
    let (mut harness, _core) = window("evaluate-result-keys", two_runs(), &["train"], &losses);
    let focused = |harness: &Window, label: &str| {
        let button = harness.get_by_role_and_label(Role::Button, label);
        button.accesskit_node().is_focused()
    };
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    let check = "Check on unseen data";
    harness.get_by_role_and_label(Role::Button, check).focus();
    harness.key_press(Key::Enter);
    wait(&mut harness);
    assert!(focused(&harness, BACK));
    harness.key_press(Key::Enter);
    wait(&mut harness);
    assert!(focused(&harness, check));
}
