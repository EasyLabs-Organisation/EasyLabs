//! A save belongs to the state it writes, and every save is told apart from every other one,
//! also from another save of the same state: an undo while a save runs counts as unsaved and
//! closing asks; the window never closes while a save runs and closes only once the state
//! on screen is on disk; a save that fails is not taken for one that worked, nor the other
//! way round.
//!
//! The tests use only what the window offered before saves had numbers of their own, so
//! that they can be run against that earlier window too.

mod common;
mod design_support;

use design_support::{Design, MAIN, Setup, design, graph, node};
use easylabs_gui::StoreCall;
use easylabs_ir::ParamValue;
use easylabs_workbench::{CoreFailure, Dialog};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::kittest::Queryable as _;
use std::time::{Duration, Instant};

fn one_layer() -> easylabs_ir::Graph {
    graph(
        "model",
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    )
}

fn request_close(design: &mut Design) {
    design
        .harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
}

/// Whether the window told the system to close it in the last frame.
fn closes(design: &Design) -> bool {
    design
        .harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(&ViewportCommand::Close))
}

fn asking(design: &Design) -> bool {
    design
        .harness
        .state()
        .state()
        .dialogs
        .contains(&Dialog::UnsavedChanges)
}

/// Whether a save of the graph is held or runs.
fn saves_under_way(design: &Design) -> bool {
    design.store.held(StoreCall::Save) > 0
        || design
            .harness
            .state()
            .running_tasks()
            .iter()
            .any(|task| task == "task.design_save")
}

fn stored_nodes(design: &Design) -> Option<usize> {
    design
        .store
        .stored(&design.folder, MAIN)
        .map(|stored| stored.graph.nodes.len())
}

fn press(design: &mut Design, key: Key) {
    design.harness.key_press_modifiers(Modifiers::CTRL, key);
    design.steps(4);
}

/// Steps `count` frames; fails if the window is told to close in a frame while a save is
/// still under way. Returns whether the window was told to close in one of them.
fn frames(design: &mut Design, count: usize) -> bool {
    let mut told = false;
    for _ in 0..count {
        design.harness.step();
        assert!(
            !(closes(design) && saves_under_way(design)),
            "the window was told to close while a save is still under way"
        );
        told |= closes(design);
    }
    told
}

/// Clicks the button `label` and steps three frames; returns whether the window was told
/// to close in one of them.
fn click_now(design: &mut Design, label: &str) -> bool {
    design
        .harness
        .get_by_role_and_label(Role::Button, label)
        .click();
    frames(design, 3)
}

/// Steps frames until the window is told to close; fails after the patience of the tests or
/// if it is told so while a save is under way.
#[track_caller]
fn wait_close(design: &mut Design, what: &str) {
    let started = Instant::now();
    while !frames(design, 1) {
        assert!(
            started.elapsed() < common::PATIENCE,
            "gave up waiting: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Lets the oldest held save end (with `failure`, if given), waits until it ended, and
/// steps frames; fails if the window is told to close in a frame while a save is still
/// under way. Returns whether the window was told to close.
fn one_save_ends(design: &mut Design, failure: Option<CoreFailure>) -> bool {
    let ended = design.store.ended(StoreCall::Save);
    design.store.let_one_go(StoreCall::Save, failure);
    let started = Instant::now();
    while design.store.ended(StoreCall::Save) == ended {
        assert!(started.elapsed() < common::PATIENCE, "a save ends");
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut told = false;
    for _ in 0..12 {
        told |= frames(design, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    told
}

/// Two nodes on screen and a save of them held: the state the tests start from.
fn saving_two_nodes(test: &str) -> Design {
    let mut design = design(test, Setup::new(one_layer()));
    design.click(Role::Button, "Insert Linear");
    design.store.hold(StoreCall::Save);
    press(&mut design, Key::S);
    assert!(saves_under_way(&design), "the save of two nodes runs");
    design
}

#[test]
fn an_undo_while_a_save_runs_is_unsaved_and_closing_asks() {
    let mut design = saving_two_nodes("identity-undo");
    press(&mut design, Key::Z);
    assert_eq!(design.graph().nodes.len(), 1);
    assert!(
        design.unsaved(),
        "the save under way puts two nodes on disk, the screen shows one: unsaved"
    );
    request_close(&mut design);
    assert!(!frames(&mut design, 3));
    assert!(asking(&design), "closing asks");
    assert!(
        !click_now(&mut design, "Save and close"),
        "the window waits for the saves"
    );
    design.store.release(StoreCall::Save);
    wait_close(
        &mut design,
        "the window closes once the state on screen is on disk",
    );
    assert!(!saves_under_way(&design));
    assert_eq!(
        stored_nodes(&design),
        Some(1),
        "the disk holds what was shown"
    );
}

#[test]
fn the_window_never_closes_while_a_save_runs() {
    let mut design = saving_two_nodes("identity-first-works");
    request_close(&mut design);
    let mut told = frames(&mut design, 3);
    if asking(&design) {
        told |= click_now(&mut design, "Save and close");
    }
    assert!(!told);
    // The first save works; one of the same state may still be under way.
    let told = one_save_ends(&mut design, None);
    design.store.release(StoreCall::Save);
    if !told {
        wait_close(&mut design, "the window closes once every save ended");
    }
    assert!(!saves_under_way(&design));
    assert_eq!(stored_nodes(&design), Some(2));
}

#[test]
fn a_failed_save_is_not_taken_for_the_save_for_leaving() {
    let mut design = saving_two_nodes("identity-first-fails");
    request_close(&mut design);
    let mut told = frames(&mut design, 3);
    if asking(&design) {
        told |= click_now(&mut design, "Save and close");
    }
    assert!(!told);
    let told = one_save_ends(
        &mut design,
        Some(CoreFailure::other("EL-TEST-001", "disk full")),
    );
    assert!(!told, "the state on screen is not on disk");
    let gave_up = design
        .harness
        .state()
        .notices()
        .iter()
        .any(|notice| notice.starts_with("Not all changes could be saved"));
    assert!(
        !(gave_up && saves_under_way(&design)),
        "saving was given up while a save of the same state still runs"
    );
    assert!(design.unsaved() || saves_under_way(&design));
    // The window goes on: it asks again, and saving again works.
    design.store.release(StoreCall::Save);
    let mut told = false;
    let started = Instant::now();
    while !asking(&design) && !told {
        assert!(
            started.elapsed() < common::PATIENCE,
            "gave up waiting: the save ends or the question comes"
        );
        told = frames(&mut design, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    if asking(&design) {
        told |= click_now(&mut design, "Save and close");
    }
    if !told {
        wait_close(&mut design, "the window closes once the graph is saved");
    }
    assert!(!saves_under_way(&design));
    assert_eq!(stored_nodes(&design), Some(2));
}
