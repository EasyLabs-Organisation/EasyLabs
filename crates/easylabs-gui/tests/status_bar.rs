//! The status bar is one quiet line, whatever the window said last and in both languages: on
//! the left the one thing the window says, on the right, for experts, the limits of the project
//! with their button. A task that runs stands in it as well and moves nothing. What is cut off is
//! still read by a screen reader, and what never changes is not in it.

mod common;
mod library_support;
mod update_support;

use common::{
    create_project, fake_core, fake_core_builder, gated::GatedCore, harness, harness_started_as,
    harness_with, open_project, press, save_settings, scratch_folder, services, services_of,
    told_with_the_status_bar, wait_until_idle,
};
use easylabs_api::{CommandLevel, CommandSpec};
use easylabs_egui_kit::testing::{assert_idle, drawn_rows, region_rect};
use easylabs_egui_kit::theme_of;
use easylabs_gui::{App, AreaContext, AreaView, Areas, ShellRequest};
use easylabs_i18n::Language;
use easylabs_workbench::{ActionId, Area, Arrangement, Msg, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, Rect, Ui, ViewportId, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use update_support::{Releases, network, release};

const SHORT: &str = "Saved.";
const ON_THE_WAY: &str = "Created and opened.";
const LONG: &str = "Not quite. Read the reasons below, look at the place in the lesson again, \
                    and then choose another answer.";

/// An area that makes the window say something.
struct TalkingArea(&'static str);

impl AreaView for TalkingArea {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button("Say it").clicked() {
            ctx.request(ShellRequest::Announce(self.0.to_owned()));
        }
        if ui.button("Say it and go").clicked() {
            ctx.request(ShellRequest::Announce(ON_THE_WAY.to_owned()));
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Design)));
        }
    }
}

/// A window of an expert with a project open that said `said` last.
fn window_that_said(language: Language, said: &'static str) -> Harness<'static, App> {
    window_in(Arrangement::Expert, language, said)
}

/// The same in `arrangement`.
fn window_in(
    arrangement: Arrangement,
    language: Language,
    said: &'static str,
) -> Harness<'static, App> {
    let scratch = scratch_folder("status-bar");
    save_settings(&scratch, |settings| {
        settings.language = Some(language);
        settings.workspace.arrangement = arrangement;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let areas = Areas::standard().with(Box::new(TalkingArea(said)));
    let mut harness = harness_with(services(core, &scratch), areas, common::WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    click(&mut harness, "Say it");
    harness
}

/// Clicks the button `label` of the area, which every pane of it draws.
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .expect("the button of the area")
        .click_accesskit();
    wait_until_idle(harness);
}

fn status_bar(harness: &Harness<'_, App>) -> Rect {
    let name = harness.state().texts().text("shell.status_bar");
    region_rect(harness, &name).expect("the status bar is shown")
}

/// The rows of text to be seen in the status bar.
fn shown_in_bar(harness: &Harness<'_, App>) -> Vec<String> {
    let bar = status_bar(harness);
    drawn_rows(harness, |_| false)
        .into_iter()
        .filter(|row| bar.contains(row.ink.center()))
        .map(|row| row.text)
        .collect()
}

#[test]
fn the_status_bar_takes_one_row_at_every_width() {
    for language in [Language::En, Language::De] {
        for said in [SHORT, LONG] {
            let mut harness = window_that_said(language, said);
            for width in [480.0, 640.0, 800.0, 1024.0, 1180.0, 1280.0, 1440.0] {
                harness.set_size(vec2(width, 800.0));
                harness.run_steps(3);
                let bar = status_bar(&harness);
                let control = theme_of(&harness.ctx).metrics().min_interactive;
                assert!(
                    bar.height() < 1.5 * control,
                    "{language:?} {width} “{said}”: {bar:?} shows {:?}",
                    shown_in_bar(&harness)
                );
            }
        }
    }
}

/// A task that goes on for a while stands behind the words that say what it does, with its bar
/// and its "Cancel". A row of its own would move the whole window as it comes, and once more as it
/// goes.
#[test]
fn a_single_task_stands_in_the_quiet_line_and_moves_nothing() {
    for language in [Language::En, Language::De] {
        for width in [480.0, 800.0, 1280.0] {
            let scratch = scratch_folder("status-one-task");
            save_settings(&scratch, |settings| settings.language = Some(language));
            let core = fake_core(Duration::ZERO);
            create_project(&core, &scratch);
            let (core, gate) = GatedCore::new(core);
            let mut harness = harness(services_of(core, &scratch), vec2(width, 800.0));
            let at_rest = status_bar(&harness);
            harness.key_press_modifiers(Modifiers::CTRL, Key::O);
            harness.run();
            gate.wait_for_arrival();
            harness.run_steps(3);

            let bar = status_bar(&harness);
            let about = format!("{language:?} {width}: {:?}", shown_in_bar(&harness));
            assert!((bar.height() - at_rest.height()).abs() < 0.5, "{about}");
            let progress = harness.get_by_role(Role::ProgressIndicator);
            let name = progress.accesskit_node().label().unwrap_or_default();
            let beginning: String = name.chars().take(8).collect();
            let words = place_of(&harness, &beginning).expect(&about);
            let cancel = harness.state().texts().text("action.cancel");
            let cancel = harness.get_by_role_and_label(Role::Button, &cancel).rect();
            let progress = progress.rect();
            for part in [progress, cancel] {
                assert!(bar.expand(0.5).contains_rect(part), "{part:?}, {about}");
            }
            assert!(words.x < progress.left(), "{about}");
            assert!(progress.right() < cancel.left(), "{about}");

            gate.open();
            wait_until_idle(&mut harness);
            let after = status_bar(&harness);
            assert!((after.height() - at_rest.height()).abs() < 0.5, "{about}");
        }
    }
}

/// A line that grew with what stands in it would move the whole window with it.
#[test]
fn the_status_bar_is_as_high_with_a_project_as_without_one() {
    let scratch = scratch_folder("status-height");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), common::WIDE);
    let before = status_bar(&harness);
    assert_eq!(shown_in_bar(&harness), ["Ready"]);
    open_project(&mut harness);
    let after = status_bar(&harness);
    harness.get_by_role_and_label(Role::Button, "Change limits…");
    assert!(
        (before.height() - after.height()).abs() < 0.5,
        "{before:?} then {after:?}"
    );
}

/// A newer version is one button at the end of the bar, which stays as high as it was. Without
/// one nobody speaks of updates there.
#[test]
fn a_newer_version_of_easylabs_is_one_button_in_the_status_bar() {
    for (language, ready, button) in [
        (Language::En, "Ready", "Update to 99.0.0"),
        (Language::De, "Bereit", "Update auf 99.0.0"),
    ] {
        let after_a_start_that_finds = |version: &str| {
            let releases = Releases::answering(&[release(&format!("v{version}"), "News", "")]);
            let lab = update_support::open("status-update", network(&releases), |settings| {
                settings.language = Some(language);
                settings.updates.check_at_start = true;
            });
            assert_eq!(releases.requests().len(), 1, "the start asked");
            lab.harness
        };
        let quiet = after_a_start_that_finds(common::VERSION);
        assert_eq!(shown_in_bar(&quiet), [ready]);
        let news = after_a_start_that_finds("99.0.0");
        assert_eq!(shown_in_bar(&news), [ready, button]);
        news.get_by_role_and_label(Role::Button, button);
        let (before, after) = (status_bar(&quiet), status_bar(&news));
        assert!(
            (before.height() - after.height()).abs() < 0.5,
            "{language:?}: {before:?} then {after:?}"
        );
    }
}

/// Where the buttons take a row of their own, they do so whatever the window says: a message
/// must not push everything above it up and down.
#[test]
fn the_status_bar_is_as_high_whatever_it_says_with_large_text_in_a_small_window() {
    for (language, ready) in [(Language::En, "Ready"), (Language::De, "Bereit")] {
        let scratch = scratch_folder("status-steady");
        save_settings(&scratch, |settings| {
            settings.language = Some(language);
            settings.workspace.arrangement = Arrangement::Expert;
            settings.appearance.text_size_percent = 200;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let areas = Areas::standard().with(Box::new(TalkingArea(LONG)));
        let size = vec2(480.0, 600.0);
        let mut harness = harness_with(services(core, &scratch), areas, size);
        open_project(&mut harness);
        press(&mut harness, Modifiers::CTRL, Key::Num4);
        assert!(shown_in_bar(&harness).contains(&ready.to_owned()));
        let quiet = status_bar(&harness);
        click(&mut harness, "Say it");
        let said = status_bar(&harness);
        assert!(
            (quiet.height() - said.height()).abs() < 0.5,
            "{language:?}: {quiet:?} then {said:?} shows {:?}",
            shown_in_bar(&harness)
        );
    }
}

/// Where the button and the message have no room beside each other, the bar takes one more row:
/// it grows in the same frame and ends where the window does.
#[test]
fn the_status_bar_ends_with_the_window_in_the_frame_it_changes_its_height() {
    let mut harness = window_that_said(Language::En, LONG);
    harness.set_size(vec2(1280.0, 600.0));
    harness.run();
    let one_row = status_bar(&harness);
    for width in [260.0, 1280.0, 240.0] {
        harness.set_size(vec2(width, 600.0));
        harness.step();
        let bar = status_bar(&harness);
        assert!(
            (bar.bottom() - one_row.bottom()).abs() < 1.0,
            "{width}: {bar:?} beside {one_row:?}"
        );
        assert_eq!(bar.height() > 1.5 * one_row.height(), width < 600.0);
        harness.run();
        assert_idle(&mut harness);
    }
}

/// One thing stands on the left. What stays the same while a person works is not in the bar:
/// in the simple view the limits of the project are not either.
#[test]
fn a_message_stands_alone_and_nothing_that_never_changes_beside_it() {
    for (arrangement, shown) in [
        (Arrangement::Simple, &[LONG][..]),
        (
            Arrangement::Expert,
            &[LONG, "Limits: Learning", "Change limits…"][..],
        ),
    ] {
        let mut harness = window_in(arrangement, Language::En, LONG);
        harness.set_size(vec2(2200.0, 800.0));
        harness.run_steps(3);
        assert_eq!(shown_in_bar(&harness), shown, "{arrangement:?}");
        assert_eq!(
            told_with_the_status_bar(&harness),
            "Offline: nothing is downloaded without your click."
        );
    }
}

#[test]
fn what_the_status_bar_cuts_short_is_still_told() {
    let mut harness = window_that_said(Language::En, LONG);
    harness.set_size(vec2(640.0, 800.0));
    harness.run_steps(3);
    let shown = shown_in_bar(&harness);
    let cut = |row: &String| row.starts_with("Not quite.") && row.ends_with('…');
    assert!(shown.iter().any(cut), "{shown:?}");
    // A screen reader reads the whole of it.
    harness.get_by_role_and_label(Role::Label, LONG);
    let button = harness.get_by_role_and_label(Role::Button, "Change limits…");
    let hint = button.accesskit_node().description().unwrap_or_default();
    assert!(hint.starts_with("Limits: Learning."), "{hint}");
}

/// What was said about one area says nothing about the next one.
#[test]
fn a_message_goes_with_the_area_it_was_said_in() {
    let mut harness = window_that_said(Language::En, SHORT);
    assert!(shown_in_bar(&harness).contains(&SHORT.to_owned()));
    for key in [Key::Num2, Key::Num4] {
        press(&mut harness, Modifiers::CTRL, key);
        let shown = shown_in_bar(&harness);
        assert!(!shown.contains(&SHORT.to_owned()), "{shown:?}");
        assert!(shown.contains(&"Ready".to_owned()), "{shown:?}");
    }
}

/// Nobody could read it in the area that is left.
#[test]
fn a_message_said_on_the_way_to_another_area_is_seen_there() {
    let mut harness = window_that_said(Language::En, SHORT);
    click(&mut harness, "Say it and go");
    assert_eq!(harness.state().state().area, Area::Design);
    let shown = shown_in_bar(&harness);
    assert!(shown.contains(&ON_THE_WAY.to_owned()), "{shown:?}");
    press(&mut harness, Modifiers::CTRL, Key::Num3);
    let shown = shown_in_bar(&harness);
    assert!(!shown.contains(&ON_THE_WAY.to_owned()), "{shown:?}");
}

#[test]
fn the_profile_and_its_button_stand_in_one_row_at_every_width() {
    let english = ("Limits: Learning", "Change limits…");
    let german = ("Grenzen: Lernen", "Grenzen ändern …");
    for (language, (profile, button)) in [(Language::En, english), (Language::De, german)] {
        for said in [SHORT, LONG] {
            let mut harness = window_that_said(language, said);
            for width in [480.0, 560.0, 640.0, 720.0, 800.0, 900.0, 1024.0, 1180.0] {
                harness.set_size(vec2(width, 600.0));
                harness.run_steps(3);
                let profile = harness.get_by_role_and_label(Role::Label, profile).rect();
                let button = harness.get_by_role_and_label(Role::Button, button).rect();
                assert!(
                    (profile.center().y - button.center().y).abs() < 2.0
                        && profile.right() < button.left(),
                    "{language:?} {width}: {profile:?} and {button:?}"
                );
            }
        }
    }
}

/// Tab goes through the buttons at the bottom as a person reads them: the limits, then the
/// command line at the right end.
#[test]
fn tab_goes_through_the_status_bar_from_left_to_right() {
    let scratch = scratch_folder("status-order");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let runs = CommandSpec {
        id: "runs".to_owned(),
        level: CommandLevel::Read,
        title: "Runs".to_owned(),
        summary: "Lists the runs.".to_owned(),
        arguments: Vec::new(),
    };
    let core = Arc::new(fake_core_builder().command(runs).build());
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), common::WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    harness
        .get_by_role_and_label(Role::Button, "Change limits…")
        .focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Tab);
    let copy = harness.get_by_role_and_label(Role::Button, "Copy");
    assert!(copy.is_focused(), "{:?}", shown_in_bar(&harness));
}

/// What a button of [`SteppingArea`] does.
type Step = fn(&mut AreaContext<'_>);

/// An area with a button for each step of a test.
struct SteppingArea(&'static [(&'static str, Step)]);

impl AreaView for SteppingArea {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        for (label, step) in self.0 {
            if ui.button(*label).clicked() {
                step(ctx);
            }
        }
    }
}

const STEPS: &[(&str, Step)] = &[
    ("Say something short", |ctx| say(ctx, SHORT)),
    ("Say something long", |ctx| say(ctx, LONG)),
    ("Say it on the way", |ctx| {
        say(ctx, SHORT);
        ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Data)));
    }),
    ("Do something", |ctx| {
        ctx.request(ShellRequest::Run(ActionId::ToggleArrangement));
    }),
    ("Say it and begin", |ctx| {
        begin(ctx);
        say(ctx, SHORT);
    }),
    ("Only begin", |ctx| begin(ctx)),
];

fn say(ctx: &mut AreaContext<'_>, text: &str) {
    ctx.request(ShellRequest::Announce(text.to_owned()));
}

/// Whether the task of [`begin`] goes on. A single test begins one.
static GOES_ON: AtomicBool = AtomicBool::new(false);

/// Begins a task that goes on until [`GOES_ON`] is taken back.
fn begin(ctx: &AreaContext<'_>) {
    GOES_ON.store(true, Ordering::SeqCst);
    let _ = ctx.tasks.spawn(Msg::new("task.open_project"), true, |_| {
        while GOES_ON.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    });
}

/// A window with a project open that shows the area with the buttons of [`STEPS`]. Without
/// `messages_stay` its messages go after their time.
fn window_with_steps(messages_stay: bool) -> Harness<'static, App> {
    let scratch = scratch_folder("status-bar-steps");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let areas = Areas::standard().with(Box::new(SteppingArea(STEPS)));
    let services = services(core, &scratch);
    let mut harness = harness_started_as(services, areas, common::WIDE, messages_stay);
    wait_until_idle(&mut harness);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    harness
}

/// Presses the button `label` of [`STEPS`] and draws a few frames.
#[track_caller]
fn take_step(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .next()
        .expect("the button of the area")
        .click_accesskit();
    harness.run_steps(3);
}

/// Lets `seconds` pass for the window, whose frames count as a quarter of a second each.
fn pass(harness: &mut Harness<'_, App>, seconds: usize) {
    harness.run_steps(4 * seconds);
}

/// Where the status bar shows a text that begins with `beginning`, also if it is cut short.
fn place_of(harness: &Harness<'_, App>, beginning: &str) -> Option<Pos2> {
    let bar = status_bar(harness);
    drawn_rows(harness, |_| false)
        .into_iter()
        .filter(|row| bar.contains(row.ink.center()))
        .find(|row| row.text.starts_with(beginning))
        .map(|row| row.ink.center())
}

fn says(harness: &Harness<'_, App>, beginning: &str) -> bool {
    place_of(harness, beginning).is_some()
}

/// A click says something once its frame is drawn, and the next frame sees the task it began. What
/// was said in that step stays beside the task: else it would be gone before anybody read it. What
/// was said before gives way to the task.
#[test]
fn what_a_step_says_stays_beside_the_task_it_began() {
    let mut harness = window_with_steps(true);
    let task = harness.state().texts().text("task.open_project");
    for (step, said, gives_way) in [
        ("Say it and begin", SHORT, task.as_str()),
        ("Only begin", task.as_str(), SHORT),
    ] {
        take_step(&mut harness, step);
        harness.get_by_role(Role::ProgressIndicator);
        let shown = shown_in_bar(&harness);
        assert!(says(&harness, said), "{step}: {shown:?}");
        assert!(!says(&harness, gives_way), "{step}: {shown:?}");
        GOES_ON.store(false, Ordering::SeqCst);
        wait_until_idle(&mut harness);
        pass(&mut harness, 1);
        assert!(says(&harness, SHORT), "it is the last word all the same");
    }
}

/// A long message takes longer to read. The window asks for the frame without it, because at
/// rest it draws none by itself.
#[test]
fn a_message_goes_after_the_time_it_takes_to_read_it() {
    for (label, beginning, read, gone) in [
        ("Say something short", SHORT, 3, 10),
        ("Say something long", "Not quite.", 10, 20),
    ] {
        let mut harness = window_with_steps(false);
        take_step(&mut harness, label);
        pass(&mut harness, read);
        assert!(says(&harness, beginning), "gone too soon: {beginning}");
        let root = harness.output().viewport_output.get(&ViewportId::ROOT);
        let next_frame = root.map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        assert!(
            next_frame > Duration::ZERO && next_frame < Duration::from_secs(20),
            "{next_frame:?}"
        );
        pass(&mut harness, gone - read);
        assert!(!says(&harness, beginning), "still there: {beginning}");
    }
}

/// Whoever works in another program meanwhile finds the message when they come back.
#[test]
fn a_message_waits_until_somebody_is_at_the_window() {
    let mut harness = window_with_steps(false);
    harness.input_mut().focused = false;
    take_step(&mut harness, "Say something short");
    pass(&mut harness, 60);
    assert!(says(&harness, SHORT));
    harness.input_mut().focused = true;
    pass(&mut harness, 3);
    assert!(says(&harness, SHORT), "time to read it begins now");
    pass(&mut harness, 10);
    assert!(!says(&harness, SHORT));
}

/// A window at rest that nobody is at draws no frame. The first one after an hour is that of the
/// return, and the message is in it.
#[test]
fn whoever_comes_back_after_an_hour_without_a_frame_finds_the_message() {
    let mut harness = window_with_steps(false);
    harness.input_mut().focused = false;
    take_step(&mut harness, "Say something short");
    let left = harness.ctx.input(|input| input.time);
    harness.input_mut().time = Some(left + 3_600.0);
    harness.input_mut().focused = true;
    harness.step();
    harness.input_mut().time = None;
    assert!(says(&harness, SHORT), "the frame of the return shows it");
    pass(&mut harness, 3);
    assert!(says(&harness, SHORT), "time to read it begins now");
    pass(&mut harness, 10);
    assert!(!says(&harness, SHORT));
}

/// A message that is cut short is read whole under the pointer.
#[test]
fn a_message_stays_under_the_pointer() {
    let mut harness = window_with_steps(false);
    take_step(&mut harness, "Say something long");
    let place = place_of(&harness, "Not quite.").expect("the message is shown");
    harness.hover_at(place);
    pass(&mut harness, 60);
    assert!(says(&harness, "Not quite."));
    harness.hover_at(pos2(640.0, 300.0));
    pass(&mut harness, 5);
    assert!(!says(&harness, "Not quite."));
}

#[test]
fn a_message_goes_with_another_area_and_with_the_next_thing_the_person_does() {
    let mut harness = window_with_steps(true);
    take_step(&mut harness, "Say something short");
    assert!(says(&harness, SHORT));
    press(&mut harness, Modifiers::CTRL, Key::Num3);
    assert!(!says(&harness, SHORT), "it was about the area before");
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    assert!(!says(&harness, SHORT), "it does not come back");

    take_step(&mut harness, "Say something short");
    press(&mut harness, Modifiers::CTRL, Key::K);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(
        says(&harness, SHORT),
        "looking for something changes nothing"
    );
    take_step(&mut harness, "Do something");
    wait_until_idle(&mut harness);
    assert!(!says(&harness, SHORT), "something else was done since");
}

/// What is said in the step that leads to another area is about what is there now.
#[test]
fn a_message_said_on_the_way_to_another_area_is_read_there() {
    let mut harness = window_with_steps(true);
    take_step(&mut harness, "Say it on the way");
    assert_eq!(harness.state().state().area, Area::Data);
    assert!(says(&harness, SHORT));
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    assert!(!says(&harness, SHORT));
}
