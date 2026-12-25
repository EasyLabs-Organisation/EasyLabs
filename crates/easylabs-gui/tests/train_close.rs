//! Closing the window while a run goes on asks first, stops the run when asked to, and
//! closes once it stopped; without a run the window closes as before.

mod common;
mod train_support;

use common::asking::Asks;
use easylabs_i18n::Language;
use easylabs_workbench::{CoreMethod, Dialog};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, vec2};
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use train_support::{Setup, lab, standard, started, step};

#[test]
fn closing_without_a_run_closes_at_once() {
    let mut lab = lab("train-close-idle", Setup::default(), standard);
    lab.request_close();
    assert!(!lab.commands().contains(&ViewportCommand::CancelClose));
}

#[test]
fn closing_during_a_run_asks_and_closes_after_the_run_stopped() {
    let mut lab = lab("train-close-run", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);

    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.run();
    lab.expect("Closing stops the run run-1");
    lab.click("Keep the window open");
    assert!(!lab.shows("Closing stops the run run-1"));
    assert!(lab.calls().cancels.is_empty());

    lab.request_close();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::Button, "Stop the run and close")
        .click();
    let mut closed = false;
    for _ in 0..500 {
        lab.harness.step();
        if lab.commands().contains(&ViewportCommand::Close) {
            closed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(lab.calls().cancels.len(), 1, "the run was asked to stop");
    assert!(closed, "the window closes once the run stopped");
}

/// Whoever reads with large text sees both answers, on a small notebook and in the smallest
/// window: the explanation scrolls, not the buttons.
#[test]
fn the_answers_stay_in_view_with_the_largest_text() {
    let setup = Setup {
        language: Language::De,
        look: Some(Box::new(|settings| {
            settings.appearance.text_size_percent = 200;
        })),
        ..Setup::default()
    };
    let mut lab = lab("train-close-large-text", setup, standard);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.request_close();
    lab.harness.run();
    for size in [vec2(1366.0, 768.0), vec2(683.0, 384.0), vec2(480.0, 360.0)] {
        lab.harness.set_size(size);
        lab.harness.run_steps(4);
        let window = lab.harness.ctx.content_rect();
        for answer in ["Fenster offen lassen", "Lauf anhalten und schließen"] {
            let button = lab
                .harness
                .get_by_role_and_label(Role::Button, answer)
                .rect();
            assert!(
                window.contains_rect(button),
                "{size:?}: {answer} at {button:?}"
            );
        }
    }
}

#[test]
fn closing_while_a_run_is_being_started_asks_and_stops_that_run() {
    let mut lab = lab("train-close-starting", Setup::default(), |core, recipe| {
        standard(core, recipe).holding_starts()
    });
    // The core takes its time: the start has no answer yet.
    lab.harness
        .get_by_role_and_label(Role::Button, "Start training")
        .click();
    lab.harness.step();
    lab.harness.step();

    lab.request_close();
    assert!(
        lab.commands().contains(&ViewportCommand::CancelClose),
        "the window stays open while a run is being started"
    );
    lab.harness.step();
    lab.expect("A run is being started");
    lab.harness
        .get_by_role_and_label(Role::Button, "Stop the run and close")
        .click();
    lab.harness.step();
    lab.source.let_starts_go();
    let since = Instant::now();
    loop {
        lab.harness.step();
        if lab.commands().contains(&ViewportCommand::Close) {
            break;
        }
        assert!(
            since.elapsed() < common::PATIENCE,
            "the window closes once the run that was being started has stopped"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(lab.calls().starts.len(), 1);
    assert_eq!(lab.calls().cancels.len(), 1, "the started run was stopped");
}

/// The area Train follows a run the core of the window does not know: only the area can say
/// that it goes on. Also while the run is only being started.
#[test]
fn closing_behind_a_question_of_the_window_never_loses_a_run_of_the_area() {
    for starting in [false, true] {
        let ask = Arc::new(AtomicBool::new(false));
        let setup = Setup {
            stand_in: Some(Box::new(Asks(Arc::clone(&ask)))),
            ..Setup::default()
        };
        let mut lab = lab("train-close-question", setup, |core, recipe| {
            let source = standard(core, recipe);
            if starting {
                source.holding_starts()
            } else {
                source
            }
        });
        lab.harness
            .get_by_role_and_label(Role::Button, "Start training")
            .click();
        lab.harness.step();
        lab.harness.step();
        if !starting {
            common::wait_until_idle(&mut lab.harness);
            lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
        }
        ask.store(true, Ordering::SeqCst);
        lab.harness.step();
        lab.harness.step();
        let dialogs = &lab.harness.state().state().dialogs;
        assert!(dialogs.contains(&Dialog::ConfirmFreeProfile));

        lab.request_close();
        assert!(
            lab.commands().contains(&ViewportCommand::CancelClose),
            "the window stays open (starting: {starting})"
        );
        lab.harness.step();
        lab.expect("it is in front now");
        assert!(
            !lab.shows("Stop the run and close"),
            "one question at a time"
        );
        lab.source.let_starts_go();
    }
}

#[test]
fn nothing_passes_the_question_the_area_asks_before_closing() {
    let mut lab = lab("train-close-front", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    lab.request_close();
    lab.harness.run();
    lab.expect("Closing stops the run run-1");
    let opened = lab.source.core.calls(CoreMethod::OpenProject);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::O);
    assert_eq!(lab.source.core.calls(CoreMethod::OpenProject), opened);
    // Closing again asks nothing more and loses nothing.
    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.run();
    lab.expect("Closing stops the run run-1");
    assert!(lab.calls().cancels.is_empty());
}
