//! Deleting runs in the window: the question whose safe answer has the keyboard, what follows from
//! it, what stands in the way, what is on screen once a run is gone, and several runs at once in
//! the area Compare. And freeing the space of a finished run, of which only the older checkpoints
//! go.

mod common;
mod compare_support;
mod train_support;
mod try_out_support;

use compare_support::{MadeRun, RunsCore, choose, open, open_more, recipe, run, shows, wait};
use easylabs_egui_kit::{a11y, testing::assert_named};
use easylabs_gui::App;
use easylabs_gui::areas::RunPhase;
use easylabs_i18n::Language;
use easylabs_ir::{Event, StartWeights};
use easylabs_workbench::{
    Core as _, CoreFailure, CoreMethod, LeftThere, RunId, RunPlace, RunState, RunUse, TaskContext,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::{Harness, Node};
use std::sync::Arc;
use std::time::{Duration, Instant};
use train_support::{interrupted, lab, standard, started, step};
use try_out_support::{TryOut, letters, offering};

type Window = Harness<'static, App>;

/// The runs of the tests, the oldest first.
const OLDEST: &str = "run-20261221-080000";
const OLDER: &str = "run-20261222-091502";
const NEWER: &str = "run-20261223-015127";
/// What the window calls them.
const NAMES: [&str; 3] = [
    "Run of 21 Dec, 08:00",
    "Run of 22 Dec, 09:15",
    "Run of 23 Dec, 01:51",
];

/// The bytes of each run: 48.0 MB.
const BYTES: u64 = 48 << 20;

/// The button in Train and the entry of the menu in Compare.
const DELETE_RUN: &str = "Delete run…";
const DELETE_CHOSEN: &str = "Delete the selected runs…";

const QUESTION: &str = "Delete the run of 23 Dec, 01:51?";
const FREE_SPACE: &str = "Free up space…";
const SPACE: &str = "Free up 72.0 MB?";
const SPACE_KEPT: &str = "The older checkpoints were not deleted";
const KEEP: &str = "Keep";
const DELETE: &str = "Delete";
const STAYED: &str = "The run of 23 Dec, 01:51 was not deleted";
const CLOSE: &str = "Close";
const AGAIN: &str = "Try again";

/// The area Train of a project with `runs`, the oldest first, all of them finished. The newest is
/// on screen.
fn train(test: &str, runs: &[&'static str], language: Language) -> TryOut {
    let models = runs.iter().map(|run| letters(run)).collect();
    let mut setup = try_out_support::Setup::new(offering(models)).language(language);
    setup.names = runs.to_vec();
    let mut window = setup.closed(test);
    window.core.fake_run_removal(|set| set.used.bytes = BYTES);
    window.press(Modifiers::CTRL, Key::Num4);
    window
}

/// The area Train of a project with one finished run, [`NEWER`], which has checkpoints of 24 MB
/// after each of its four steps.
fn four_checkpoints(test: &str, language: Language) -> TryOut {
    four_checkpoints_and(test, language, None)
}

/// The same with a recipe on screen that begins with the checkpoint of the run after `step` steps.
fn four_checkpoints_and(test: &str, language: Language, step: Option<u64>) -> TryOut {
    let mut setup = try_out_support::Setup::new(offering(vec![letters(NEWER)])).language(language);
    setup.names = vec![NEWER];
    setup.earlier = vec![1, 2, 3];
    setup.recipe_start = step.map(|step| StartWeights::Run {
        run: NEWER.to_owned(),
        step: Some(step),
    });
    let mut window = setup.closed(test);
    window
        .core
        .fake_run_removal(|set| set.checkpoint_bytes = 24 << 20);
    window.press(Modifiers::CTRL, Key::Num4);
    window
}

/// Three finished runs in the area Compare.
fn three() -> Vec<MadeRun> {
    [(OLDEST, 3.0), (OLDER, 2.0), (NEWER, 1.0)]
        .map(|(id, loss)| run(id, recipe(1, 0.001), &[4.0, loss]))
        .to_vec()
}

/// The area Compare with [`three`] runs, of which those with the names `ticked` are chosen.
fn compare(test: &str, ticked: &[&str]) -> (Window, Arc<RunsCore>) {
    let (mut harness, core) = open(test, compare_support::Setup::new(three()));
    for name in ticked {
        choose(&mut harness, name);
    }
    (harness, core)
}

/// The button `label`.
#[track_caller]
fn button<'a>(harness: &'a Window, label: &'a str) -> Node<'a> {
    harness.get_by_role_and_label(Role::Button, label)
}

fn has_button(harness: &Window, label: &str) -> bool {
    harness
        .query_by_role_and_label(Role::Button, label)
        .is_some()
}

/// Why the button `label` is off; none if it can be used.
#[track_caller]
fn off_because(harness: &Window, label: &str) -> Option<String> {
    let button = button(harness, label);
    let node = button.accesskit_node();
    node.is_disabled()
        .then(|| node.description().unwrap_or_default())
}

/// The name of the control that has the keyboard.
fn focused(harness: &Window) -> String {
    let mut nodes = harness.root().children_recursive();
    let focused = nodes.find(|node| node.is_focused());
    focused
        .and_then(|node| node.accesskit_node().label())
        .unwrap_or_default()
}

/// What the window said last.
fn said(harness: &Window) -> String {
    a11y::announcement(&harness.ctx).unwrap_or_default()
}

/// Presses `key` and waits until the window rests.
#[track_caller]
fn press(harness: &mut Window, key: Key) {
    harness.key_press(key);
    wait(harness);
}

/// Presses the button `label` with the keyboard and waits until the window rests.
#[track_caller]
fn press_button(harness: &mut Window, label: &str) {
    button(harness, label).focus();
    harness.run();
    press(harness, Key::Enter);
}

/// Gives the answer `label` to the question `title`. The window goes on with the next frame.
#[track_caller]
fn answer(harness: &Window, title: &str, label: &str) {
    let question = harness.get_by_role_and_label(Role::Dialog, title);
    question
        .get_by_role_and_label(Role::Button, label)
        .click_accesskit();
}

/// Gives the answer `label` to the question `title` and waits until the window rests.
#[track_caller]
fn answer_and_wait(harness: &mut Window, title: &str, label: &str) {
    answer(harness, title, label);
    wait(harness);
}

/// Runs the first action the search finds for `words`.
#[track_caller]
fn search(harness: &mut Window, words: &str) {
    harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    wait(harness);
    harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text(words);
    harness.run();
    press(harness, Key::Enter);
}

/// Shows the run in the list whose line begins with `line`.
#[track_caller]
fn show(harness: &mut Window, line: &str) {
    harness.get_by_label_contains(line).click_accesskit();
    wait(harness);
}

/// Chooses the entry of the menu in Compare that deletes the runs that are ticked.
#[track_caller]
fn delete_chosen(harness: &mut Window) {
    open_more(harness);
    button(harness, DELETE_CHOSEN).click_accesskit();
    wait(harness);
}

/// Whether the run called `name` is ticked in Compare.
#[track_caller]
fn is_ticked(harness: &Window, name: &str) -> bool {
    let row = harness.get_by_role_and_label(Role::CheckBox, name);
    row.accesskit_node().toggled() == Some(Toggled::True)
}

/// A core that refuses with the code `code`.
fn refusal(code: &str) -> CoreFailure {
    CoreFailure::other(code, "the core said why")
}

/// Draws frames until `done`, also while a call of the core is held and the window has work.
#[track_caller]
fn step_until(harness: &mut Window, what: &str, done: impl Fn(&Window) -> bool) {
    let started = Instant::now();
    while !done(harness) {
        assert!(
            started.elapsed() < common::PATIENCE,
            "gave up waiting: {what}"
        );
        std::thread::sleep(Duration::from_millis(1));
        harness.step();
    }
}

/// Whether the last frame gave the window `command`.
fn commanded(harness: &Window, command: &ViewportCommand) -> bool {
    let output = &harness.output().viewport_output;
    output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(command))
}

#[test]
fn a_run_goes_only_after_a_question_whose_safe_answer_has_the_keyboard() {
    let mut window = train("remove-run-asked", &[OLDER, NEWER], Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    assert!(shows(harness, "Run of 23 Dec, 01:51: finished"));
    let hint = button(harness, DELETE_RUN).accesskit_node().description();
    let expected = "Deletes its model and its curve. EasyLabs asks first.";
    assert_eq!(hint.as_deref(), Some(expected));

    for safe in [Key::Enter, Key::Escape] {
        press_button(harness, DELETE_RUN);
        assert!(shows(harness, QUESTION));
        assert!(shows(
            harness,
            "Its model and its curve are lost for good, which frees 48.0 MB. \
             Data, graph and recipe stay."
        ));
        assert_eq!(focused(harness), KEEP);
        assert_named(harness);
        press(harness, safe);
        assert!(!shows(harness, QUESTION), "{safe:?}");
        assert_eq!(focused(harness), DELETE_RUN, "{safe:?}: where it began");
    }
    assert_eq!(core.calls(CoreMethod::RemoveRun), 0);

    press_button(harness, DELETE_RUN);
    answer_and_wait(harness, QUESTION, DELETE);
    assert_eq!(core.calls(CoreMethod::RemoveRun), 1);
    assert_eq!(
        said(harness),
        "Run of 23 Dec, 01:51 deleted. 48.0 MB are free again."
    );
    assert!(!shows(harness, QUESTION));
}

#[test]
fn the_space_of_a_finished_run_is_freed_only_after_a_question_that_says_how_much_it_is() {
    let mut window = four_checkpoints("free-space-asked", Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    let hint = button(harness, FREE_SPACE).accesskit_node().description();
    let expected = "Deletes the older checkpoints of this run. EasyLabs asks first.";
    assert_eq!(hint.as_deref(), Some(expected));
    for safe in [Key::Enter, Key::Escape] {
        press_button(harness, FREE_SPACE);
        assert!(shows(harness, SPACE));
        assert!(shows(
            harness,
            "Deletes 3 of 4 checkpoints of the run of 23 Dec, 01:51 for good. \
             The finished model and its curve stay."
        ));
        assert!(!shows(harness, "Also stays"));
        assert_eq!(focused(harness), KEEP);
        assert_named(harness);
        press(harness, safe);
        assert!(!shows(harness, SPACE), "{safe:?}");
        assert_eq!(focused(harness), FREE_SPACE, "{safe:?}: where it began");
    }
    assert_eq!(core.calls(CoreMethod::RemoveSpareCheckpoints), 0);

    press_button(harness, FREE_SPACE);
    answer_and_wait(harness, SPACE, DELETE);
    assert_eq!(core.calls(CoreMethod::RemoveSpareCheckpoints), 1);
    assert_eq!(
        said(harness),
        "Older checkpoints deleted. 72.0 MB are free again."
    );
    // The run stays as it was, and there is nothing more to free.
    assert!(shows(harness, "Run of 23 Dec, 01:51: finished"));
    assert!(!shows(harness, SPACE) && !has_button(harness, FREE_SPACE));
    assert!(has_button(harness, DELETE_RUN));
}

/// Of a run with one checkpoint nothing can go, and neither of one that can go on.
#[test]
fn only_a_finished_run_with_older_checkpoints_offers_to_free_space() {
    let window = train("free-space-one", &[NEWER], Language::En);
    assert!(has_button(&window.harness, DELETE_RUN));
    assert!(!has_button(&window.harness, FREE_SPACE));

    let mut setup = try_out_support::Setup::new(offering(vec![letters(NEWER)]));
    setup.earlier = vec![1, 2, 3];
    setup.finished = false;
    let mut window = setup.closed("free-space-stopped");
    window.press(Modifiers::CTRL, Key::Num4);
    assert!(has_button(&window.harness, DELETE_RUN));
    assert!(!has_button(&window.harness, FREE_SPACE));
}

#[test]
fn a_checkpoint_something_begins_with_stays_and_the_question_says_so() {
    let mut window = four_checkpoints("free-space-begun", Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    core.fake_run_removal(|set| set.begun_with = vec![2]);
    press_button(harness, FREE_SPACE);
    assert!(shows(harness, "Free up 48.0 MB?"));
    assert!(shows(harness, "Deletes 2 of 4 checkpoints"));
    let stays = "Also stays, because another run or a recipe begins with it: step 2";
    assert!(shows(harness, stays));
    press(harness, Key::Escape);

    // Where every one is needed, nobody is asked.
    core.fake_run_removal(|set| set.begun_with = vec![1, 2, 3]);
    press_button(harness, FREE_SPACE);
    assert_eq!(
        said(harness),
        "No older checkpoint of this run can go: each one is still needed or write-protected."
    );
    assert!(!has_button(harness, KEEP));
    assert_eq!(core.calls(CoreMethod::RemoveSpareCheckpoints), 0);
}

/// Whoever chooses what the next run begins with need not have saved that: the window says it to
/// the core, which finds it in no file.
#[test]
fn the_checkpoint_the_recipe_on_screen_begins_with_stays() {
    let mut window = four_checkpoints_and("free-space-recipe", Language::En, Some(2));
    let core = Arc::clone(&window.core);
    let project = window.project.clone();
    let harness = &mut window.harness;
    press_button(harness, FREE_SPACE);
    assert!(shows(harness, "Deletes 2 of 4 checkpoints"));
    assert!(shows(
        harness,
        "another run or a recipe begins with it: step 2"
    ));
    answer_and_wait(harness, "Free up 48.0 MB?", DELETE);
    let mut steps = Vec::new();
    let mut take = |event: &Event| {
        if let Event::Checkpoint { step, .. } = event {
            steps.push(*step);
        }
    };
    let task = &TaskContext::detached();
    core.run_events(&project, &RunId::new(NEWER), task, &mut take)
        .unwrap();
    assert_eq!(steps, [2, 4]);
}

#[test]
fn checkpoints_that_cannot_go_stay_with_the_reason_and_can_be_tried_again() {
    let mut window = four_checkpoints("free-space-kept", Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    // Before the question, and between it and its answer.
    for method in [
        CoreMethod::SpareCheckpoints,
        CoreMethod::RemoveSpareCheckpoints,
    ] {
        core.set_failure(method, Some(refusal("EL-CORE-005")));
        press_button(harness, FREE_SPACE);
        if method == CoreMethod::RemoveSpareCheckpoints {
            answer_and_wait(harness, SPACE, DELETE);
        }
        assert!(shows(harness, SPACE_KEPT), "{}", method.name());
        assert!(shows(harness, "This run is in use right now"));
        assert_eq!(focused(harness), CLOSE);
        assert_named(harness);
        core.set_failure(method, None);
        answer_and_wait(harness, SPACE_KEPT, AGAIN);
        assert!(shows(harness, SPACE), "it asks before anything goes");
        assert_eq!(focused(harness), KEEP);
        press(harness, Key::Escape);
    }
    // Which one is needed stands in a file nobody can read.
    let unread = CoreMethod::SpareCheckpoints;
    core.set_failure(unread, Some(refusal("EL-CORE-197")));
    press_button(harness, FREE_SPACE);
    assert!(shows(harness, SPACE_KEPT));
    assert!(shows(
        harness,
        "cannot read a file that may need one of them"
    ));
    core.set_failure(unread, None);
    press(harness, Key::Escape);
    // What another program has open stays until the next time.
    core.fake_run_removal(|set| {
        set.left = vec!["runs/run-1/checkpoints/part1/step1.safetensors".to_owned()];
    });
    press_button(harness, FREE_SPACE);
    answer_and_wait(harness, SPACE, DELETE);
    assert!(said(harness).ends_with(
        "Some checkpoints stay for now, because another program has them open. Try again later."
    ));
}

#[test]
fn the_newest_run_left_comes_on_screen_and_after_the_last_one_there_is_none() {
    let mut window = train("remove-run-newest", &[OLDER, NEWER], Language::En);
    let harness = &mut window.harness;
    press_button(harness, DELETE_RUN);
    answer_and_wait(harness, QUESTION, DELETE);
    assert!(!shows(harness, "Run of 23 Dec, 01:51 ·"), "off the list");
    assert!(shows(harness, "Run of 22 Dec, 09:15 ·"));
    assert!(shows(harness, "Run of 22 Dec, 09:15: finished"));

    press_button(harness, DELETE_RUN);
    answer_and_wait(harness, "Delete the run of 22 Dec, 09:15?", DELETE);
    assert!(shows(harness, "No run yet"));
    assert!(!has_button(harness, DELETE_RUN), "nothing to delete");
    assert!(window.core.runs(&window.project).unwrap().is_empty());
}

#[test]
fn the_run_chosen_in_the_list_goes_and_not_the_newest() {
    let mut window = train("remove-run-chosen", &[OLDER, NEWER], Language::En);
    let harness = &mut window.harness;
    show(harness, "Run of 22 Dec, 09:15 ·");
    press_button(harness, DELETE_RUN);
    answer_and_wait(harness, "Delete the run of 22 Dec, 09:15?", DELETE);
    assert!(shows(harness, "Run of 23 Dec, 01:51: finished"));
    let left = window.core.runs(&window.project).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].run.as_str(), NEWER);
}

#[test]
fn what_follows_from_it_stands_there_only_where_it_is_so() {
    let lines = [
        "Cannot be continued afterwards: Run of 22 Dec, 09:15",
        "Recipes that need another starting point afterwards: second",
        "Runs that build on this: Run of 21 Dec, 08:00. They stay, but EasyLabs then no longer \
         knows which data they learned from first.",
        "It belongs to a repetition with several seeds. It is missing there afterwards.",
        "Files may still lie on workshop. EasyLabs does not delete them there.",
    ];
    // What a screen reader reads out with the question.
    let read_out = |harness: &Window| {
        let question = harness.get_by_role_and_label(Role::Dialog, QUESTION);
        question.accesskit_node().description().unwrap_or_default()
    };
    let mut window = train("remove-run-follows", &[OLDER, NEWER], Language::En);
    press_button(&mut window.harness, DELETE_RUN);
    for line in lines {
        assert!(!shows(&window.harness, line), "{line}");
        assert!(!read_out(&window.harness).contains(line), "{line}");
    }
    press(&mut window.harness, Key::Escape);

    window.core.fake_run_removal(|set| {
        set.used = RunUse {
            bytes: BYTES,
            needed_by: vec![OLDER.to_owned()],
            built_on_by: vec![OLDEST.to_owned()],
            recipes: vec!["recipes/second.json".to_owned()],
            groups: vec!["group-of-seeds".to_owned()],
            machines: vec!["workshop".to_owned()],
        };
    });
    press_button(&mut window.harness, DELETE_RUN);
    for line in lines {
        assert!(shows(&window.harness, line), "{line}");
        assert!(read_out(&window.harness).contains(line), "{line}");
    }
    assert_eq!(focused(&window.harness), KEEP);
}

/// Nobody is asked about a run that cannot go. The window says why, and what to do about it.
#[test]
fn a_run_that_cannot_go_stays_with_its_reason_and_can_be_tried_again() {
    let mut window = train("remove-run-refused", &[OLDER, NEWER], Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    for (code, words) in [
        (
            "EL-CORE-193",
            "something in its folder does not belong to it",
        ),
        // Its usual words are about a second job; here it is about any use.
        (
            "EL-CORE-005",
            "This run is in use right now, here or in another program.",
        ),
    ] {
        core.set_failure(CoreMethod::RunUse, Some(refusal(code)));
        press_button(harness, DELETE_RUN);
        assert!(!shows(harness, QUESTION), "{code}");
        assert!(shows(harness, STAYED), "{code}");
        assert!(shows(harness, words), "{code}: {words}");
        assert_eq!(focused(harness), CLOSE, "{code}");
        assert_named(harness);
        press(harness, Key::Escape);
        assert!(!shows(harness, STAYED), "{code}");
        assert_eq!(focused(harness), DELETE_RUN, "{code}: where it began");
    }

    // What was in the way is gone while the window still says so.
    press_button(harness, DELETE_RUN);
    core.set_failure(CoreMethod::RunUse, None);
    answer_and_wait(harness, STAYED, AGAIN);
    assert!(shows(harness, QUESTION), "it asks before anything goes");
    assert_eq!(focused(harness), KEEP);
    assert_eq!(core.calls(CoreMethod::RemoveRun), 0);
}

/// Something can take hold of the run between the question and its answer.
#[test]
fn a_run_that_stays_at_the_last_moment_is_still_there() {
    let mut window = train("remove-run-held", &[OLDER, NEWER], Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    press_button(harness, DELETE_RUN);
    core.set_failure(CoreMethod::RemoveRun, Some(refusal("EL-CORE-195")));
    answer_and_wait(harness, QUESTION, DELETE);
    assert!(shows(harness, STAYED));
    assert!(shows(harness, "another program has something of it open"));
    assert!(shows(harness, "Run of 23 Dec, 01:51: finished"));
    assert!(shows(harness, "Run of 23 Dec, 01:51 ·"), "on the list");
    assert_eq!(focused(harness), CLOSE);

    core.set_failure(CoreMethod::RemoveRun, None);
    answer_and_wait(harness, STAYED, AGAIN);
    answer_and_wait(harness, QUESTION, DELETE);
    assert_eq!(
        said(harness),
        "Run of 23 Dec, 01:51 deleted. 48.0 MB are free again."
    );
    assert_eq!(window.core.runs(&window.project).unwrap().len(), 1);
}

#[test]
fn a_run_somebody_else_deleted_meanwhile_counts_as_deleted() {
    let mut window = train("remove-run-faster", &[OLDER, NEWER], Language::En);
    press_button(&mut window.harness, DELETE_RUN);
    let run = RunId::new(NEWER);
    let task = TaskContext::detached();
    window
        .core
        .remove_run(&window.project, &run, &task)
        .unwrap();
    let gone = refusal("EL-CORE-006");
    window.core.set_failure(CoreMethod::RemoveRun, Some(gone));
    let harness = &mut window.harness;
    answer_and_wait(harness, QUESTION, DELETE);
    assert_eq!(said(harness), "Run of 23 Dec, 01:51 deleted.");
    assert!(shows(harness, "Run of 22 Dec, 09:15: finished"));
}

#[test]
fn a_run_that_computes_cannot_be_deleted_and_the_button_says_why() {
    const WHY: &str = "This run is computing right now. Pause it, then you can delete it.";
    let mut window = train("remove-run-computing", &[OLDER, NEWER], Language::En);
    window.begin_training();
    let harness = &mut window.harness;
    button(harness, "Refresh").click_accesskit();
    wait(harness);
    show(harness, "run-3 · running");
    assert_eq!(off_because(harness, DELETE_RUN).as_deref(), Some(WHY));

    // The reason shows under the pointer, too.
    assert!(!shows(harness, WHY));
    button(harness, DELETE_RUN).scroll_to_me();
    harness.run();
    let place = button(harness, DELETE_RUN).rect().center();
    harness.hover_at(place);
    harness.run_steps(60);
    assert!(shows(harness, WHY));

    // The others can go meanwhile.
    show(harness, "Run of 22 Dec, 09:15 ·");
    assert_eq!(off_because(harness, DELETE_RUN), None);
}

/// The run of this window stays on screen until it ends, so the button speaks about no other one.
/// It says where the others go meanwhile: nobody has to stop a training to delete an old run.
#[test]
fn while_this_window_computes_the_button_says_where_the_other_runs_go() {
    let (entry, log) = interrupted("run-old", 5);
    let setup = train_support::Setup::default();
    let mut lab = lab("remove-run-own-job", setup, |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    assert_eq!(off_because(&lab.harness, DELETE_RUN), None);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    assert_eq!(
        off_because(&lab.harness, DELETE_RUN).as_deref(),
        Some(
            "This run is computing right now. Pause it, then you can delete it. \
             You delete other runs in “Compare” meanwhile."
        )
    );
}

/// Here nobody can tell whether it still computes there. Files alone are no reason to keep it.
#[test]
fn a_run_that_may_compute_on_another_machine_cannot_be_deleted() {
    const WHY: &str = "This run may still be computing on another machine. \
                       Connect to it to pause it, or go on without the machine.";
    for (left, why) in [(LeftThere::Run, Some(WHY)), (LeftThere::Files, None)] {
        let (mut entry, log) = interrupted("run-0", 40);
        entry.resumable = false;
        entry.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left,
        });
        let setup = train_support::Setup::default();
        let lab = lab("remove-run-elsewhere", setup, |core, recipe| {
            standard(core, recipe).with_run(entry, log, Some(200))
        });
        assert_eq!(off_because(&lab.harness, DELETE_RUN).as_deref(), why);
    }
}

/// What EasyLabs still has to fetch from there may be one of the checkpoints.
#[test]
fn a_run_with_files_on_another_machine_keeps_its_older_checkpoints() {
    const WHY: &str = "Files of this run may still lie on another machine. \
                       Connect to it first, or go on without the machine.";
    for (left, why) in [(LeftThere::Nothing, None), (LeftThere::Files, Some(WHY))] {
        let (mut entry, mut log) = interrupted("run-0", 40);
        (entry.phase, entry.resumable) = (RunPhase::Finished, false);
        entry.last_step = Some(80);
        entry.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left,
        });
        log.events.push(Event::Checkpoint {
            step: 80,
            file: "checkpoints/part1/step80.safetensors".to_owned(),
            sha256: "0".repeat(64),
        });
        log.events.push(Event::Finished {
            step: 80,
            loss: 1.0,
        });
        let setup = train_support::Setup::default();
        let lab = lab("free-space-elsewhere", setup, |core, recipe| {
            standard(core, recipe).with_run(entry, log, Some(80))
        });
        assert_eq!(off_because(&lab.harness, FREE_SPACE).as_deref(), why);
    }
}

/// A run nobody can read is the first one to go. It does not come on screen by itself.
#[test]
fn a_run_that_cannot_be_read_can_be_deleted_once_it_is_chosen() {
    let (entry, log) = interrupted("run-old", 5);
    let setup = train_support::Setup::default();
    let mut lab = lab("remove-run-unreadable", setup, |core, recipe| {
        standard(core, recipe)
            .with_run(entry, log, Some(10))
            .with_unreadable_logs()
    });
    assert_eq!(
        off_because(&lab.harness, DELETE_RUN).as_deref(),
        Some("Choose a run in the list first.")
    );
    show(&mut lab.harness, "run-old · interrupted");
    assert_eq!(off_because(&lab.harness, DELETE_RUN), None);
}

#[test]
fn in_a_project_that_is_open_for_reading_only_no_run_is_deleted() {
    let mut window = train("remove-run-read-only", &[NEWER], Language::En);
    assert!(window.core.withdraw_approval(&window.project.folder));
    common::open_project(&mut window.harness);
    window.press(Modifiers::CTRL, Key::Num4);
    assert_eq!(
        off_because(&window.harness, DELETE_RUN).as_deref(),
        Some(
            "This project is open for reading only. \
             To delete, click “Approve…” at the top of the window."
        )
    );
}

/// The command that does the same names the run, so it shows once that run is gone and not while
/// the window still asks.
#[test]
fn the_search_finds_it_and_its_command_shows_once_the_run_is_gone() {
    let mut window = train("remove-run-search", &[OLDER, NEWER], Language::En);
    let harness = &mut window.harness;
    search(harness, "delete run");
    assert!(shows(harness, QUESTION));
    assert_eq!(focused(harness), KEEP);
    assert_eq!(harness.state().command_line(), None);
    answer_and_wait(harness, QUESTION, DELETE);
    let line = harness.state().command_line().unwrap_or_default();
    assert!(line.starts_with("easylabs remove-run "), "{line}");
    assert!(line.contains(NEWER), "{line}");
}

/// The same while older checkpoints go: nothing breaks it off, and the window closes after it.
#[test]
fn while_checkpoints_go_there_is_nothing_to_answer_and_the_window_closes_after_it() {
    let mut window = four_checkpoints("free-space-closing", Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    press_button(harness, FREE_SPACE);
    core.hold(CoreMethod::RemoveSpareCheckpoints);
    answer(harness, SPACE, DELETE);
    step_until(harness, "the checkpoints go", |harness| {
        shows(harness, "Deleting…")
    });
    assert!(!has_button(harness, KEEP) && !has_button(harness, DELETE));
    let viewports = &mut harness.input_mut().viewports;
    let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
    events.push(ViewportEvent::Close);
    harness.step();
    assert!(commanded(harness, &ViewportCommand::CancelClose));
    core.release(CoreMethod::RemoveSpareCheckpoints);
    step_until(harness, "the window closes", |harness| {
        commanded(harness, &ViewportCommand::Close)
    });
}

/// What was begun goes on to its end, and whoever closes the window waits for that.
#[test]
fn while_a_run_goes_there_is_nothing_to_answer_and_the_window_closes_after_it() {
    let mut window = train("remove-run-closing", &[OLDER, NEWER], Language::En);
    let core = Arc::clone(&window.core);
    let harness = &mut window.harness;
    press_button(harness, DELETE_RUN);
    core.hold(CoreMethod::RemoveRun);
    answer(harness, QUESTION, DELETE);
    step_until(harness, "the run goes", |harness| {
        shows(harness, "Deleting…")
    });
    assert!(!has_button(harness, KEEP) && !has_button(harness, DELETE));
    harness.key_press(Key::Escape);
    harness.run_steps(3);
    assert!(shows(harness, QUESTION), "Escape does not end it");

    let viewports = &mut harness.input_mut().viewports;
    let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
    events.push(ViewportEvent::Close);
    harness.step();
    assert!(commanded(harness, &ViewportCommand::CancelClose));
    // It is answered already.
    assert!(!shows(harness, "the question whether runs are deleted"));
    core.release(CoreMethod::RemoveRun);
    step_until(harness, "the window closes", |harness| {
        commanded(harness, &ViewportCommand::Close)
    });
    assert_eq!(window.core.runs(&window.project).unwrap().len(), 1);
}

#[test]
fn try_it_lets_go_of_a_run_that_is_gone_and_asks_the_newest_left() {
    let now = |window: &TryOut, run: &str| window.format("try_out.model.now", &[("run", run)]);
    let mut window = train("remove-run-try-out", &[OLDER, NEWER], Language::En);
    window.open();
    assert!(window.shows(&now(&window, "Run of 23 Dec, 01:51")));
    window.click("try_out.ask");
    window.arrive(100);
    assert!(window.shows("Run of 23 Dec, 01:51, step 4"));

    window.press_node(Role::Button, DELETE_RUN);
    answer_and_wait(&mut window.harness, QUESTION, DELETE);
    window.rest();
    assert!(window.shows(&now(&window, "Run of 22 Dec, 09:15")));
    assert!(!window.shows("Run of 23 Dec, 01:51, step 4"), "its answer");
    window.click("try_out.ask");
    let asked = window.asked();
    let last = asked.last().map(|asked| asked.run.as_str());
    assert_eq!(last, Some(OLDER));
}

/// Two states of a run stand beside each other, and then the earlier one is deleted.
#[test]
fn try_it_goes_on_with_the_last_checkpoint_where_the_chosen_one_is_gone() {
    let mut window = four_checkpoints("free-space-try-out", Language::En);
    window.open();
    let beside = window.text("try_out.model.beside");
    window.press_node(Role::CheckBox, &beside);
    window.click("try_out.ask");
    window.arrive(100);
    assert!(window.shows("Run of 23 Dec, 01:51, step 2"));

    let mut model = letters(NEWER);
    model.checkpoints.retain(|checkpoint| checkpoint.step == 4);
    window
        .core
        .fake_try_out(|set| set.models = Some(vec![model]));
    window.press_node(Role::Button, FREE_SPACE);
    answer_and_wait(&mut window.harness, SPACE, DELETE);
    window.rest();
    window.click("try_out.ask");
    let asked = window.asked();
    assert_eq!(asked.len(), 4);
    for asked in &asked[2..] {
        let checkpoint = asked.checkpoint.as_deref().unwrap_or_default();
        assert!(checkpoint.ends_with("/step4.safetensors"), "{asked:?}");
    }
}

#[test]
fn the_german_window_asks_and_reports_in_german() {
    let mut window = train("remove-run-german", &[OLDER, NEWER], Language::De);
    let harness = &mut window.harness;
    press_button(harness, "Lauf löschen …");
    assert!(shows(
        harness,
        "Sein Modell und seine Kurve gehen für immer verloren und machen 48,0 MB frei. \
         Daten, Graph und Rezept bleiben."
    ));
    assert_eq!(focused(harness), "Behalten");
    answer_and_wait(harness, "Lauf vom 23.12., 01:51 löschen?", "Löschen");
    assert_eq!(
        said(harness),
        "Lauf vom 23.12., 01:51 gelöscht. 48,0 MB sind wieder frei."
    );

    let mut window = four_checkpoints("free-space-german", Language::De);
    let harness = &mut window.harness;
    press_button(harness, "Platz schaffen …");
    assert!(shows(
        harness,
        "Löscht 3 von 4 Checkpoints des Laufs vom 23.12., 01:51 für immer. \
         Das fertige Modell und die Kurve bleiben."
    ));
    answer_and_wait(harness, "72,0 MB frei machen?", "Löschen");
    assert_eq!(
        said(harness),
        "Ältere Checkpoints gelöscht. 72,0 MB sind wieder frei."
    );

    let mut setup = compare_support::Setup::new(three());
    setup.settings = Box::new(|settings| settings.language = Some(Language::De));
    let (mut harness, core) = open("remove-runs-german", setup);
    for name in [
        "Lauf vom 21.12., 08:00",
        "Lauf vom 22.12., 09:15",
        "Lauf vom 23.12., 01:51",
    ] {
        choose(&mut harness, name);
    }
    button(&harness, "Mehr zu den Läufen").click_accesskit();
    wait(&mut harness);
    button(&harness, "Gewählte Läufe löschen …").click_accesskit();
    wait(&mut harness);
    assert!(shows(
        &harness,
        "Ihre Modelle und ihre Kurven gehen für immer verloren und machen 144 MB frei. \
         Daten, Graphen und Rezepte bleiben."
    ));
    answer_and_wait(&mut harness, "3 Läufe löschen?", "Löschen");
    assert_eq!(said(&harness), "3 Läufe gelöscht. 144 MB sind wieder frei.");
    assert!(core.left().is_empty());
}

#[test]
fn in_compare_all_ticked_runs_go_after_one_question() {
    let (mut harness, core) = compare("remove-runs-all", &NAMES);
    delete_chosen(&mut harness);
    for text in [
        "Delete 3 runs?",
        "Run of 21 Dec, 08:00, Run of 22 Dec, 09:15, Run of 23 Dec, 01:51",
        "Their models and curves are lost for good, which frees 144 MB.",
    ] {
        assert!(shows(&harness, text), "{text}");
    }
    assert_eq!(focused(&harness), KEEP);
    assert_named(&harness);
    press(&mut harness, Key::Escape);
    assert_eq!(core.left().len(), 3);
    assert!(NAMES.iter().all(|name| is_ticked(&harness, name)));

    delete_chosen(&mut harness);
    answer_and_wait(&mut harness, "Delete 3 runs?", DELETE);
    assert!(core.left().is_empty());
    assert_eq!(said(&harness), "3 runs deleted. 144 MB are free again.");
    assert!(shows(&harness, "No runs yet"));
}

#[test]
fn in_compare_only_the_ticked_run_goes() {
    let (mut harness, core) = compare("remove-runs-one", &NAMES[1..2]);
    delete_chosen(&mut harness);
    answer_and_wait(&mut harness, "Delete the run of 22 Dec, 09:15?", DELETE);
    assert_eq!(core.left(), [OLDEST, NEWER]);
    assert!(shows(&harness, "0 of 2 selected"));

    // The search deletes what is ticked, too.
    choose(&mut harness, NAMES[2]);
    search(&mut harness, "delete run");
    answer_and_wait(&mut harness, QUESTION, DELETE);
    assert_eq!(core.left(), [OLDEST]);
}

/// Whoever chooses the entry with Enter still holds it when the question comes up. The entry is
/// gone then, and the button of its menu has the keyboard again after the answer.
#[test]
fn in_compare_the_button_of_the_menu_has_the_keyboard_after_the_answer() {
    const MORE: &str = "More for the runs";
    let (mut harness, core) = compare("remove-runs-keys", &NAMES[2..]);
    for (label, left) in [(KEEP, 3), (DELETE, 2)] {
        press_button(&mut harness, MORE);
        button(&harness, DELETE_CHOSEN).focus();
        harness.run();
        // Looking what has to do with the run takes some frames.
        core.inner.hold(CoreMethod::RunUse);
        harness.key_down(Key::Enter);
        harness.run_steps(6);
        assert!(!has_button(&harness, DELETE_CHOSEN), "the menu is closed");
        assert!(!shows(&harness, QUESTION), "nothing is asked yet");
        core.inner.release(CoreMethod::RunUse);
        wait(&mut harness);
        assert!(shows(&harness, QUESTION));
        harness.key_up(Key::Enter);
        harness.run();
        assert_eq!(focused(&harness), KEEP);

        press_button(&mut harness, label);
        assert!(!shows(&harness, QUESTION), "{label}");
        assert_eq!(core.left().len(), left, "{label}");
        assert_eq!(focused(&harness), MORE, "{label}: where it began");
    }
}

/// The area ticks the newest runs by itself. Were others ticked in the place of those that are
/// gone, the next "Delete" would take runs nobody chose.
#[test]
fn in_compare_nothing_is_ticked_in_the_place_of_deleted_runs() {
    let runs = (1..=7).map(|day| {
        let id = format!("run-2026120{day}-080000");
        run(&id, recipe(day, 0.001), &[4.0, 2.0])
    });
    let mut setup = compare_support::Setup::new(runs.collect());
    setup.first_choice = true;
    let (mut harness, core) = open("remove-runs-first-choice", setup);
    assert!(shows(&harness, "6 of 7 selected"));
    delete_chosen(&mut harness);
    answer_and_wait(&mut harness, "Delete 6 runs?", DELETE);
    assert_eq!(core.left(), ["run-20261201-080000"]);
    assert!(!is_ticked(&harness, "Run of 1 Dec, 08:00"));
}

#[test]
fn in_compare_the_entry_says_why_it_is_off() {
    let mut runs = three();
    runs[2].summary.state = RunState::Running;
    let setup = compare_support::Setup::new(runs);
    let (mut harness, _core) = open("remove-runs-off", setup);
    open_more(&mut harness);
    assert_eq!(
        off_because(&harness, DELETE_CHOSEN).as_deref(),
        Some("Tick the runs you want to delete first.")
    );
    press(&mut harness, Key::Escape);
    for name in &NAMES[1..] {
        choose(&mut harness, name);
    }
    open_more(&mut harness);
    assert_eq!(
        off_because(&harness, DELETE_CHOSEN).as_deref(),
        Some(
            "One of the selected runs is computing right now. \
             Pause it first, or take it out of the selection."
        )
    );
    press(&mut harness, Key::Escape);
    choose(&mut harness, NAMES[2]);
    open_more(&mut harness);
    assert_eq!(off_because(&harness, DELETE_CHOSEN), None);
}

/// If one of them cannot go, somebody has to look at that first: none goes until then.
#[test]
fn in_compare_none_goes_while_one_cannot() {
    let (mut harness, core) = compare("remove-runs-refused", &NAMES);
    core.keep(OLDER, Some(refusal("EL-CORE-193")));
    delete_chosen(&mut harness);
    assert!(!shows(&harness, "Delete 3 runs?"));
    let stayed = "The run of 22 Dec, 09:15 was not deleted";
    for text in [
        stayed,
        "something in its folder does not belong to it",
        "The other selected runs are still there, too.",
    ] {
        assert!(shows(&harness, text), "{text}");
    }
    assert_eq!(focused(&harness), CLOSE);
    assert_eq!(core.left().len(), 3);

    core.keep(OLDER, None);
    answer_and_wait(&mut harness, stayed, AGAIN);
    answer_and_wait(&mut harness, "Delete 3 runs?", DELETE);
    assert!(core.left().is_empty());
}

#[test]
fn in_compare_a_run_that_stays_at_the_last_moment_keeps_none_of_the_others() {
    let (mut harness, core) = compare("remove-runs-held", &NAMES);
    delete_chosen(&mut harness);
    core.keep(OLDER, Some(refusal("EL-CORE-195")));
    answer_and_wait(&mut harness, "Delete 3 runs?", DELETE);
    assert_eq!(core.left(), [OLDER]);
    let stayed = "The run of 22 Dec, 09:15 was not deleted";
    for text in [
        stayed,
        "another program has something of it open",
        "2 runs deleted. 96.0 MB are free again.",
    ] {
        assert!(shows(&harness, text), "{text}");
    }
    assert!(is_ticked(&harness, NAMES[1]), "it is still chosen");

    // Another try is only about the one that is left.
    core.keep(OLDER, None);
    answer_and_wait(&mut harness, stayed, AGAIN);
    answer_and_wait(&mut harness, "Delete the run of 22 Dec, 09:15?", DELETE);
    assert!(core.left().is_empty());
}

/// The runs a verdict lacks are looked for in the background, and somebody can delete one of them
/// meanwhile, in the area Train for example.
#[test]
fn in_compare_a_deleted_run_does_not_come_back_with_the_missing_ones() {
    const START: &str = "Start the missing runs";
    const B_3: &str = "Delete the run b-3?";
    let mut runs = compare_support::variant("a", 0.001, &[1.0, 1.1, 0.9]);
    runs.extend(compare_support::variant("b", 0.003, &[2.0, 2.2, 1.95]));
    let (mut harness, core) = open("remove-runs-missing", compare_support::Setup::new(runs));
    for name in ["a-1", "a-2", "a-3", "b-1"] {
        choose(&mut harness, name);
    }
    let gate = Arc::new(compare_support::Gate::default());
    core.hold_details(Arc::clone(&gate));
    button(&harness, START).click_accesskit();
    // The list is read again before that.
    step_until(&mut harness, "the runs are looked through", |harness| {
        let tasks = harness.state().running_tasks();
        tasks.iter().any(|task| task == "compare.task.missing")
    });

    // The newest run comes on screen there by itself.
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
    step_until(&mut harness, "the run can be deleted", |harness| {
        has_button(harness, DELETE_RUN) && off_because(harness, DELETE_RUN).is_none()
    });
    button(&harness, DELETE_RUN).click_accesskit();
    step_until(&mut harness, "the question", |harness| shows(harness, B_3));
    answer(&harness, B_3, DELETE);
    step_until(&mut harness, "the run goes", |harness| !shows(harness, B_3));
    assert_eq!(core.left(), ["a-1", "a-2", "a-3", "b-1", "b-2"]);

    gate.open();
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    wait(&mut harness);
    assert!(
        shows(&harness, "4 of 5 selected"),
        "{:?}",
        compare_support::labels(&harness)
    );
    assert!(has_button(&harness, START), "for what is missing now");
    assert_eq!(core.left(), ["a-1", "a-2", "a-3", "b-1", "b-2"]);
}

#[test]
fn in_compare_a_damaged_run_can_be_deleted() {
    let mut runs = three();
    runs[1].summary.state = RunState::Damaged;
    runs[1].summary.problem = Some(refusal("EL-CORE-007"));
    let (mut harness, core) = open("remove-runs-damaged", compare_support::Setup::new(runs));
    core.lose(OLDER);
    choose(&mut harness, NAMES[1]);
    delete_chosen(&mut harness);
    answer_and_wait(&mut harness, "Delete the run of 22 Dec, 09:15?", DELETE);
    assert_eq!(core.left(), [OLDEST, NEWER]);
}
