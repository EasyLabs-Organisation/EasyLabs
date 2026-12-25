//! A window on a project that agents propose changes to, for the tests of the window
//! "Agents" and its pictures.
#![allow(dead_code)]

use crate::design_support::{Design, MAIN, Setup, design, graph, node};
use easylabs_ir::{Graph, ParamValue};
use easylabs_workbench::{
    AgentChange, AgentFileState, AgentProposal, AgentSender, AppSettings, SourceChange, SourceLine,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};

/// The button that opens the window, at the end of all settings.
pub const WAY_IN: &str = "Agents of this project…";
/// A control only the window has.
pub const LOOK_AGAIN: &str = "Look again";
/// The fold with what agents may see only if it is ticked.
pub const MORE: &str = "Allow logs and data entries too";

/// The graph "model" with one layer of width `dim`.
pub fn layer(dim: i64) -> Graph {
    let width = ParamValue::Int(dim);
    graph(
        "model",
        vec![node("lin_1", "std.linear", &[], &[("dim", width)])],
    )
}

/// The width of the layer of `graph`.
pub fn width(graph: &Graph) -> Option<ParamValue> {
    graph.nodes.first()?.params.get("dim").cloned()
}

/// A window on Design with a graph of width 4, read and written by the core.
pub fn window(test: &str, settings: impl FnOnce(&mut AppSettings) + 'static) -> Design {
    design(test, Setup::new(layer(4)).on_core().settings(settings))
}

/// The same with the project in a folder that is nowhere and has the same name on every
/// computer: for pictures, which show it. It is written with `/`, which every system reads as
/// the end of a folder name.
pub fn window_nowhere(test: &str, settings: impl FnOnce(&mut AppSettings) + 'static) -> Design {
    let setup = Setup::new(layer(4)).on_core().settings(settings);
    design(test, setup.folder("Q:/nowhere/demo"))
}

fn line(change: SourceChange, at: usize, text: &str) -> SourceLine {
    SourceLine {
        change,
        before: (change != SourceChange::Added).then_some(at),
        after: (change != SourceChange::Removed).then_some(at),
        text: text.to_owned(),
    }
}

/// The difference of the graph file between the width 4 and the width `dim`.
fn lines(dim: i64) -> Vec<SourceLine> {
    let same = |at, text| line(SourceChange::Same, at, text);
    vec![
        same(1, "{"),
        same(2, "  \"schema_version\": 1,"),
        same(3, "  \"name\": \"model\","),
        same(4, "  \"nodes\": ["),
        same(5, "    {"),
        same(6, "      \"id\": \"lin_1\","),
        same(7, "      \"block\": \"std.linear\","),
        same(8, "      \"params\": {"),
        line(SourceChange::Removed, 9, "        \"dim\": 4"),
        line(SourceChange::Added, 9, &format!("        \"dim\": {dim}")),
        same(10, "      }"),
        same(11, "    }"),
        same(12, "  ]"),
        same(13, "}"),
    ]
}

/// What an agent that calls itself `client` proposes as `id`: the width `dim`, with the words
/// `summary`.
pub fn proposal(id: &str, client: &str, dim: i64, summary: &str) -> AgentProposal {
    AgentProposal {
        id: id.to_owned(),
        sender: AgentSender::Agent {
            client: Some(client.to_owned()),
        },
        change: Ok(AgentChange {
            sha256: format!("sha-{id}"),
            made: "2026-12-20T10:00:00Z".to_owned(),
            summary: summary.to_owned(),
            file: MAIN.to_owned(),
            state: AgentFileState::AsRead,
            lines: lines(dim),
        }),
    }
}

/// Lets `proposal` wait, which puts a graph of width `dim` at its file.
#[track_caller]
pub fn propose(window: &Design, proposal: AgentProposal, dim: i64) {
    let graph = Some(layer(dim));
    assert!(
        window
            .core
            .add_agent_proposal(&window.folder, proposal, graph)
    );
}

/// Opens the window "Agents" from the settings, where all of them are shown. It takes their place.
#[track_caller]
pub fn open_agents(window: &mut Design) {
    window.press(Modifiers::CTRL, Key::Comma);
    // The settings remember that all of them are shown.
    if window.shown("Show all settings") {
        window.click(Role::Button, "Show all settings");
    }
    window.click(Role::Button, WAY_IN);
    assert!(
        window.shown(LOOK_AGAIN) && !window.shown(WAY_IN),
        "{:#?}",
        window.labels()
    );
}

/// Closes the window "Agents". Nothing is open over the work then.
#[track_caller]
pub fn close_agents(window: &mut Design) {
    window.press(Modifiers::NONE, Key::Escape);
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    let keyboard = window.harness.root().query_by(|node| node.is_focused());
    let keyboard = keyboard.map(|node| {
        let node = node.accesskit_node();
        (node.role(), node.label())
    });
    assert!(
        !window.shown(LOOK_AGAIN) && !window.shown(WAY_IN),
        "the keyboard is at {keyboard:?}: {:#?}",
        window.labels()
    );
}

/// Lets agents read the project, in the window.
#[track_caller]
pub fn let_in(window: &mut Design) {
    window.click(Role::Button, "Let agents read this project");
    assert!(window.shown("Agents may read this project."));
}

/// Whether the button `label` is greyed out.
pub fn is_disabled(window: &Design, label: &str) -> bool {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    window
        .harness
        .get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}
