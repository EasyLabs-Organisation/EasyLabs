//! Comparison pictures of the window "Agents": a proposal with what it changes, one that
//! cannot be accepted, a project that is closed to agents, and one that is open without a
//! proposal; in English and in German, light and dark, wide and narrow.

mod agents_support;
mod common;
mod design_support;

use agents_support::{layer, proposal, propose, window_nowhere};
use design_support::{Design, MAIN};
use easylabs_i18n::Language;
use easylabs_workbench::{
    AgentCall, AgentProposal, AgentSender, AppSettings, SourceChange, SourceLine, ThemeChoice,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::SnapshotResults;

/// The settings of a picture.
fn look(language: Language, theme: ThemeChoice) -> impl FnOnce(&mut AppSettings) {
    move |settings| {
        settings.language = Some(language);
        settings.appearance.theme = theme;
    }
}

/// Opens the window "Agents" through the settings, which close.
#[track_caller]
fn show(window: &mut Design, show_all: &str, way_in: &str) {
    window.press(Modifiers::CTRL, Key::Comma);
    window.click(Role::Button, show_all);
    window.click(Role::Button, way_in);
}

#[track_caller]
fn show_german(window: &mut Design) {
    show(
        window,
        "Alle Einstellungen zeigen",
        "Agenten dieses Projekts …",
    );
}

/// Takes the pointer off the window, so that no control shows as hovered, and draws the
/// picture `name`.
fn picture(window: &mut Design, results: &mut SnapshotResults, name: &str) {
    window.harness.event(egui::Event::PointerGone);
    window.idle();
    let missing: Vec<String> = window
        .labels()
        .into_iter()
        .filter(|label| label.contains("[missing"))
        .collect();
    assert!(missing.is_empty(), "labels without their text: {missing:?}");
    common::pictures::compare(results, &mut window.harness, name);
}

/// `proposal` as one that came with the folder.
fn from_elsewhere(proposal: AgentProposal) -> AgentProposal {
    AgentProposal {
        sender: AgentSender::Unknown,
        ..proposal
    }
}

#[test]
fn pictures_of_a_proposal_and_of_one_that_cannot_be_accepted() {
    let mut results = SnapshotResults::new();
    let words = "A layer of width 64 gives the model more room to learn the pattern.";
    let mut english = window_nowhere(
        "pic-agents-proposal",
        look(Language::En, ThemeChoice::Light),
    );
    propose(&english, proposal("a", "helper", 64, words), 64);
    show(&mut english, "Show all settings", "Agents of this project…");
    picture(&mut english, &mut results, "agents_proposal_en");

    let mut german = window_nowhere("pic-agents-stale", look(Language::De, ThemeChoice::Dark));
    let first = from_elsewhere(proposal("a", "helper", 64, words));
    propose(&german, first, 64);
    propose(&german, proposal("b", "helper", 32, "Breite 32."), 32);
    let folder = german.folder.clone();
    assert!(german.core.change_from_outside(&folder, MAIN, layer(7)));
    show_german(&mut german);
    picture(&mut german, &mut results, "agents_stale_dark_de");
    german.press(Modifiers::NONE, Key::End);
    picture(&mut german, &mut results, "agents_stale_end_dark_de");
}

/// A proposal of which a part was not shown yet: how much is missing stands beside the
/// button that accepts it.
#[test]
fn picture_of_a_proposal_that_is_not_shown_to_its_end() {
    let mut results = SnapshotResults::new();
    let mut german = window_nowhere("pic-agents-unseen", look(Language::De, ThemeChoice::Light));
    let line = |text: String| SourceLine {
        change: SourceChange::Added,
        before: None,
        after: None,
        text,
    };
    let mut lines = vec![line("x".to_owned()); 205];
    lines[199] = line("a".repeat(2_100));
    let mut long = proposal("a", "helper", 64, "Viele Zeilen.");
    long.change.as_mut().unwrap().lines = lines;
    propose(&german, long, 64);
    show_german(&mut german);
    german.press(Modifiers::NONE, Key::End);
    picture(&mut german, &mut results, "agents_unseen_de");
}

#[test]
fn pictures_of_what_agents_may_see() {
    let mut results = SnapshotResults::new();
    let mut german = window_nowhere("pic-agents-closed", look(Language::De, ThemeChoice::Light));
    show_german(&mut german);
    picture(&mut german, &mut results, "agents_closed_de");
    let call = AgentCall {
        time: "2026-12-20T10:00:00Z".to_owned(),
        client: Some("helper".to_owned()),
        tool: Some("read_graph".to_owned()),
        refused: None,
    };
    assert!(german.core.add_agent_call(&german.folder, call));
    german.click(Role::Button, "Agenten dieses Projekt lesen lassen");
    german.click(Role::DisclosureTriangle, "Was Agenten angefragt haben");
    picture(&mut german, &mut results, "agents_open_de");
    german.harness.set_size(vec2(640.0, 480.0));
    german.press(Modifiers::NONE, Key::Home);
    picture(&mut german, &mut results, "agents_open_narrow_de");
}
