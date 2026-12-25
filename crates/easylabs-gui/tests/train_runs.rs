//! Starting a run, following it, pausing, continuing and cancelling it, and the list of
//! runs, with the pointer and with the keyboard.

mod common;
mod train_support;

use common::press;
use easylabs_egui_kit::testing::region_rect;
use easylabs_gui::areas::RunPhase;
use easylabs_i18n::Language;
use easylabs_ir::{DeviceChoice, Event, SafetyProfile, StartWeights};
use easylabs_workbench::{Area, CoreFailure, CoreMethod, JobEnd, JobMessage, RunId};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, Shape, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use train_support::{
    Lab, Setup, checkpoint, interrupted, lab, standard, started, step, with_real_commands,
};

/// The curve of a run that goes on grows to the right. A grid and numbers that move a little with
/// every step would be seen as flicker.
#[test]
fn the_axes_of_a_curve_that_grows_stay_where_they_are() {
    let mut lab = lab("train-calm-axes", Setup::default(), standard);
    lab.click("Start training");
    let mut messages = vec![started("run-1", 0)];
    messages.extend((1..=12_u32).map(|at| step(at.into(), 2.03 - 0.05 * f64::from(at))));
    lab.send(0, messages);
    let axes = |lab: &Lab| {
        let chart = lab
            .harness
            .get_by_role_and_label(Role::Image, "Loss curve")
            .rect();
        let mut rows = easylabs_egui_kit::testing::drawn_rows(&lab.harness, |_| false);
        rows.retain(|row| chart.contains_rect(row.ink));
        let rows = rows.into_iter().map(|row| (row.text, row.ink));
        rows.collect::<Vec<_>>()
    };
    let before = axes(&lab);
    assert!(before.len() >= 8, "titles and numbers: {before:?}");
    lab.send(0, vec![step(13, 1.42), step(14, 1.41)]);
    lab.expect("Step 14 of 100");
    assert_eq!(axes(&lab), before);
}

#[test]
fn a_run_starts_with_a_click_and_its_curve_grows_with_each_event() {
    let mut lab = lab("train-click", Setup::default(), standard);
    lab.expect("Recipe");
    lab.expect("No run yet");
    lab.click("Start training");
    assert_eq!(lab.calls().starts.len(), 1);
    assert!(
        lab.calls().starts[0].1.is_none(),
        "no consent outside the free profile"
    );
    lab.expect("Run run-1: running");

    lab.send(0, vec![started("run-1", 0), step(1, 2.0), step(2, 1.5)]);
    lab.expect("Step 2 of 100");
    lab.expect("Loss 1.500, falling.");
    lab.send(0, vec![step(3, 1.0), checkpoint(3)]);
    lab.expect("Step 3 of 100");
    lab.expect("Loss 1.000, falling.");
    lab.expect("run-1 · running");

    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 3, loss: 1.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    // What came of it stands above the curve, and is not said again below it.
    lab.expect("from 2.000 to 1.000");
    assert!(!lab.shows("Finished after"));
    lab.expect("run-1 · finished");
}

/// What the header shows of the run that goes on, in its button: the words, whether they are cut
/// short, and whether a bar stands before them.
fn run_in_header(lab: &Lab, name: &str) -> (String, bool, bool) {
    let place = lab
        .harness
        .get_by_role_and_label(Role::Button, name)
        .rect()
        .expand(1.0);
    let bar = lab
        .harness
        .query_by_role_and_label(Role::ProgressIndicator, name)
        .is_some_and(|bar| place.contains_rect(bar.rect()));
    let shapes = &lab.harness.output().shapes;
    let words = shapes.iter().find_map(|clipped| match &clipped.shape {
        Shape::Text(text) if place.contains_rect(text.visual_bounding_rect()) => {
            Some((text.galley.text().to_owned(), text.galley.elided))
        }
        _ => None,
    });
    let (words, cut) = words.expect("the button says how far the run is");
    (words, cut, bar)
}

#[test]
fn the_header_shows_how_far_the_run_is_at_every_width_and_never_half_a_number() {
    const NAME: &str = "Training 12 %";
    let mut lab = lab("train-header", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(12, 2.0)]);
    for (width, shown, bar) in [
        (1280.0, NAME, true),
        (480.0, "12 %", true),
        (340.0, "12 %", false),
    ] {
        lab.harness.set_size(vec2(width, 720.0));
        common::wait_until_idle(&mut lab.harness);
        assert_eq!(
            run_in_header(&lab, NAME),
            (shown.to_owned(), false, bar),
            "{width}"
        );
        // Assistive technology hears the name of the run and its steps at every width.
        let status = lab
            .harness
            .get_by_role_and_label(Role::Status, "Run in progress");
        assert_eq!(
            status.accesskit_node().description().as_deref(),
            Some("run-1 · 12/100"),
            "{width}"
        );
    }
}

/// From any other area the run is one click away.
#[test]
fn the_run_in_the_header_leads_to_the_area_train() {
    let mut lab = lab("train-header-way", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(12, 2.0)]);
    press(&mut lab.harness, Modifiers::CTRL, Key::Num2);
    assert_eq!(lab.harness.state().state().area, Area::Design);
    lab.click("Training 12 %");
    assert_eq!(lab.harness.state().state().area, Area::Train);
}

/// A header that gets another row when a run starts pushes everything below it down, and lets it
/// up again when the run ends.
#[test]
fn the_header_keeps_its_rows_and_its_areas_when_a_run_starts_and_when_it_ends() {
    use easylabs_workbench::Navigation;
    for navigation in [Navigation::TopBar, Navigation::Rail] {
        let setup = Setup {
            look: Some(Box::new(move |settings| {
                settings.workspace.navigation = navigation;
            })),
            ..Setup::default()
        };
        let mut lab = lab("train-header-rows", setup, standard);
        let places = |lab: &mut Lab| {
            [
                480.0, 560.0, 640.0, 700.0, 800.0, 1000.0, 1100.0, 1180.0, 1200.0, 1280.0, 1366.0,
                1536.0,
            ]
            .map(|width| {
                lab.harness.set_size(vec2(width, 800.0));
                common::wait_until_idle(&mut lab.harness);
                let header = region_rect(&lab.harness, "Header").unwrap();
                let area = lab
                    .harness
                    .get_by_role_and_label(Role::Button, "Library")
                    .rect();
                (width, header.bottom(), area)
            })
        };
        let running = |lab: &Lab| {
            let badge = lab
                .harness
                .query_by_role_and_label(Role::Status, "Run in progress");
            badge.is_some()
        };
        let before = places(&mut lab);
        lab.click("Start training");
        lab.send(0, vec![started("run-1", 0), step(12, 2.0)]);
        assert!(running(&lab));
        assert_eq!(places(&mut lab), before, "{navigation:?}: it goes on");
        lab.send(0, vec![JobMessage::Ended(JobEnd::Finished)]);
        assert_eq!(places(&mut lab), before, "{navigation:?}: it ended");
        assert!(!running(&lab));
    }
}

/// Whoever looks at another area reads in the status bar that a run goes on.
#[test]
fn the_status_bar_says_in_every_area_that_a_run_goes_on() {
    const RUNNING: &str = "Training is running";
    let mut lab = lab("train-status", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(12, 2.0)]);
    for key in [Key::Num1, Key::Num2, Key::Num3] {
        press(&mut lab.harness, Modifiers::CTRL, key);
        lab.expect(RUNNING);
    }
    lab.send(0, vec![JobMessage::Ended(JobEnd::Finished)]);
    press(&mut lab.harness, Modifiers::CTRL, Key::Num2);
    assert!(!lab.shows(RUNNING), "it ended");
    lab.harness.get_by_role_and_label(Role::Label, "Ready");
}

/// With the largest text a small window has no room for the bar. How far a long run is still
/// shows, as a whole number.
#[test]
fn the_largest_text_in_a_small_window_leaves_room_for_how_far_a_run_is() {
    const NAME: &str = "Training 61 %";
    let setup = Setup {
        profile: SafetyProfile::Standard,
        steps: 20_000,
        look: Some(Box::new(|settings| {
            settings.appearance.text_size_percent = 200;
        })),
        ..Setup::default()
    };
    let mut lab = lab("train-header-large", setup, standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(12_345, 2.0)]);
    for (width, shown, bar) in [(1280.0, NAME, true), (480.0, "61 %", false)] {
        lab.harness.set_size(vec2(width, 720.0));
        common::wait_until_idle(&mut lab.harness);
        assert_eq!(
            run_in_header(&lab, NAME),
            (shown.to_owned(), false, bar),
            "{width}"
        );
    }
}

#[test]
fn ctrl_enter_and_a_focused_button_start_a_run_from_the_keyboard() {
    let mut lab = lab("train-keys", Setup::default(), standard);
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 1);
    lab.send(
        0,
        vec![started("run-1", 0), JobMessage::Ended(JobEnd::Finished)],
    );
    common::wait_until_idle(&mut lab.harness);

    lab.harness
        .get_by_role_and_label(Role::Button, "Start training")
        .focus();
    lab.harness.run();
    press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 2);
}

/// The pane of the curve says that a run starts. A row for it in the status bar would push
/// everything above it up with the click, and let it down again with the first step.
#[test]
fn starting_a_run_leaves_the_status_bar_as_high_as_it_is() {
    let mut lab = lab("train-start-row", Setup::default(), |core, recipe| {
        standard(core, recipe).holding_starts()
    });
    let top = |lab: &Lab| region_rect(&lab.harness, "Status bar").unwrap().top();
    let before = top(&lab);
    // The core takes its time: the start has no answer yet.
    lab.harness
        .get_by_role_and_label(Role::Button, "Start training")
        .click();
    lab.harness.step();
    lab.harness.step();
    lab.expect("Starting the run…");
    let tasks = lab.harness.state().running_tasks();
    assert!(
        tasks.iter().any(|task| task == "train.task.start"),
        "it is still starting: {tasks:?}"
    );
    assert_eq!(top(&lab), before);
    lab.source.let_starts_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-1: running");
    assert_eq!(top(&lab), before);
}

/// Fails unless the start button cannot be pressed and says `why` itself: no line of the recipe
/// says it once more.
#[track_caller]
fn assert_start_is_off(lab: &Lab, why: &str) {
    let start = lab.harness.get_by_role_and_label(Role::Button, why);
    assert!(start.accesskit_node().is_disabled());
    let recipe = region_rect(&lab.harness, "Recipe").expect("the recipe is shown");
    assert!(recipe.contains_rect(start.rect()));
    let twice = lab
        .harness
        .query_all_by_label("A run is going on. Pause it first.")
        .any(|line| recipe.contains_rect(line.rect()));
    assert!(!twice, "the recipe says it once more");
}

#[test]
fn a_second_run_does_not_start_while_one_goes_on() {
    let mut lab = lab("train-one", Setup::default(), standard);
    lab.click("Start training");
    press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(lab.calls().starts.len(), 1);
    lab.expect("A run is going on. Pause it first.");
    assert_start_is_off(&lab, "Training is running…");
}

/// The first start has no answer from the core yet.
#[test]
fn a_second_run_does_not_start_while_the_first_is_being_started() {
    let mut lab = lab("train-one-starting", Setup::default(), |core, recipe| {
        standard(core, recipe).holding_starts()
    });
    for _ in 0..2 {
        lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Enter);
        lab.harness.step();
        lab.harness.step();
    }
    lab.expect("A run is going on. Pause it first.");
    assert_start_is_off(&lab, "Starting…");
    lab.source.let_starts_go();
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().starts.len(), 1);
    lab.expect("Run run-1 started.");
}

#[test]
fn pausing_keeps_the_checkpoint_and_continue_goes_on_from_it() {
    let mut lab = lab("train-pause", Setup::default(), standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            step(2, 1.5),
            checkpoint(2),
            step(3, 1.4),
        ],
    );
    lab.click("Pause");
    assert_eq!(lab.calls().cancels.len(), 1);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-1: paused");
    lab.expect("Goes on from the checkpoint at step 2.");

    lab.click("Continue");
    assert_eq!(lab.calls().resumes.len(), 1);
    assert!(lab.calls().resumes[0].1.is_none());
    lab.send(1, vec![started("run-1", 2), step(3, 1.2)]);
    lab.expect("Step 3 of 100");
    lab.expect("Loss 1.200, ");
}

/// With hundreds of runs the list is read for a while after each of them. Until then the window
/// does not say of a run just paused that it cannot go on.
#[test]
fn a_paused_run_is_not_called_lost_while_the_runs_are_read() {
    let mut lab = lab("train-pause-reading", Setup::default(), standard);
    lab.click("Start training");
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            step(2, 1.5),
            checkpoint(2),
        ],
    );
    lab.source.hold_runs();
    lab.source
        .send(0, JobMessage::Event(Event::Cancelled { step: 2 }));
    lab.source.send(0, JobMessage::Ended(JobEnd::Cancelled));
    let since = std::time::Instant::now();
    while !lab.shows("Run run-1: paused") {
        assert!(since.elapsed() < common::PATIENCE, "the run did not end");
        lab.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lab.expect("EasyLabs is still reading the runs of the project.");
    assert!(!lab.shows("This run cannot go on."));

    lab.source.let_runs_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Goes on from the checkpoint at step 2.");
}

#[test]
fn pause_stops_the_run_and_the_list_says_so() {
    let mut lab = lab("train-pause-list", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.click("Pause run-1");
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Paused at step 1.");
    lab.expect("run-1 · paused");
}

/// Another program, such as the command line, may compute a run of the project at the same time. Its
/// line offers no "Pause": that would stop the run of this window.
#[test]
fn only_the_run_of_this_window_is_paused_from_the_list() {
    let (mut theirs, log) = interrupted("run-theirs", 5);
    theirs.phase = RunPhase::Running;
    theirs.resumable = false;
    let mut lab = lab(
        "train-two-running",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(theirs, log, Some(10)),
    );
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), checkpoint(1)]);
    lab.expect("run-theirs · running · step 5");
    lab.expect("Pause run-1");
    assert!(!lab.shows("Pause run-theirs"));
}

#[test]
fn a_run_of_the_list_is_shown_and_continued_from_its_checkpoint() {
    let (entry, log) = interrupted("run-old", 5);
    let (newer, newer_log) = interrupted("run-new", 3);
    let mut lab = lab("train-list", Setup::default(), move |core, recipe| {
        standard(core, recipe)
            .with_run(entry, log, Some(10))
            .with_run(newer, newer_log, Some(10))
    });
    lab.expect("run-old · interrupted · step 5");
    assert!(!lab.shows("Run run-old: "), "the newest one is on screen");
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-old: interrupted");
    lab.expect("Goes on from the checkpoint at step 5.");
    lab.expect("Step 5 of 10");

    lab.click("Continue run-old");
    assert_eq!(lab.calls().resumes.len(), 1);
    lab.expect("Run run-old: running");
}

/// The pane shows one run, the one that goes on. A click on another one in the list says so and
/// takes nothing away from what is known of it, such as its checkpoints to export.
#[test]
fn a_click_on_another_run_leaves_the_one_that_goes_on_as_it_is() {
    let (entry, log) = interrupted("run-old", 5);
    let setup = Setup {
        expert: true,
        ..Setup::default()
    };
    let mut lab = lab("train-other-run", setup, move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(10, 2.0), checkpoint(10)]);
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-1: running");
    lab.expect("A run goes on and stays on screen until it ends.");

    lab.send(
        0,
        vec![
            step(20, 1.0),
            checkpoint(20),
            JobMessage::Event(Event::Finished {
                step: 20,
                loss: 1.0,
            }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.harness
        .get_by_role_and_label(Role::ComboBox, "Checkpoint")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::ComboBox, "Checkpoint")
        .click();
    lab.harness.run();
    lab.expect("After step 20");
    lab.expect("After step 10");
}

/// Continued from the list with nothing of the run on screen, as a newer one stands there: the
/// window knows how many steps it has in all and what came before.
#[test]
fn a_run_continued_from_the_list_goes_on_from_what_it_did() {
    let (entry, log) = interrupted("run-old", 5);
    let (newer, newer_log) = interrupted("run-new", 3);
    let mut lab = lab(
        "train-list-continue",
        Setup::default(),
        move |core, recipe| {
            standard(core, recipe)
                .with_run(entry, log, Some(10))
                .with_run(newer, newer_log, Some(10))
        },
    );
    lab.expect("Run run-new: ");
    assert!(!lab.shows("Run run-old: "));
    lab.click("Continue run-old");
    lab.send(0, vec![started("run-old", 5), step(6, 0.5)]);
    lab.expect("Step 6 of 10");
    lab.expect("Loss 0.5000, ");
    lab.expect("At the start it was 2.000");
}

/// The computer went off before the first checkpoint: the log has steps and no end. The run
/// begins again at step 0, and the window follows it from there instead of standing still at
/// the step it had reached.
#[test]
fn a_run_that_begins_again_after_a_power_cut_is_followed_from_its_first_step() {
    let (mut entry, mut log) = interrupted("run-old", 5);
    entry.has_checkpoint = false;
    log.events.pop();
    let mut lab = lab(
        "train-begin-again",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.click("Continue run-old");
    lab.send(0, vec![started("run-old", 0), step(1, 1.75)]);
    lab.expect("Step 1 of 10");
    lab.expect("Loss 1.750, ");
    assert!(!lab.shows("Step 5 of 10"));
}

/// The same run paused once it had begun again: read from its log, it stands where it was
/// paused, not where the computer had gone off.
#[test]
fn the_log_of_a_run_that_began_again_stands_where_it_stopped_last() {
    let (mut entry, mut log) = interrupted("run-old", 5);
    entry.last_step = Some(2);
    log.events.pop();
    let again = [
        started("run-old", 0),
        step(1, 1.75),
        step(2, 1.5),
        checkpoint(2),
        JobMessage::Event(Event::Cancelled { step: 2 }),
    ];
    log.events
        .extend(again.into_iter().filter_map(|message| match message {
            JobMessage::Event(event) => Some(event),
            _ => None,
        }));
    let mut lab = lab(
        "train-began-again",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Step 2 of 10");
    lab.expect("Goes on from the checkpoint at step 2.");
    assert!(!lab.shows("Step 5 of 10"));
}

/// A checkpoint of an earlier version of the built-in blocks is not continued, and the card
/// names that reason and offers no way that would end in the same refusal.
#[test]
fn a_run_of_other_built_in_blocks_is_not_continued_and_says_why() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab(
        "train-other-blocks",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.click("Continue run-old");
    let refused = CoreFailure::other("EL-ENGINE-029", "written by revision 3");
    lab.send(0, vec![JobMessage::Ended(JobEnd::Failed(refused))]);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The run stopped with an error");
    lab.expect("The checkpoint was written by an earlier version of the built-in blocks");
    lab.expect("Continue the run with the version of EasyLabs that wrote the checkpoint");
    lab.expect("EL-ENGINE-029");
    assert!(!lab.shows("Continue from the checkpoint"));
}

/// A run is not moved to another device by itself: the card says what helps, and offers no
/// button that would end in the same refusal.
#[test]
fn a_run_that_would_move_to_another_device_says_what_helps() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab(
        "train-other-device",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.click("Continue run-old");
    let refused = CoreFailure::other("EL-CORE-026", "from \"card A\" to \"card B\"");
    lab.send(0, vec![JobMessage::Ended(JobEnd::Failed(refused))]);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The run would now be computed on another device than so far");
    lab.expect("--allow-other-device");
    assert!(!lab.shows("Continue from the checkpoint"));
}

/// A run another engine made is not continued either: the card says so in words, and offers no
/// button that would end in the same refusal.
#[test]
fn a_run_of_another_engine_is_not_continued_and_says_why() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab(
        "train-other-engine",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.click("Continue run-old");
    let refused = CoreFailure::other("EL-CORE-016", "made with the engine burn 0.1");
    lab.send(0, vec![JobMessage::Ended(JobEnd::Failed(refused))]);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The run was made with another engine than this version of EasyLabs has");
    lab.expect("Continue the run with the version of EasyLabs that made it");
    assert!(!lab.shows("EasyLabs reported the error"));
    assert!(!lab.shows("Continue from the checkpoint"));
}

/// A worker that ended in the middle of its work: the card says so in words, and the run can
/// go on from its checkpoint.
#[test]
fn a_run_whose_worker_stopped_says_so_and_offers_to_continue() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab(
        "train-worker-stopped",
        Setup::default(),
        move |core, recipe| standard(core, recipe).with_run(entry, log, Some(10)),
    );
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.click("Continue run-old");
    let stopped = CoreFailure::other("EL-CORE-013", "the worker stopped (exit code 1)");
    lab.send(0, vec![JobMessage::Ended(JobEnd::Failed(stopped))]);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The worker, the program that computes, stopped before it was done.");
    assert!(!lab.shows("EasyLabs reported the error"));
    lab.expect("Continue from the checkpoint");
}

/// A continue that fails says why. It offers no start on the processor: that would be another
/// run, made from the recipe on screen, and not the one that was to go on. A start that fails
/// offers it, for the recipe on screen is what was to be computed.
#[test]
fn a_continue_that_fails_offers_no_start_of_another_run() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab(
        "train-continue-failed",
        Setup::default(),
        move |core, mut recipe| {
            recipe.device = DeviceChoice::Gpu;
            standard(core, recipe).with_run(entry, log, Some(10))
        },
    );
    let failure = CoreFailure::other("EL-CORE-003", "the worker did not start");
    *lab.source.start_failure.lock().unwrap() = Some(failure);
    lab.click("Continue run-old");
    lab.expect("The run could not go on");
    assert!(!lab.shows("Restart on the processor"));

    lab.click("Start training");
    lab.expect("The run could not start");
    lab.expect("Restart on the processor");
}

/// Without the name of the run the command line refuses the command.
#[test]
fn the_command_of_continue_names_the_run() {
    let (entry, log) = interrupted("run-old", 5);
    let setup = Setup {
        core: Some(Box::new(with_real_commands)),
        ..Setup::default()
    };
    let mut lab = lab("train-list-command", setup, move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    lab.harness
        .get_by_label_contains("run-old · interrupted")
        .click();
    common::wait_until_idle(&mut lab.harness);
    lab.click("Continue run-old");
    lab.expect_command("resume", "--run run-old");
}

/// Whoever comes to the area sees the run they made last. A run they choose themselves stays,
/// also when they come back.
#[test]
fn the_newest_run_is_on_screen_until_another_one_is_chosen() {
    let (old, old_log) = interrupted("run-old", 5);
    let (new, new_log) = interrupted("run-new", 8);
    let mut lab = lab("train-newest", Setup::default(), move |core, recipe| {
        standard(core, recipe)
            .with_run(old, old_log, Some(10))
            .with_run(new, new_log, Some(20))
    });
    lab.expect("Run run-new: interrupted");
    lab.expect("Step 8 of 20");
    lab.harness.get_by_label_contains("run-old · ").click();
    common::wait_until_idle(&mut lab.harness);
    for key in [Key::Num1, Key::Num4] {
        press(&mut lab.harness, Modifiers::CTRL, key);
    }
    lab.expect("Run run-old: interrupted");
    lab.expect("Step 5 of 10");
}

/// Runs that are there and none of them chosen, as the newest one cannot be read: the place of
/// the curve does not say there is no run yet. What is wrong is said to whoever asks for the run.
#[test]
fn with_runs_in_the_list_the_empty_place_says_that_none_is_chosen() {
    for (language, chosen, none, failed) in [
        (
            Language::En,
            "No run selected",
            "No run yet",
            "The run could not be read",
        ),
        (
            Language::De,
            "Kein Lauf gewählt",
            "Noch kein Lauf",
            "Der Lauf ließ sich nicht lesen",
        ),
    ] {
        let setup = Setup {
            language,
            ..Setup::default()
        };
        let test = format!("train-none-chosen-{language:?}");
        let mut lab = lab(&test, setup, |core, recipe| {
            let (entry, log) = interrupted("run-0", 40);
            standard(core, recipe)
                .with_run(entry, log, Some(200))
                .with_unreadable_logs()
        });
        lab.expect(chosen);
        assert!(!lab.shows(none), "{none}");
        assert!(!lab.shows(failed), "{failed}");
        lab.harness.get_by_label_contains("run-0 · ").click();
        common::wait_until_idle(&mut lab.harness);
        assert!(!lab.shows(chosen), "{chosen}");
        lab.expect(failed);
    }
}

/// The area Train with "run-a" on screen, which did 5 of 10 steps, and a click on "run-b",
/// which did 8 of 20. The log of that one is held back; as the newest run it was read once
/// before, when the area came on screen.
fn next_run_is_read(test: &str) -> Lab {
    let (first, first_log) = interrupted("run-a", 5);
    let (second, second_log) = interrupted("run-b", 8);
    let mut lab = lab(test, Setup::default(), move |core, recipe| {
        standard(core, recipe)
            .with_run(first, first_log, Some(10))
            .with_run(second, second_log, Some(20))
    });
    lab.harness.get_by_label_contains("run-a · ").click();
    common::wait_until_idle(&mut lab.harness);
    lab.source.hold_logs();
    lab.harness.get_by_label_contains("run-b · ").click();
    common::settle(&mut lab.harness, "only the log is read", |app| {
        app.running_tasks() == ["train.task.run_log"]
    });
    assert_eq!(lab.times_read("run-b"), 1, "when the area came on screen");
    lab
}

/// Fails unless the name and the progress above the curve are both those of `run`.
#[track_caller]
fn expect_on_screen(lab: &Lab, run: &str, progress: &str) {
    lab.expect(progress);
    for name in ["run-a", "run-b"] {
        assert_eq!(lab.shows(&format!("Run {name}: ")), name == run, "{name}");
    }
}

/// Fails unless the list marks `run`, and no other one.
#[track_caller]
fn expect_marked(lab: &Lab, run: &str) {
    for name in ["run-a", "run-b"] {
        let start = format!("{name} · ");
        let row = lab.harness.get_by_label_contains(&start);
        let marked = row.accesskit_node().toggled() == Some(Toggled::True);
        assert_eq!(marked, name == run, "{name} in the list");
    }
}

/// Another run comes on screen in one step, once its log is read. Until then the one before
/// stays, instead of an empty place that flickers with every click. The list answers the click
/// at once.
#[test]
fn the_run_on_screen_stays_until_the_next_one_is_read() {
    let mut lab = next_run_is_read("train-next-run");
    expect_on_screen(&lab, "run-a", "Step 5 of 10");
    expect_marked(&lab, "run-b");
    lab.source.let_logs_go();
    common::wait_until_idle(&mut lab.harness);
    expect_on_screen(&lab, "run-b", "Step 8 of 20");
    expect_marked(&lab, "run-b");
}

/// Whoever stops the reading, or clicks the run on screen again, keeps that one.
#[test]
fn the_run_on_screen_stays_if_the_next_one_is_not_wanted_any_more() {
    for cancelled in [true, false] {
        let mut lab = next_run_is_read(&format!("train-next-run-dropped-{cancelled}"));
        if cancelled {
            let cancel = lab.harness.get_by_role_and_label(Role::Button, "Cancel");
            cancel.click();
        } else {
            lab.harness.get_by_label_contains("run-a · ").click();
        }
        lab.harness.run_steps(2);
        lab.source.let_logs_go();
        common::wait_until_idle(&mut lab.harness);
        expect_on_screen(&lab, "run-a", "Step 5 of 10");
        expect_marked(&lab, "run-a");
        assert_eq!(lab.times_read("run-b"), 1, "nobody waits for its log");
    }
}

/// The next run can be continued before its log is read. Its job is taken over after that, so
/// that the view goes on from what the run did before.
#[test]
fn the_next_run_can_be_continued_while_its_log_is_read() {
    let mut lab = next_run_is_read("train-next-run-continued");
    lab.harness
        .get_by_role_and_label(Role::Button, "Continue run-b")
        .click();
    let since = std::time::Instant::now();
    while lab.source.jobs() == 0 {
        assert!(since.elapsed() < common::PATIENCE, "nothing was continued");
        lab.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lab.source.send(0, started("run-b", 8));
    lab.source.send(0, step(9, 0.5));
    lab.harness.run_steps(2);
    assert!(!lab.shows("Step 9"));
    lab.source.let_logs_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Step 9 of 20");
    lab.expect("Loss 0.5000, ");
    lab.expect("At the start it was 2.000");
}

/// Clicks the button `button`, which starts the task `task`, and then the "Cancel" beside that
/// task in the status bar. The source or the core holds the task meanwhile.
fn start_and_cancel(lab: &mut Lab, button: &str, task: &str) {
    lab.harness
        .get_by_role_and_label(Role::Button, button)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Button, button)
        .click();
    common::settle(&mut lab.harness, "only the task goes on", |app| {
        app.running_tasks() == [task]
    });
    lab.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    lab.harness.run_steps(2);
}

/// The arrangement for experts, in which the list of runs has a button that reads it again.
fn expert() -> Setup {
    Setup {
        expert: true,
        ..Setup::default()
    }
}

/// Closes the project from the menu behind its name, while something is still read of it.
#[track_caller]
fn close_project(lab: &mut Lab) {
    for button in ["Project Demo", "Close project"] {
        lab.harness
            .get_by_role_and_label(Role::Button, button)
            .click();
        common::settle(&mut lab.harness, "the window rests", |_| true);
    }
    assert!(lab.harness.state().state().project.is_none());
}

/// Nobody waits for the log of a run any more once its project is closed. Read to its end, it
/// would take a thread from what the next project reads.
#[test]
fn closing_the_project_stops_the_reading_of_a_log() {
    let mut lab = next_run_is_read("train-close-log");
    close_project(&mut lab);
    lab.source.let_logs_go();
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.times_read("run-b"), 1);
}

/// The same holds for the list of the runs, which takes long with hundreds of them.
#[test]
fn closing_the_project_stops_the_reading_of_the_runs() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab("train-close-list", expert(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    let before = lab.calls().lists_read;
    lab.source.hold_lists();
    lab.harness
        .get_by_role_and_label(Role::Button, "Refresh")
        .click();
    common::settle(&mut lab.harness, "only the list is read", |app| {
        app.running_tasks() == ["train.task.runs"]
    });
    close_project(&mut lab);
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().lists_read, before);
}

/// The list reads itself again after every run. Outside the arrangement for experts a button
/// for that is there only where the reading was stopped.
#[test]
fn the_simple_view_offers_to_read_the_list_again_only_where_that_was_stopped() {
    let mut lab = lab("train-refresh", Setup::default(), standard);
    let refresh = |lab: &Lab| {
        let button = lab.harness.query_by_role_and_label(Role::Button, "Refresh");
        button.is_some()
    };
    lab.expect("Your runs gather here.");
    assert!(!refresh(&lab));
    lab.click("Start training");
    lab.source.hold_lists();
    lab.send(
        0,
        vec![
            started("run-1", 0),
            step(1, 2.0),
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::settle(&mut lab.harness, "only the list is read", |app| {
        app.running_tasks() == ["train.task.runs"]
    });
    assert!(!refresh(&lab));
    lab.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    lab.harness.run_steps(2);
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("The runs were not read to the end");
    lab.click("Refresh");
    lab.expect("run-1 · finished · step 1 · loss 2.000 · nothing saved");
    assert!(!refresh(&lab));
}

/// The button says only what it does. With which run, the line says it stands on, and the name
/// that assistive technology reads.
#[test]
fn the_button_of_a_run_stays_short_however_long_the_name_of_the_run_is() {
    const NAME: &str = "a-run-with-a-name-that-somebody-gave-it-by-hand-and-that-is-long";
    let (entry, log) = interrupted(NAME, 5);
    let lab = lab("train-short", Setup::default(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    let button = lab
        .harness
        .get_by_role_and_label(Role::Button, &format!("Continue {NAME}"))
        .rect();
    let run = lab
        .harness
        .get_by_label_contains(&format!("{NAME} · interrupted"))
        .rect();
    assert!(button.width() * 3.0 < run.width(), "{button:?} and {run:?}");
}

/// A list that was not read to its end does not say that the project has no run.
#[test]
fn a_cancelled_read_of_the_runs_does_not_say_that_there_is_none() {
    let mut lab = lab("train-runs-cancelled", expert(), |core, recipe| {
        let (entry, log) = interrupted("run-0", 40);
        standard(core, recipe).with_run(entry, log, Some(200))
    });
    lab.expect("run-0 · interrupted");
    lab.source.hold_reads();
    start_and_cancel(&mut lab, "Refresh", "train.task.runs");
    lab.source.let_reads_go();
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("No run yet"));
    lab.expect("The runs were not read to the end");
    lab.click("Refresh");
    lab.expect("run-0 · interrupted");
}

#[test]
fn a_cancelled_read_of_the_recipe_can_be_started_again() {
    let mut lab = lab("train-recipe-cancelled", Setup::default(), standard);
    // Another program changes the file, so the window offers to read it again.
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("77");
    lab.harness.run();
    let theirs = train_support::recipe(5);
    let mut recipes = lab.source.recipes.lock().unwrap();
    recipes.insert(train_support::RECIPE_FILE.to_owned(), theirs);
    drop(recipes);
    lab.click("Save recipe");
    lab.source.hold_reads();
    start_and_cancel(
        &mut lab,
        "Take the recipe of the file, drop mine",
        "train.task.recipe",
    );
    lab.source.let_reads_go();
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("Preparing the recipe…"), "nothing is read");
    lab.expect("The recipe was not read");
    lab.click("Read the recipe");
    let steps = lab
        .harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .value();
    assert_eq!(steps.as_deref(), Some("5"));
}

#[test]
fn a_cancelled_search_for_devices_can_be_started_again() {
    let setup = Setup {
        core: Some(Box::new(|builder| {
            let failure = CoreFailure::other("EL-CORE-003", "the worker did not start");
            builder.fail(CoreMethod::Devices, failure)
        })),
        ..Setup::default()
    };
    let mut lab = lab("train-devices-cancelled", setup, standard);
    lab.open_more();
    lab.expect("The devices could not be listed.");
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::Devices, None);
    core.hold(CoreMethod::Devices);
    start_and_cancel(&mut lab, "Look again", "train.task.devices");
    core.release(CoreMethod::Devices);
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("Looking for devices…"), "nothing looks any more");
    lab.click("Look again");
    lab.expect("Found: Processor");
}

/// The first look for devices takes a moment on a real computer, and nobody asked for it. A row of
/// its own in the status bar would move the start button just when the person goes for it.
#[test]
fn the_first_look_for_devices_moves_nothing() {
    let mut lab = lab("train-devices-first", Setup::default(), standard);
    let start = |lab: &Lab| {
        let start = common::control(&lab.harness, Role::Button, "Start training");
        start.rect()
    };
    let before = start(&lab);
    close_project(&mut lab);
    common::wait_until_idle(&mut lab.harness);
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::Devices);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    common::settle(&mut lab.harness, "only the devices are looked for", |app| {
        app.running_tasks() == ["train.task.devices_first"]
    });
    assert_eq!(start(&lab), before);
    core.release(CoreMethod::Devices);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(start(&lab), before);
}

/// The runs of the list in view, by number, with the top of their row.
fn rows_in_view(lab: &Lab, numbers: std::ops::Range<u32>) -> Vec<(u32, f32)> {
    numbers
        .filter_map(|number| {
            let name = format!("run-{number} · ");
            let row = lab
                .harness
                .query_all_by_label_contains(&name)
                .find(|node| node.accesskit_node().role() == Role::Button)?;
            Some((number, row.rect().top()))
        })
        .collect()
}

/// The list draws only the rows in view and counts with their height. With another height than
/// they have, all of them would jump each time one leaves the view. A damaged run takes a line
/// more, which says why.
#[test]
fn a_long_list_of_runs_moves_just_as_far_as_it_is_scrolled() {
    const RUNS: std::ops::Range<u32> = 10..40;
    const SCROLLED: f32 = 5.0;
    let mut lab = lab("train-long-list", Setup::default(), |core, recipe| {
        RUNS.fold(standard(core, recipe), |source, number| {
            let (mut entry, log) = interrupted(&format!("run-{number}"), 5);
            if number % 4 == 2 {
                entry.phase = RunPhase::Damaged;
                entry.resumable = false;
                entry.problem = Some(CoreFailure::other("EL-IR-231", "line 7 is no event"));
            }
            source.with_run(entry, log, Some(10))
        })
    });
    lab.expect("Damaged (EL-IR-231): it cannot go on.");
    let row = lab.harness.get_by_label_contains("run-38 · ").rect();
    lab.harness.hover_at(row.left_center() + vec2(20.0, 0.0));
    let mut compared = 0;
    for turn in 0..60 {
        let before = rows_in_view(&lab, RUNS);
        lab.harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -SCROLLED),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        lab.harness.run();
        for (number, top) in rows_in_view(&lab, RUNS) {
            let was = before.iter().find(|(before, _)| *before == number);
            if let Some((_, was)) = was {
                let moved = was - top;
                assert!(
                    (moved - SCROLLED).abs() < 0.1,
                    "run-{number} moved by {moved} in turn {turn}"
                );
                compared += 1;
            }
        }
    }
    assert!(compared > 60, "rows were in view: {compared}");
}

/// Every start and every end of a run asks for the list of runs again, and so does "Refresh".
/// What it showed stays meanwhile, as does what stands above it: else all of that would be gone
/// for a moment each time.
#[test]
fn the_runs_stay_in_the_list_while_it_is_read_again() {
    const OLD: &str = "run-old · interrupted · step 5";
    const LOADING: &str = "Reading the runs…";
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab("train-list-again", expert(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    let reads = |lab: &Lab| {
        let tasks = lab.harness.state().running_tasks();
        tasks.iter().any(|task| task == "train.task.runs")
    };
    // How far the run stands below the button that reads the list again: the status bar gives
    // the reading a row, which moves the pane as a whole.
    let below = |lab: &Lab| {
        let button = lab
            .harness
            .get_by_role_and_label(Role::Button, "Refresh")
            .rect();
        let row = lab.harness.get_by_label_contains(OLD).rect();
        row.top() - button.top()
    };
    let before = below(&lab);
    lab.source.hold_lists();
    lab.harness
        .get_by_role_and_label(Role::Button, "Refresh")
        .click();
    lab.harness.run();
    assert!(reads(&lab), "the list is read again");
    assert!(!lab.shows(LOADING));
    let moved = below(&lab) - before;
    assert!(
        moved.abs() < 0.5,
        "something above the run came or went: {moved}"
    );
    lab.expect("Continue run-old");
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);

    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), checkpoint(1)]);
    lab.expect("run-1 · running");
    lab.source.hold_lists();
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    assert!(reads(&lab), "the end of the run asks for the list");
    assert!(!lab.shows(LOADING));
    lab.expect(OLD);
    lab.expect("run-1 · finished · step 1");
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect(OLD);
    lab.expect("run-1 · finished · step 1");
}

/// The next run can start while the list is still read after the one before. That one stays
/// finished in the list: called running, it would offer a "Pause" that stops the other one.
#[test]
fn a_run_that_ended_stays_so_in_the_list_when_the_next_one_starts() {
    let mut lab = lab("train-next-while-reading", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0), checkpoint(1)]);
    lab.expect("run-1 · running");
    lab.source.hold_lists();
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    lab.expect("run-1 · finished · step 1");
    lab.harness
        .get_by_role_and_label(Role::Button, "Start training")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Button, "Start training")
        .click();
    let since = std::time::Instant::now();
    while !lab.shows("run-2 · running") {
        assert!(since.elapsed() < common::PATIENCE, "the run did not start");
        lab.harness.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    lab.expect("run-1 · finished · step 1");
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("run-1 · finished · step 1");
}

/// Whoever cancels the reading of the list only does not know what a paused run can do.
#[test]
fn a_cancelled_read_of_the_runs_does_not_say_that_a_paused_run_is_lost() {
    let mut lab = lab("train-pause-cancelled", expert(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(2, 1.5), checkpoint(2)]);
    lab.click("Pause");
    lab.expect("Goes on from the checkpoint at step 2.");
    lab.source.hold_reads();
    start_and_cancel(&mut lab, "Refresh", "train.task.runs");
    lab.source.let_reads_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-1: paused");
    assert!(!lab.shows("This run cannot go on."));
    lab.click("Refresh");
    lab.expect("Goes on from the checkpoint at step 2.");
}

/// The command line computes runs of the project too. They are in the list once the person comes
/// back to the window. While they stay nobody looks, and where nothing happened the list is not
/// read.
#[test]
fn a_run_of_another_program_is_in_the_list_when_the_person_comes_back() {
    let (entry, log) = interrupted("run-old", 5);
    let mut lab = lab("train-other-back", Setup::default(), move |core, recipe| {
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    let read = lab.calls().lists_read;
    lab.while_away(|_| {});
    assert_eq!(lab.calls().lists_read, read, "nothing happened");

    let looks = lab.calls().looks;
    let (entry, log) = interrupted("run-theirs", 7);
    lab.source.made_elsewhere(entry, log, Some(20));
    lab.harness.run_steps(5);
    common::wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().looks, looks, "the person was here all the time");

    lab.while_away(|_| {});
    lab.expect("run-theirs · interrupted · step 7");
    assert_eq!(lab.calls().lists_read, read + 1);
    lab.expect("Run run-old: interrupted");
    lab.expect("Step 5 of 10");
}

/// The first run of a project may come from the command line. Whoever opens the area then sees it
/// as they would see one of their own.
#[test]
fn a_run_of_another_program_is_on_screen_when_the_area_opens() {
    let mut lab = lab("train-other-first", Setup::default(), standard);
    lab.expect("No run yet");
    press(&mut lab.harness, Modifiers::CTRL, Key::Num1);
    let (entry, log) = interrupted("run-theirs", 7);
    lab.source.made_elsewhere(entry, log, Some(20));
    press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
    lab.expect("run-theirs · interrupted · step 7");
    lab.expect("Run run-theirs: interrupted");
    lab.expect("Step 7 of 20");
    assert!(!lab.shows("No run yet"));
}

/// The run on screen says what its line in the list says, also after another program went on with
/// it, and it leaves the screen when that program deletes it.
#[test]
fn the_run_on_screen_follows_what_another_program_does_to_it() {
    let (first, first_log) = interrupted("run-a", 5);
    let (second, second_log) = interrupted("run-b", 8);
    let mut lab = lab(
        "train-other-goes-on",
        Setup::default(),
        move |core, recipe| {
            standard(core, recipe)
                .with_run(first, first_log, Some(10))
                .with_run(second, second_log, Some(20))
        },
    );
    expect_on_screen(&lab, "run-b", "Step 8 of 20");
    lab.while_away(|source| {
        let went_on = [started("run-b", 8), step(9, 0.5), checkpoint(9)];
        source.went_on_elsewhere("run-b", &went_on);
    });
    lab.expect("run-b · interrupted · step 9");
    expect_on_screen(&lab, "run-b", "Step 9 of 20");
    assert_eq!(lab.times_read("run-a"), 0, "nothing happened to it");

    lab.while_away(|source| source.deleted_elsewhere("run-b"));
    assert!(!lab.shows("run-b · "));
    expect_on_screen(&lab, "run-a", "Step 5 of 10");
}

/// The files of the run this window computes change with every step. That is no reason to read the
/// list, and what another program did is found beside it.
#[test]
fn the_run_of_this_window_is_none_of_another_program() {
    let mut lab = lab("train-other-own", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    let read = lab.calls().lists_read;
    lab.send(0, vec![step(2, 1.5)]);
    lab.while_away(|_| {});
    assert_eq!(lab.calls().lists_read, read);

    lab.while_away(|source| {
        let (entry, log) = interrupted("run-theirs", 7);
        source.made_elsewhere(entry, log, Some(20));
    });
    assert_eq!(lab.calls().lists_read, read + 1);
    lab.expect("run-theirs · interrupted · step 7");
    lab.expect("run-1 · running");
    lab.expect("Run run-1: running");
}

/// To read the runs again takes a while where they are many or large. Whoever goes and comes back
/// before that is done gets them all the same, and then also what happened since.
#[test]
fn the_runs_of_another_program_come_however_often_the_person_goes_meanwhile() {
    let mut lab = lab("train-other-slow", Setup::default(), standard);
    let source = Arc::clone(&lab.source);
    let looks = move || source.calls.lock().unwrap().looks;
    let before = looks();
    let (entry, log) = interrupted("run-theirs", 7);
    lab.source.made_elsewhere(entry, log, Some(20));
    lab.source.hold_lists();
    for _ in 0..3 {
        lab.go_and_come_back(|_| {});
        common::settle(&mut lab.harness, "the first look goes on", |app| {
            app.running_tasks() == ["train.task.other_runs"] && looks() == before + 1
        });
    }
    let (entry, log) = interrupted("run-theirs-too", 3);
    lab.source.made_elsewhere(entry, log, Some(20));
    lab.source.let_lists_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("run-theirs · interrupted · step 7");
    lab.expect("run-theirs-too · interrupted · step 3");
    assert_eq!(looks(), before + 2, "one more, after the first one");
}

/// To read a run takes its time, because its last checkpoint is read whole. What another program
/// did to one run is no reason to read the others.
#[test]
fn only_the_runs_another_program_worked_on_are_read_again() {
    let mut lab = lab("train-other-few", Setup::default(), |core, recipe| {
        let (first, first_log) = interrupted("run-a", 5);
        let (last, last_log) = interrupted("run-c", 8);
        standard(core, recipe)
            .with_run(first, first_log, Some(10))
            .with_run(last, last_log, Some(20))
    });
    lab.while_away(|source| {
        source.went_on_elsewhere("run-c", &[step(9, 0.5)]);
        let (entry, log) = interrupted("run-b", 3);
        source.made_elsewhere(entry, log, Some(20));
    });
    let mut read = lab.calls().runs_read.clone();
    read.sort();
    assert_eq!(read, ["run-b", "run-c"].map(RunId::new));
    // The newest one stands on top, as in a list that was read whole.
    let tops = [
        "run-c · interrupted · step 9",
        "run-b · interrupted · step 3",
        "run-a · interrupted · step 5",
    ]
    .map(|line| lab.harness.get_by_label_contains(line).rect().top());
    assert!(tops.is_sorted(), "{tops:?}");
}

/// The files of a run that another program computes change with every step. What a run can start
/// from, the groups with several seeds and whether the recipe fits depend on all runs and take
/// long to look up, so that is done again only once a run came, went or ended.
#[test]
fn a_step_of_another_program_is_no_reason_to_look_up_everything_again() {
    let mut lab = lab("train-other-step", Setup::default(), |core, mut recipe| {
        recipe.start = Some(StartWeights::Run {
            run: "run-old".to_owned(),
            step: None,
        });
        let (old, old_log) = interrupted("run-old", 5);
        let (mut entry, log) = interrupted("run-theirs", 7);
        entry.phase = RunPhase::Running;
        entry.resumable = false;
        standard(core, recipe)
            .with_run(old, old_log, Some(10))
            .with_run(entry, log, Some(20))
    });
    let looked_up = |lab: &Lab| {
        [
            CoreMethod::StartChoices,
            CoreMethod::SeedGroups,
            CoreMethod::CheckRecipe,
        ]
        .map(|method| lab.source.core.calls(method))
    };
    let before = looked_up(&lab);
    assert!(before.iter().all(|times| *times > 0), "{before:?}");
    lab.while_away(|source| source.went_on_elsewhere("run-theirs", &[step(8, 0.9)]));
    lab.expect("run-theirs · running · step 8");
    assert_eq!(looked_up(&lab), before, "it made a step");

    let end = JobMessage::Event(Event::Finished {
        step: 20,
        loss: 0.5,
    });
    lab.while_away(|source| source.went_on_elsewhere("run-theirs", &[end]));
    lab.expect("run-theirs · finished · step 20");
    let once_more = before.map(|times| times + 1);
    assert_eq!(looked_up(&lab), once_more, "it ended");
}

/// Another window can free the space of a finished run. Nothing else changes about the run, and
/// still nobody is offered the checkpoints that went.
#[test]
fn checkpoints_another_window_deleted_are_not_offered_any_more() {
    const FREE_SPACE: &str = "Free up space…";
    let mut lab = lab("train-other-frees", Setup::default(), |core, recipe| {
        let (entry, log) = interrupted("run-done", 5);
        let source = standard(core, recipe).with_run(entry, log, Some(8));
        let end = JobMessage::Event(Event::Finished { step: 8, loss: 0.5 });
        source.went_on_elsewhere("run-done", &[step(8, 0.5), checkpoint(8), end]);
        source
    });
    lab.expect("run-done · finished · step 8");
    lab.expect(FREE_SPACE);
    let starts = lab.source.core.calls(CoreMethod::StartChoices);
    lab.while_away(|source| source.freed_elsewhere("run-done", 5));
    lab.expect("run-done · finished · step 8");
    assert!(!lab.shows(FREE_SPACE), "only the last one is left");
    let starts_now = lab.source.core.calls(CoreMethod::StartChoices);
    assert_eq!(starts_now, starts + 1, "a run could start from it");
}
