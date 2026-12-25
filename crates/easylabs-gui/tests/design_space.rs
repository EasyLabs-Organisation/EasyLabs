//! The view of the graph in space in the area Design: the flat view stays the default, the
//! switch shows the same graph in space, the chosen block is the one of the inspector, the
//! view and its angles are kept with the settings (never in the project), and the view
//! changes nothing of the graph.

mod common;
mod design_support;

use design_support::{Design, Setup, design, graph, node};
use easylabs_egui_kit::testing::{assert_idle, assert_named};
use easylabs_gui::StoreCall;
use easylabs_i18n::Language;
use easylabs_ir::ParamValue;
use easylabs_workbench::{AppSettings, DesignView, ThemeChoice, ViewMemory};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

fn chain() -> easylabs_ir::Graph {
    graph(
        "model",
        vec![
            node("input_1", "std.input", &[], &[]),
            node(
                "lin_1",
                "std.linear",
                &[("x", "input_1", "y")],
                &[("dim", ParamValue::Int(16))],
            ),
            node(
                "lin_2",
                "std.linear",
                &[("x", "lin_1", "y")],
                &[("dim", ParamValue::Int(2))],
            ),
        ],
    )
}

/// The settings say the area shows the view in space, turned `yaw` and tilted `pitch`.
fn in_space(yaw: i16, pitch: i16) -> impl FnOnce(&mut AppSettings) + 'static {
    move |settings: &mut AppSettings| {
        settings.views = ViewMemory {
            design_view: DesignView::Space,
            space_yaw_degrees: yaw,
            space_pitch_degrees: pitch,
        };
    }
}

fn space_shown(design: &Design, name: &str) -> bool {
    design
        .harness
        .query_by_role_and_label(Role::Group, name)
        .is_some()
}

/// Gives the view in space of the graph `name` the keyboard focus.
fn focus_space(design: &mut Design, name: &str) {
    let id = easylabs_graph_view::space_id(name).accesskit_id();
    design
        .harness
        .root()
        .query_by(|node| node.locate().0 == id)
        .expect("the view in space is shown")
        .focus();
    design.harness.run();
}

#[test]
fn the_flat_view_is_the_default_and_the_switch_shows_the_graph_in_space() {
    let mut design = design("design-space-switch", Setup::new(chain()));
    assert!(
        !space_shown(&design, "3D view of model"),
        "the flat view first"
    );
    assert_eq!(
        design.harness.state().settings().views.design_view,
        DesignView::Flat
    );
    let flat = design
        .harness
        .get_by_role_and_label(Role::Button, "2D view: edit the graph");
    assert_eq!(flat.accesskit_node().toggled(), Some(Toggled::True));

    design.click(Role::Button, "3D view: look at the graph in space");
    assert!(
        space_shown(&design, "3D view of model"),
        "{:#?}",
        design.labels()
    );
    let space = design
        .harness
        .get_by_role_and_label(Role::Button, "3D view: look at the graph in space");
    assert_eq!(space.accesskit_node().toggled(), Some(Toggled::True));
    assert_eq!(
        design.harness.state().settings().views.design_view,
        DesignView::Space
    );
    assert_named(&design.harness);
    assert_idle(&mut design.harness);

    let flat = design
        .harness
        .get_by_role_and_label(Role::Button, "2D view: edit the graph");
    assert_eq!(flat.accesskit_node().toggled(), Some(Toggled::False));

    design.click(Role::Button, "2D view: edit the graph");
    assert!(!space_shown(&design, "3D view of model"));
    assert_eq!(
        design.harness.state().settings().views.design_view,
        DesignView::Flat
    );
}

#[test]
fn the_view_and_its_angles_come_from_the_settings_and_go_back_there_not_into_the_project() {
    let mut design = design(
        "design-space-settings",
        Setup::new(chain()).settings(in_space(10, 45)),
    );
    let view = design
        .harness
        .get_by_role_and_label(Role::Group, "3D view of model");
    let description = view
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    assert!(
        description.contains("turned 10°, tilted 45°"),
        "{description}"
    );
    let before = design.graph();
    let saves = design.store.calls(StoreCall::Save);
    focus_space(&mut design, "model");
    design.press(Modifiers::NONE, Key::ArrowRight);
    design.press(Modifiers::NONE, Key::ArrowDown);
    let views = design.harness.state().settings().views;
    assert_eq!(
        (
            views.design_view,
            views.space_yaw_degrees,
            views.space_pitch_degrees
        ),
        (DesignView::Space, 25, 35)
    );
    assert_eq!(
        design.graph(),
        before,
        "turning changes nothing of the graph"
    );
    assert_eq!(
        design.store.calls(StoreCall::Save),
        saves,
        "nothing goes to the project"
    );
    assert!(!design.unsaved());
}

#[test]
fn the_block_chosen_in_space_is_the_one_the_inspector_shows() {
    let mut design = design(
        "design-space-inspector",
        Setup::new(chain()).settings(in_space(-35, 30)),
    );
    assert!(
        design
            .harness
            .query_by_role_and_label(Role::TextInput, "dim")
            .is_none(),
        "nothing chosen yet"
    );
    focus_space(&mut design, "model");
    design.press(Modifiers::NONE, Key::N);
    design.press(Modifiers::NONE, Key::N);
    assert!(
        design.shown_containing("lin_1"),
        "the second block in the order of the flow: {:#?}",
        design.labels()
    );
    assert!(
        design
            .harness
            .query_by_role_and_label(Role::TextInput, "dim")
            .is_some(),
        "the inspector shows the parameters of lin_1: {:#?}",
        design.labels()
    );
    // Back in the flat view the same block is selected.
    design.click(Role::Button, "2D view: edit the graph");
    assert!(
        design
            .harness
            .query_by_role_and_label(Role::TextInput, "dim")
            .is_some()
    );
}

/// A block put into the graph while the view in space is shown is seen there, and the keyboard goes
/// on in that view: the flat canvas is not on screen.
#[test]
fn a_block_put_into_the_graph_gives_the_view_in_space_the_keyboard() {
    let setup = Setup::new(chain()).settings(in_space(-35, 30));
    let mut design = design("design-space-keyboard", setup);
    design.press(Modifiers::CTRL, Key::K);
    design
        .harness
        .get_all_by_role(Role::TextInput)
        .find(|field| field.is_focused())
        .expect("the search has the keyboard")
        .type_text("Add a block: Linear");
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    assert_eq!(design.graph().nodes.len(), 4, "{:#?}", design.labels());
    let focused = design.harness.ctx.memory(|memory| memory.focused());
    assert_eq!(focused, Some(easylabs_graph_view::space_id("model")));
}

#[test]
fn nothing_done_in_the_view_in_space_changes_the_graph() {
    let mut design = design(
        "design-space-unchanged",
        Setup::new(chain()).settings(in_space(-35, 30)),
    );
    let before = design.graph();
    let saves = design.store.calls(StoreCall::Save);
    focus_space(&mut design, "model");
    design.press(Modifiers::NONE, Key::N);
    for key in [
        Key::Delete,
        Key::Backspace,
        Key::A,
        Key::Enter,
        Key::Escape,
        Key::Space,
        Key::Home,
        Key::C,
    ] {
        design.press(Modifiers::NONE, key);
    }
    for key in [Key::D, Key::X, Key::V, Key::G] {
        design.press(Modifiers::CTRL, key);
    }
    assert_eq!(design.graph(), before);
    assert_eq!(design.store.calls(StoreCall::Save), saves);
    assert!(!design.unsaved());
}

/// A folder that is nowhere, the same on every computer, so that the pictures are too. It is
/// written with `/`, which every system reads as the end of a folder name.
const NOWHERE: &str = "Q:/nowhere/demo";

#[test]
fn a_picture_of_the_area_with_the_view_in_space() {
    let look = |settings: &mut AppSettings| {
        settings.appearance.theme = ThemeChoice::Dark;
        settings.language = Some(Language::De);
        in_space(-35, 30)(settings);
    };
    let mut design = design(
        "design-space-picture",
        Setup::new(chain()).folder(NOWHERE).settings(look),
    );
    design.press(Modifiers::NONE, Key::F7);
    focus_space(&mut design, "model");
    design.press(Modifiers::NONE, Key::N);
    design.press(Modifiers::NONE, Key::N);
    design.harness.remove_cursor();
    design.harness.run();
    let mut results = egui_kittest::SnapshotResults::new();
    common::pictures::compare(&mut results, &mut design.harness, "design_space_dark_de");
}
