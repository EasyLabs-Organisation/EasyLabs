//! Runs of the window as it ships, on the stand-in core: a run started with Ctrl+Enter and
//! followed to its end, the confirmation of the free profile, continuing the newest run that can
//! go on, closing while a run goes on that no area follows (asked first, then stopped in order,
//! without a frame that waits), and the names of the six states of a run in both languages.
//!
//! The stand-in core plays its runs by a clock the test moves, so nothing here waits for
//! a time.

mod common;
mod library_support;
mod self_update_support;
mod update_support;

use common::asking::Asks;
use common::{
    WIDE, harness_with, open_project, press, project_folder, save_settings, scratch_folder,
    wait_until_idle,
};
use easylabs_gui::{Areas, UiTexts};
use easylabs_i18n::Language;
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, Event, Graph, Recipe, SCHEMA_VERSION, SafetyProfile,
};
use easylabs_workbench::{
    Area, Clock, Core, CoreMethod, Dialog, Difficulty, FakeCore, JobEnd, JobMessage, JobTicket,
    LocalizedText, ManualClock, NewProject, ProjectInfo, RunState, TaskContext, TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::calm;
use self_update_support::Home;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

fn graph() -> Graph {
    Graph::from_json(
        br#"{"schema_version": 1, "name": "main", "nodes": [
            {"id": "ids", "block": "std.input_ids"},
            {"id": "linear_1", "block": "std.linear", "inputs": {"x": {"node": "ids", "port": "out"}}, "params": {"dim": 32}}
        ], "outputs": [{"node": "linear_1", "port": "out"}]}"#,
    )
    .unwrap()
}

fn block(id: &str) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    }
}

fn recipe() -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: block("std.cross_entropy"),
        optimizer: block("std.sgd"),
        schedule: block("std.constant"),
        steps: 3,
        batch: 4,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 1,
        start: None,
        adapter: None,
        preference: None,
    }
}

fn step(step: u64, loss: f64) -> JobMessage {
    JobMessage::Event(Event::Step {
        step,
        loss,
        learning_rate: 0.1,
    })
}

/// A stand-in core whose runs take 3 steps over 300 ms of `clock`.
fn core_on(clock: &Arc<ManualClock>) -> Arc<FakeCore> {
    Arc::new(
        FakeCore::builder()
            .clock(Arc::clone(clock) as Arc<dyn Clock>)
            .template(TemplateInfo {
                id: "tiny".to_owned(),
                title: LocalizedText {
                    en: "Tiny".to_owned(),
                    de: "Winzig".to_owned(),
                },
                summary: LocalizedText::default(),
                explanation: LocalizedText::default(),
                own_text: false,
                difficulty: Difficulty::Beginner,
            })
            .graph("graphs/main.json", graph())
            .recipe("recipes/default.json", recipe())
            .run_script(vec![
                (
                    0,
                    JobMessage::Event(Event::Started {
                        schema_version: SCHEMA_VERSION,
                        run_id: "run-1".to_owned(),
                        step: 0,
                        device: "cpu".to_owned(),
                        inputs_sha256: None,
                    }),
                ),
                (100, step(1, 2.0)),
                (200, step(2, 1.5)),
                (300, step(3, 1.25)),
                (
                    300,
                    JobMessage::Event(Event::Finished {
                        step: 3,
                        loss: 1.25,
                    }),
                ),
                (300, JobMessage::Ended(JobEnd::Finished)),
            ])
            .build(),
    )
}

/// A window with the area Train in front and the project of `scratch` open, made in `profile`.
fn window(
    test: &str,
    profile: SafetyProfile,
) -> (
    Harness<'static, easylabs_gui::App>,
    Arc<FakeCore>,
    Arc<ManualClock>,
) {
    window_with(test, profile, Areas::standard())
}

/// [`window`] with other `areas`.
fn window_with(
    test: &str,
    profile: SafetyProfile,
    areas: Areas,
) -> (
    Harness<'static, easylabs_gui::App>,
    Arc<FakeCore>,
    Arc<ManualClock>,
) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let clock = Arc::new(ManualClock::new(0));
    let core = core_on(&clock);
    core.create_project(
        &NewProject {
            template: "tiny".to_owned(),
            folder: project_folder(&scratch),
            name: "Demo".to_owned(),
            profile,
            language: Language::En,
        },
        &TaskContext::detached(),
    )
    .unwrap();
    let services = common::services(Arc::clone(&core), &scratch)
        .with_clock(Arc::clone(&clock) as Arc<dyn Clock>);
    let mut harness = harness_with(services, areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    (harness, core, clock)
}

/// Whether the header shows a run that goes on.
fn runs_in_the_header(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness
        .query_by_role_and_label(Role::Status, "Run in progress")
        .is_some()
}

fn shown_containing(harness: &Harness<'_, easylabs_gui::App>, part: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().is_some_and(|label| label.contains(part))
                || node.value().is_some_and(|value| value.contains(part))
        })
        .next()
        .is_some()
}

fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    wait_until_idle(harness);
}

fn request_close(harness: &mut Harness<'_, easylabs_gui::App>) {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
}

fn commands(harness: &Harness<'_, easylabs_gui::App>) -> Vec<ViewportCommand> {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

/// Moves the clock of the stand-in core by `ms` and lets the window see what arrived.
fn advance(
    harness: &mut Harness<'_, easylabs_gui::App>,
    core: &FakeCore,
    clock: &ManualClock,
    ms: u64,
) {
    clock.advance(ms);
    core.pump();
    harness.run();
}

/// The project the window shows.
fn project(harness: &Harness<'_, easylabs_gui::App>) -> ProjectInfo {
    harness
        .state()
        .state()
        .project
        .as_ref()
        .unwrap()
        .info
        .clone()
}

/// Starts a run at the core that no area follows. The area Train lets go of its run when the
/// project is closed; until that run has stopped, only the window itself knows that it goes on.
/// The run goes on for as long as somebody keeps its ticket.
fn unfollowed_run(harness: &mut Harness<'_, easylabs_gui::App>, core: &FakeCore) -> JobTicket {
    let info = project(harness);
    let ticket = core.start_run(&info, &recipe(), false).unwrap();
    harness.run();
    assert_eq!(core.active_jobs().len(), 1);
    ticket
}

#[test]
fn a_run_started_in_the_window_shows_its_steps_and_its_end() {
    let (mut harness, core, clock) = window("live-run", SafetyProfile::Learning);
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(core.calls(CoreMethod::StartRun), 1);
    assert_eq!(core.active_jobs().len(), 1);
    assert!(shown_containing(&harness, "Run run-1 started."));

    advance(&mut harness, &core, &clock, 200);
    assert!(shown_containing(&harness, "Training 66 %"));

    advance(&mut harness, &core, &clock, 100);
    assert!(shown_containing(
        &harness,
        "Run run-1 finished after 3 steps."
    ));
    // The header shows a run only while it goes on.
    assert!(!runs_in_the_header(&harness));
    assert!(core.active_jobs().is_empty());
    let runs = core.runs(&project(&harness)).unwrap();
    assert_eq!(runs[0].state, RunState::Finished);
}

#[test]
fn closing_while_a_run_goes_on_asks_and_stops_the_run_first() {
    let (mut harness, core, _clock) = window("live-close", SafetyProfile::Learning);
    let _ticket = unfollowed_run(&mut harness, &core);
    // Each time it is asked, Enter alone stops nothing.
    let keep_has_the_keyboard = |harness: &Harness<'_, easylabs_gui::App>| {
        harness
            .get_by_role_and_label(Role::Button, "Keep EasyLabs open")
            .accesskit_node()
            .is_focused()
    };

    // The user keeps the window open: the run goes on.
    request_close(&mut harness);
    assert!(commands(&harness).contains(&ViewportCommand::CancelClose));
    harness.run();
    harness.get_by_role_and_label(Role::Dialog, "Runs are still going");
    assert!(shown_containing(&harness, "Runs are still going"));
    assert!(shown_containing(&harness, "Still computing: 1 run."));
    assert!(keep_has_the_keyboard(&harness));
    click(&mut harness, "Keep EasyLabs open");
    assert!(!shown_containing(&harness, "Runs are still going"));
    assert_eq!(core.active_jobs().len(), 1);
    assert_eq!(core.calls(CoreMethod::CancelJob), 0);

    // Now the runs are stopped in the background, then the window closes.
    request_close(&mut harness);
    assert!(commands(&harness).contains(&ViewportCommand::CancelClose));
    harness.run();
    assert!(keep_has_the_keyboard(&harness));
    harness
        .get_by_role_and_label(Role::Button, "Stop runs and close")
        .click();
    // The stopping waits in a background task, never in a frame: frames go on until the
    // window asks to close.
    until_it_closes(
        &mut harness,
        "the window asks to close once the runs have stopped",
    );
    assert_eq!(core.calls(CoreMethod::CancelJob), 1);
    assert!(core.active_jobs().is_empty());
    let runs = core.runs(&project(&harness)).unwrap();
    assert_eq!(runs[0].state, RunState::Cancelled);
}

/// Wakes the window the way `eframe` does while it is minimized: no frame is drawn. Returns
/// what the window asks of the system then.
fn wake_minimized(
    harness: &mut Harness<'_, easylabs_gui::App>,
    events: Vec<ViewportEvent>,
) -> Vec<ViewportCommand> {
    wake_without_frame(harness, true, events)
}

/// The same for a window of which the system says whether it is `minimized`, but never that it
/// is covered.
fn wake_without_frame(
    harness: &mut Harness<'_, easylabs_gui::App>,
    minimized: bool,
    events: Vec<ViewportEvent>,
) -> Vec<ViewportCommand> {
    let ctx = harness.ctx.clone();
    let mut input = egui::RawInput::default();
    let window = input.viewports.entry(ViewportId::ROOT).or_default();
    window.minimized = Some(minimized);
    window.events = events;
    let mut frame = eframe::Frame::_new_kittest();
    let app = harness.state_mut();
    let asked = ctx.run_logic(&input, |ctx| eframe::App::logic(app, ctx, &mut frame));
    asked
        .viewport_commands
        .get(&ViewportId::ROOT)
        .cloned()
        .unwrap_or_default()
}

/// Who starts a long run minimizes the window. A run that ends then is taken note of, which
/// also is what starts the next run of a group.
#[test]
fn a_minimized_window_follows_its_run() {
    let (mut harness, core, clock) = window("live-minimized", SafetyProfile::Learning);
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    assert_eq!(core.active_jobs().len(), 1);
    clock.advance(300);
    core.pump();
    wake_minimized(&mut harness, Vec::new());
    let said = easylabs_egui_kit::a11y::announcement(&harness.ctx).unwrap_or_default();
    assert!(said.contains("Run run-1 finished after 3 steps."), "{said}");
    harness.run();
    assert!(!runs_in_the_header(&harness));
}

/// The taskbar closes a window without bringing it back first.
#[test]
fn closing_a_minimized_window_asks_about_its_runs_and_shows_the_question() {
    let (mut harness, core, _clock) = window("live-close-minimized", SafetyProfile::Learning);
    let ticket = unfollowed_run(&mut harness, &core);
    let asked = wake_minimized(&mut harness, vec![ViewportEvent::Close]);
    assert!(asked.contains(&ViewportCommand::CancelClose), "{asked:?}");
    assert!(
        asked.contains(&ViewportCommand::Minimized(false)),
        "{asked:?}"
    );
    harness.run();
    assert!(shown_containing(&harness, "Runs are still going"));
    assert_eq!(core.active_jobs().len(), 1);
    drop(ticket);
}

/// Some systems hold back the frames of a covered window and do not say that it is covered.
#[test]
fn closing_a_covered_window_asks_about_its_runs_as_well() {
    let (mut harness, core, _clock) = window("live-close-covered", SafetyProfile::Learning);
    let ticket = unfollowed_run(&mut harness, &core);
    let asked = wake_without_frame(&mut harness, false, vec![ViewportEvent::Close]);
    assert!(asked.contains(&ViewportCommand::CancelClose), "{asked:?}");
    harness.run();
    assert!(shown_containing(&harness, "Runs are still going"));
    drop(ticket);
}

/// Without anything to lose, it closes where it is.
#[test]
fn a_minimized_window_closes_when_nothing_goes_on() {
    let (mut harness, _core, _clock) = window("live-close-idle", SafetyProfile::Learning);
    let asked = wake_minimized(&mut harness, vec![ViewportEvent::Close]);
    assert!(!asked.contains(&ViewportCommand::CancelClose), "{asked:?}");
    assert!(
        !asked.contains(&ViewportCommand::Minimized(false)),
        "{asked:?}"
    );
}

#[test]
fn closing_behind_a_waiting_question_never_leaves_a_run_behind() {
    let ask = Arc::new(AtomicBool::new(false));
    let (mut harness, core, _clock) = window_with(
        "live-close-question",
        SafetyProfile::Learning,
        Areas::standard().with(Box::new(Asks(Arc::clone(&ask)))),
    );
    let _ticket = unfollowed_run(&mut harness, &core);
    ask.store(true, Ordering::SeqCst);
    harness.step();
    harness.run();
    assert!(
        harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::ConfirmFreeProfile)
    );

    // Nothing is unsaved, but the run goes on: the window stays, and the question that
    // waits is to be answered first.
    request_close(&mut harness);
    assert!(commands(&harness).contains(&ViewportCommand::CancelClose));
    harness.run();
    assert!(shown_containing(&harness, "it is in front now"));
    assert!(!shown_containing(&harness, "Runs are still going"));
    assert_eq!(core.active_jobs().len(), 1);
    assert_eq!(core.calls(CoreMethod::CancelJob), 0);
}

/// Steps frames until the window asks to close; fails after [`common::PATIENCE`].
fn until_it_closes(harness: &mut Harness<'_, easylabs_gui::App>, what: &str) {
    let started = Instant::now();
    loop {
        harness.step();
        if commands(harness).contains(&ViewportCommand::Close) {
            return;
        }
        assert!(started.elapsed() < common::PATIENCE, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_question_about_runs_that_have_all_ended_is_not_asked_any_longer() {
    let (mut harness, core, clock) = window("live-close-ended", SafetyProfile::Learning);
    let _ticket = unfollowed_run(&mut harness, &core);
    request_close(&mut harness);
    harness.run();
    assert!(shown_containing(&harness, "Runs are still going"));
    // The run ends while the question is open: the window closes as asked.
    clock.advance(300);
    core.pump();
    assert!(core.active_jobs().is_empty());
    until_it_closes(&mut harness, "the window closes once no run goes on");
    harness.step();
    assert!(!shown_containing(&harness, "Still computing: 0 runs."));
    assert_eq!(core.calls(CoreMethod::CancelJob), 0);
}

/// A newer version may compute differently, and then it does not go on with a run of this one.
/// Nobody knows that here, so whoever stops a run for an update is told: by the area Train about
/// the run it follows, and by the window itself about any other.
#[test]
fn whoever_stops_a_run_for_an_update_is_told_that_it_may_not_go_on() {
    const SAID: &str = "a stopped run cannot go on with it";
    for (followed, keep) in [
        (true, "Keep the window open"),
        (false, "Keep EasyLabs open"),
    ] {
        let core = core_on(&Arc::new(ManualClock::new(0)));
        let mut home = Home::new("live-update");
        common::create_project(&core, &home.scratch);
        home.core = Arc::clone(&core);
        let mut lab = home.open(|_| {});
        open_project(&mut lab.harness);
        press(&mut lab.harness, Modifiers::CTRL, Key::Num4);
        let _ticket = if followed {
            press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
            None
        } else {
            Some(unfollowed_run(&mut lab.harness, &core))
        };
        assert_eq!(core.active_jobs().len(), 1);

        assert!(!lab.lets_close(), "the run is asked about");
        calm(&mut lab.harness);
        assert!(
            !shown_containing(&lab.harness, SAID),
            "this version goes on with its own runs"
        );
        click(&mut lab.harness, keep);

        lab.ask();
        lab.press("Update now");
        lab.wait_for_close();
        assert!(!lab.lets_close(), "the run is asked about");
        calm(&mut lab.harness);
        assert!(shown_containing(&lab.harness, SAID), "{keep}");
        // The run goes on, and the new version waits until it has ended.
        click(&mut lab.harness, keep);
        assert!(shown_containing(&lab.harness, "Version 0.2.0 is ready"));
        assert_eq!(core.active_jobs().len(), 1);
        assert_eq!(core.calls(CoreMethod::CancelJob), 0);
    }
}

#[test]
fn no_shortcut_acts_behind_a_question_about_runs() {
    let (mut harness, core, _clock) = window("live-keys", SafetyProfile::Free);
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    assert!(shown_containing(&harness, "Train without limits?"));
    let opened = core.calls(CoreMethod::OpenProject);
    // Opening a project behind the question would make it a question about another one.
    press(&mut harness, Modifiers::CTRL, Key::O);
    assert_eq!(core.calls(CoreMethod::OpenProject), opened);
    assert!(shown_containing(&harness, "Train without limits?"));
    assert_eq!(core.calls(CoreMethod::StartRun), 0);
}

#[test]
fn the_free_profile_runs_only_after_a_visible_confirmation() {
    let (mut harness, core, _clock) = window("live-free", SafetyProfile::Free);
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    assert!(shown_containing(&harness, "Train without limits?"));
    assert_eq!(
        core.calls(CoreMethod::StartRun),
        0,
        "nothing starts before the answer"
    );
    click(&mut harness, "No, do not start");
    assert!(!shown_containing(&harness, "Train without limits?"));
    assert_eq!(core.calls(CoreMethod::StartRun), 0);

    press(&mut harness, Modifiers::CTRL, Key::Enter);
    click(&mut harness, "Yes, train without limits");
    assert_eq!(core.calls(CoreMethod::StartRun), 1);
    assert_eq!(core.active_jobs().len(), 1);
    assert!(shown_containing(&harness, "Run run-1 started."));
}

#[test]
fn every_state_of_a_run_has_its_own_name_in_both_languages() {
    for language in [Language::En, Language::De] {
        let texts = UiTexts::new(language).unwrap();
        let names: Vec<String> = RunState::ALL
            .iter()
            .map(|state| texts.text(state.text_key()))
            .collect();
        for (state, name) in RunState::ALL.iter().zip(&names) {
            assert!(
                !name.contains(state.text_key()) && !name.is_empty(),
                "{language:?}: {state:?} has no text: {name}"
            );
        }
        let mut distinct = names.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), names.len(), "{language:?}: {names:?}");
    }
    let german = UiTexts::new(Language::De).unwrap();
    assert_eq!(german.text(RunState::Damaged.text_key()), "Beschädigt");
    assert_eq!(
        german.text(RunState::Interrupted.text_key()),
        "Unterbrochen"
    );
}

/// Runs `title` from the command palette, as a user does who searches for it.
fn from_palette(harness: &mut Harness<'_, easylabs_gui::App>, title: &str) {
    press(harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text(title);
    harness.run();
    press(harness, Modifiers::NONE, Key::Enter);
}

/// The run is that of the area Train, whichever area is in front; pausing it shows it.
#[test]
fn a_run_can_be_paused_from_another_area() {
    let (mut harness, core, clock) = window("live-pause", SafetyProfile::Learning);
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    advance(&mut harness, &core, &clock, 100);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    assert_eq!(harness.state().state().area, Area::Compare);

    from_palette(&mut harness, "Pause run");
    assert_eq!(core.calls(CoreMethod::CancelJob), 1);
    assert_eq!(harness.state().state().area, Area::Train);
}

#[test]
fn resume_continues_the_newest_run_the_core_can_continue_now() {
    let (mut harness, core, clock) = window("live-resume", SafetyProfile::Learning);
    let info = project(&harness);
    // Two runs, each stopped after its first step from the window. The newer one is not
    // continued now, as under a stricter profile: its state alone would let it go on.
    for held_back in [false, true] {
        press(&mut harness, Modifiers::CTRL, Key::Enter);
        advance(&mut harness, &core, &clock, 100);
        let run = core.active_jobs()[0].run.clone();
        assert!(!held_back || core.hold_back(&info.folder, &run));
        from_palette(&mut harness, "Pause run");
        advance(&mut harness, &core, &clock, 0);
        wait_until_idle(&mut harness);
    }
    let runs = core.runs(&info).unwrap();
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(
        runs.iter().all(|run| run.state == RunState::Cancelled),
        "{runs:?}"
    );
    let older = runs[0].run.clone();

    from_palette(&mut harness, "Resume run");
    assert_eq!(core.calls(CoreMethod::ResumeRun), 1);
    let active = core.active_jobs();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].run, older);
    assert!(shown_containing(&harness, &format!("Run {older} goes on.")));
}
