//! What the window says by itself about the agents of a project, before anyone opens the
//! window "Agents".

mod agents_support;
mod common;
mod design_support;

use agents_support::{LOOK_AGAIN, proposal, window};
use design_support::{Design, MAIN};
use easylabs_workbench::{Core as _, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use std::collections::BTreeSet;

/// Whether the window has the button `label`.
fn has_button(window: &Design, label: &str) -> bool {
    window
        .harness
        .query_all_by_role_and_label(Role::Button, label)
        .next()
        .is_some()
}

/// The program ended in the middle of an acceptance: a file may hold what was proposed, and
/// the person did not hear that it was accepted.
#[test]
fn a_change_that_was_broken_off_shows_in_the_status_bar() {
    let mut window = window("agents-broken", |_| {});
    let broken = proposal("a", "helper", 64, "Wider.");
    assert!(
        window
            .core
            .break_off_agent_change(&window.folder, broken, &[MAIN])
    );
    let project = window.harness.state().state().project.as_ref();
    let project = project.expect("a project").info.clone();
    window
        .core
        .open_to_agents(&project, None, &BTreeSet::new(), &TaskContext::detached())
        .unwrap();
    // The window looks when the person comes back to it.
    window.harness.input_mut().focused = false;
    window.harness.step();
    window.harness.input_mut().focused = true;
    window.harness.step();
    window.idle();
    assert!(
        window.shown("1 proposal of an agent"),
        "{:#?}",
        window.labels()
    );
}

/// Agents see nothing of the project, and a file may hold part of a change all the same.
#[test]
fn a_broken_off_change_is_said_on_opening_also_while_agents_see_nothing() {
    const SAID: &str = "1 change of an agent was broken off";
    let mut window = window("agents-broken-closed", |_| {});
    assert!(!has_button(&window, SAID));
    let broken = proposal("a", "helper", 64, "Wider.");
    assert!(
        window
            .core
            .break_off_agent_change(&window.folder, broken, &[MAIN])
    );
    window.press(Modifiers::CTRL, Key::O);
    window.wait_for("the window says it", |window| has_button(window, SAID));
    window.idle();
    assert!(!window.shown_containing("proposal of an agent"));
    // The button is the way to the window where the files are put back.
    window.click(Role::Button, SAID);
    assert!(window.shown(LOOK_AGAIN), "{:#?}", window.labels());
    window.click(Role::Button, "Put the files back");
    window.wait_for("nothing is broken off", |window| !has_button(window, SAID));
}
