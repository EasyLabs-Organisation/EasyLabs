//! Groups of nodes on the canvas: made, nested, collapsed, expanded, moved with their
//! nodes and dissolved, with the keyboard and the pointer, for screen readers, and every
//! step undone and redone through the history of the area.

mod common;

use common::{App, drag, harness, id};
use easylabs_graph_model::{Edit, Focus, NodeGroup};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// Gives the canvas the keyboard focus, with the editor's focus on `node`.
fn focus(harness: &mut Harness<'_, App>, node: &str) {
    let canvas = harness.state().last().id;
    harness
        .ctx
        .memory_mut(|memory| memory.request_focus(canvas));
    harness.run();
    harness.state_mut().state.focus = Focus::Node(id(node));
    harness.run();
}

fn press(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
}

fn ctrl_shift() -> Modifiers {
    Modifiers::COMMAND | Modifiers::SHIFT
}

/// The sample with `linear_1` and `relu_1` in the group `block`.
fn grouped(collapsed: bool) -> App {
    let mut app = App::new();
    let mut group = NodeGroup::new("block", "Projection", [id("linear_1"), id("relu_1")]);
    group.collapsed = collapsed;
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    app.doc.apply(&edit).expect("the group fits");
    app
}

/// Whether an element of `role` with `name` is in the tree.
fn element(harness: &Harness<'_, App>, name: &str, role: Role) -> bool {
    harness
        .query_all_by_label(name)
        .any(|found| found.accesskit_node().role() == role)
}

#[test]
fn ctrl_g_groups_the_selection_and_ctrl_z_takes_it_back() {
    let mut harness = harness(App::new());
    focus(&mut harness, "linear_1");
    harness
        .state_mut()
        .state
        .selection
        .set([id("linear_1"), id("relu_1")]);
    press(&mut harness, Modifiers::COMMAND, Key::G);
    let app = harness.state();
    let group = app.doc.groups().first().expect("a group was made").clone();
    assert_eq!(group.title, "Group 1");
    assert!(group.members.contains(&id("linear_1")) && group.members.contains(&id("relu_1")));
    assert_eq!(app.history.undo_len(), 1, "grouping is one step");
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph_view.group.made")
    );
    assert!(
        app.last().group_rect(&group.id).is_some(),
        "the frame is drawn"
    );
    assert!(element(&harness, "Group 1, 2 blocks", Role::Group));

    press(&mut harness, Modifiers::COMMAND, Key::Z);
    assert!(harness.state().doc.groups().is_empty(), "undone");
    press(&mut harness, Modifiers::COMMAND, Key::Y);
    assert_eq!(harness.state().doc.groups().len(), 1, "redone");
}

#[test]
fn a_group_inside_a_group_is_nested_in_the_tree() {
    let mut harness = harness(grouped(false));
    focus(&mut harness, "relu_1");
    press(&mut harness, Modifiers::COMMAND, Key::G);
    let app = harness.state();
    let inner = app
        .doc
        .group_of(&id("relu_1"))
        .expect("relu_1 is in the new group")
        .clone();
    assert_eq!(inner.parent.as_deref(), Some("block"));
    let outer = harness
        .query_all_by_label("Projection, 2 blocks")
        .find(|found| found.accesskit_node().role() == Role::Group)
        .expect("the outer group is in the tree");
    let nested = outer
        .children()
        .any(|child| child.accesskit_node().label().as_deref() == Some("Group 2, 1 block"));
    assert!(nested, "the inner group is a child of the outer one");
    let outer_rect = app.last().group_rect("block").expect("drawn");
    let inner_rect = app.last().group_rect(&inner.id).expect("drawn");
    assert!(outer_rect.contains_rect(inner_rect));
}

#[test]
fn ctrl_e_collapses_and_expands_the_group_of_the_focus() {
    let mut harness = harness(grouped(false));
    focus(&mut harness, "relu_1");
    press(&mut harness, Modifiers::COMMAND, Key::E);
    assert!(harness.state().doc.group("block").expect("there").collapsed);
    assert!(element(
        &harness,
        "Projection, collapsed, 2 blocks",
        Role::Group
    ));
    assert!(
        !element(&harness, "relu_1 \u{2013} ReLU", Role::Group),
        "hidden nodes are not in the tree"
    );
    let canvas = harness.get_by_label("Model graph \u{201c}sample\u{201d}");
    let box_id = harness
        .query_all_by_label("Projection, collapsed, 2 blocks")
        .find(|found| found.accesskit_node().role() == Role::Group)
        .expect("in the tree")
        .accesskit_node()
        .id();
    let active = canvas
        .accesskit_node()
        .active_descendant()
        .expect("the canvas names the element in focus")
        .id();
    assert_eq!(
        active, box_id,
        "the box stands for its hidden node in focus"
    );

    press(&mut harness, Modifiers::COMMAND, Key::E);
    assert!(!harness.state().doc.group("block").expect("there").collapsed);
    assert_eq!(harness.state().history.undo_len(), 2);
}

#[test]
fn a_click_of_assistive_technology_opens_a_collapsed_group() {
    let mut harness = harness(grouped(true));
    let name = "Projection, collapsed, 2 blocks";
    harness
        .get_by_role_and_label(Role::Group, name)
        .click_accesskit();
    harness.run();
    let app = harness.state();
    assert!(!app.doc.group("block").expect("there").collapsed);
    assert_eq!(app.history.undo_len(), 1, "one step of the history");
}

#[test]
fn ctrl_arrow_moves_a_collapsed_group_with_its_nodes() {
    let mut harness = harness(grouped(true));
    focus(&mut harness, "relu_1");
    let before = [
        harness
            .state()
            .doc
            .position(&id("linear_1"))
            .expect("placed"),
        harness.state().doc.position(&id("relu_1")).expect("placed"),
    ];
    press(&mut harness, Modifiers::COMMAND, Key::ArrowRight);
    let app = harness.state();
    let step = app.config.grid_step;
    for (node, was) in ["linear_1", "relu_1"].iter().zip(before) {
        let now = app.doc.position(&id(node)).expect("placed");
        assert!(
            (now.x - was.x - step).abs() < 0.01,
            "{node}: {was:?} -> {now:?}"
        );
        assert!((now.y - was.y).abs() < 0.01);
    }
    assert_eq!(app.history.undo_len(), 1);
}

#[test]
fn ctrl_shift_g_dissolves_the_group_of_the_focus() {
    let mut harness = harness(grouped(false));
    focus(&mut harness, "linear_1");
    press(&mut harness, ctrl_shift(), Key::G);
    let app = harness.state();
    assert!(app.doc.groups().is_empty());
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph_view.group.dissolved")
    );
    assert_eq!(app.history.undo_len(), 1);
}

#[test]
fn group_keys_without_a_group_say_so() {
    let mut harness = harness(App::new());
    focus(&mut harness, "linear_1");
    press(&mut harness, Modifiers::COMMAND, Key::E);
    press(&mut harness, ctrl_shift(), Key::G);
    let app = harness.state();
    let said = app
        .announced()
        .iter()
        .filter(|key| *key == "graph_view.group.none")
        .count();
    assert_eq!(said, 2);
    assert_eq!(app.doc.revision(), 0);
}

#[test]
fn dragging_the_title_band_moves_an_open_group_with_its_nodes() {
    let mut harness = harness(grouped(false));
    let frame = harness
        .state()
        .last()
        .group_rect("block")
        .expect("the frame is drawn");
    let band = frame.left_top() + Vec2::new(frame.width() / 2.0, 6.0);
    let before = harness.state().doc.position(&id("relu_1")).expect("placed");
    drag(&mut harness, band, band + Vec2::new(30.0, 40.0), 3);
    let app = harness.state();
    let now = app.doc.position(&id("relu_1")).expect("placed");
    assert!((now.x - before.x - 30.0).abs() < 0.01 && (now.y - before.y - 40.0).abs() < 0.01);
    assert_eq!(app.history.undo_len(), 1, "one step for the group");
    assert!(app.doc.position(&id("embedding_1")).is_some());
}

#[test]
fn ctrl_x_cuts_the_selection_as_one_step() {
    let mut harness = harness(App::new());
    focus(&mut harness, "relu_1");
    harness.state_mut().state.selection.set([id("relu_1")]);
    harness.input_mut().events.push(egui::Event::Cut);
    harness.run();
    let app = harness.state();
    assert!(!app.doc.contains(&id("relu_1")), "cut removes the node");
    assert_eq!(app.history.undo_len(), 1);
    let copied = app.requests().iter().any(|request| {
        matches!(request, easylabs_graph_model::CanvasRequest::CopyText(text) if text.contains("relu_1"))
    });
    assert!(copied, "{:?}", app.requests());
}

/// A collapsed group in focus is one thing: Delete, Ctrl+X, Ctrl+C and Ctrl+D take all
/// its nodes, never only the hidden one the focus rests on.
#[test]
fn commands_on_a_collapsed_group_take_the_whole_group() {
    let mut harness = harness(grouped(true));
    focus(&mut harness, "linear_1");
    press(&mut harness, Modifiers::NONE, Key::Delete);
    let app = harness.state();
    assert!(!app.doc.contains(&id("linear_1")), "linear_1 is deleted");
    assert!(
        !app.doc.contains(&id("relu_1")),
        "relu_1 is deleted with it"
    );
    assert_eq!(app.history.undo_len(), 1, "one step");

    let mut harness = harness_for_copy();
    harness.input_mut().events.push(egui::Event::Copy);
    harness.run();
    let copied = harness
        .state()
        .requests()
        .into_iter()
        .find_map(|request| match request {
            easylabs_graph_model::CanvasRequest::CopyText(text) => Some(text),
            _ => None,
        });
    let copied = copied.expect("the group was copied");
    assert!(
        copied.contains("linear_1") && copied.contains("relu_1"),
        "{copied}"
    );
}

/// All its nodes are also those of the groups inside it, although those boxes are not drawn:
/// a part of them left behind would be a loss nobody sees until the group is opened.
#[test]
fn commands_on_a_collapsed_group_take_the_groups_inside_it() {
    let nested = || {
        let mut app = App::new();
        let mut outer = NodeGroup::new("outer", "Encoder", [id("relu_1")]);
        outer.collapsed = true;
        let mut inner = NodeGroup::new("inner", "Projection", [id("linear_1")]);
        inner.parent = Some("outer".to_owned());
        let edit = Edit::SetGroups {
            before: Vec::new(),
            after: vec![outer, inner],
        };
        app.doc.apply(&edit).expect("the groups fit");
        app
    };
    // Wherever in the box the focus rests.
    for focused in ["relu_1", "linear_1"] {
        let mut harness = harness(nested());
        focus(&mut harness, focused);
        press(&mut harness, Modifiers::NONE, Key::Delete);
        let app = harness.state();
        assert!(!app.doc.contains(&id("relu_1")), "focus on {focused}");
        assert!(!app.doc.contains(&id("linear_1")), "focus on {focused}");
        assert!(app.doc.groups().is_empty(), "nothing is left of the groups");
        assert_eq!(app.history.undo_len(), 1, "one step");
    }
}

/// Ctrl+G takes it whole, too: it lies in the new group as it was, with all its nodes. The
/// hidden node the focus rests on is not taken out of it where nobody sees that.
#[test]
fn ctrl_g_on_a_collapsed_group_puts_the_whole_group_into_the_new_one() {
    let mut harness = harness(grouped(true));
    focus(&mut harness, "relu_1");
    press(&mut harness, Modifiers::COMMAND, Key::G);
    let app = harness.state();
    let block = app.doc.group("block").expect("the group is still there");
    assert!(block.collapsed, "it stays closed");
    assert_eq!(block.members.len(), 2, "it keeps its nodes");
    let around = block.parent.as_deref().expect("it lies in the new group");
    let title = app.doc.group(around).map(|group| group.title.as_str());
    assert_eq!(title, Some("Group 2"));
    assert_eq!(app.doc.group_nodes(around), app.doc.group_nodes("block"));
    assert_eq!(app.history.undo_len(), 1, "one step");
}

fn harness_for_copy() -> Harness<'static, App> {
    let mut harness = harness(grouped(true));
    focus(&mut harness, "relu_1");
    harness
}

/// Rename and the inspector work on one node; on a collapsed group they say to open it
/// first instead of acting on a node that cannot be seen.
#[test]
fn rename_on_a_collapsed_group_says_to_open_it_first() {
    let mut harness = harness(grouped(true));
    focus(&mut harness, "linear_1");
    press(&mut harness, Modifiers::NONE, Key::F2);
    press(&mut harness, Modifiers::COMMAND, Key::I);
    let app = harness.state();
    assert!(app.requests().is_empty(), "{:?}", app.requests());
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph_view.group.open_first"),
        "{:?}",
        app.announced()
    );
}
