//! The window names a run as people do, in the time of its zone, and shows the name of the
//! files of the run when pointed at.

mod common;
mod train_support;

use easylabs_i18n::Language;
use easylabs_ir::Event;
use easylabs_workbench::{JobEnd, JobMessage};
use egui::accesskit::Role;
use egui::{Rect, pos2, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use train_support::{Lab, Setup, interrupted, lab, standard, started, step};

/// A name as the core gives it to a run: the day and the time it was made at, in world time.
const RUN: &str = "run-20261223-015127";

/// A window with the run [`RUN`] going on, at step 1 of 100.
fn computing(test: &str, setup: Setup) -> Lab {
    let mut lab = lab(test, setup, |core, recipe| {
        standard(core, recipe).naming_runs(RUN)
    });
    lab.click("Start training");
    lab.send(0, vec![started(RUN, 0), step(1, 2.0)]);
    lab
}

#[test]
fn the_header_calls_a_run_by_its_moment_and_names_its_files_under_the_pointer() {
    const LINE: &str = "Run of 23 Dec, 01:51 · 1/100";
    let mut lab = computing("names-header", Setup::default());
    let status = lab
        .harness
        .get_by_role_and_label(Role::Status, "Run in progress");
    assert_eq!(status.accesskit_node().description().as_deref(), Some(LINE));
    let named = |lab: &Lab| lab.harness.query_all_by_label_contains(RUN).count();
    let before = named(&lab);
    let at = lab
        .harness
        .get_by_role_and_label(Role::Button, "Training 1 %")
        .rect()
        .center();
    lab.harness.hover_at(at);
    // A hint shows after the pointer has rested for a moment.
    for _ in 0..60 {
        lab.harness.step();
    }
    assert!(named(&lab) > before, "the hint names the files of the run");
}

/// Lets the pointer rest at the middle of `place` until a hint shows, if there is one.
fn point_at(lab: &mut Lab, place: Rect) {
    lab.harness.hover_at(place.center());
    for _ in 0..60 {
        lab.harness.step();
    }
}

#[test]
fn the_area_train_calls_a_run_by_its_moment_and_names_its_files_under_the_pointer() {
    const TITLE: &str = "Run of 23 Dec, 01:51: running";
    const LINE: &str = "Run of 23 Dec, 01:51 · running · step 1 · loss 2.000";
    let mut lab = computing("names-train", Setup::default());
    let named = |lab: &Lab| lab.harness.query_all_by_label_contains(RUN).count();
    for (role, name) in [(Role::Heading, TITLE), (Role::Button, LINE)] {
        // Nothing of the area is under the corner of the window.
        point_at(
            &mut lab,
            Rect::from_min_size(pos2(1.0, 1.0), vec2(1.0, 1.0)),
        );
        lab.harness.get_by_role_and_label(role, name).scroll_to_me();
        lab.harness.run();
        let before = named(&lab);
        let place = lab.harness.get_by_role_and_label(role, name).rect();
        point_at(&mut lab, place);
        assert!(named(&lab) > before, "{name}: its hint names the files");
    }

    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Finished { step: 1, loss: 2.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run of 23 Dec, 01:51 finished after 1 steps.");
}

/// A window with the run [`RUN`] and a newer one of the same minute, both interrupted.
fn two_of_a_minute(test: &str) -> Lab {
    let (first, first_log) = interrupted(RUN, 5);
    let (second, second_log) = interrupted("run-20261223-015148", 7);
    lab(test, Setup::default(), move |core, recipe| {
        standard(core, recipe)
            .with_run(first, first_log, Some(10))
            .with_run(second, second_log, Some(10))
    })
}

/// Beside each other, two runs of one minute are told apart by their seconds.
#[test]
fn the_list_tells_two_runs_of_the_same_minute_apart() {
    let lab = two_of_a_minute("names-minute");
    for seconds in ["27", "48"] {
        let name = format!("Run of 23 Dec, 01:51:{seconds}");
        lab.expect(&format!("{name} · interrupted"));
        lab.expect(&format!("Continue {name}"));
    }
}

/// What else names one of two runs of a minute calls it as the list does: its title, what is said
/// about it, the header, and the question before the window closes.
#[test]
fn a_run_of_the_same_minute_as_another_is_called_as_in_the_list_everywhere() {
    let mut lab = two_of_a_minute("names-minute-everywhere");
    // The newest one is on screen.
    lab.expect("Run of 23 Dec, 01:51:48: interrupted");
    lab.click("Continue Run of 23 Dec, 01:51:48");
    lab.expect("Run of 23 Dec, 01:51:48 goes on.");
    lab.expect("Run of 23 Dec, 01:51:48: running");
    let status = lab
        .harness
        .get_by_role_and_label(Role::Status, "Run in progress");
    let line = status.accesskit_node().description().unwrap_or_default();
    assert!(line.starts_with("Run of 23 Dec, 01:51:48 · "), "{line}");
    lab.request_close();
    lab.harness.run();
    lab.expect("Closing stops the run of 23 Dec, 01:51:48.");
}

/// In a German sentence the word before the name is not said twice.
#[test]
fn the_area_train_speaks_of_a_run_in_german() {
    let setup = Setup {
        language: Language::De,
        ..Setup::default()
    };
    let mut lab = lab("names-train-german", setup, |core, recipe| {
        standard(core, recipe).naming_runs(RUN)
    });
    lab.click("Training starten");
    lab.expect("Lauf vom 23.12., 01:51 gestartet.");
    lab.send(0, vec![started(RUN, 0), step(1, 2.0)]);
    lab.expect("Lauf vom 23.12., 01:51: läuft");
    lab.expect("Lauf vom 23.12., 01:51 · läuft");
    lab.request_close();
    lab.harness.run();
    lab.expect("Schließen hält den Lauf vom 23.12., 01:51 an.");
}

/// Five and a half hours ahead of world time.
fn india(_: i64) -> Option<i64> {
    Some(5 * 3_600 + 1_800)
}

#[test]
fn the_window_shows_the_time_of_the_zone_the_program_gives_it() {
    let setup = Setup {
        services: Some(Box::new(|services| services.with_time_zone(india))),
        ..Setup::default()
    };
    let lab = computing("names-zone", setup);
    let status = lab
        .harness
        .get_by_role_and_label(Role::Status, "Run in progress");
    let line = status.accesskit_node().description();
    assert_eq!(line.as_deref(), Some("Run of 23 Dec, 07:21 · 1/100"));
}
