//! The graph files of a project in the area Design, read and saved through the core as the
//! program does it: what was moved and changed is there again when the project is opened
//! again, nothing another program wrote is replaced without the answer of the user, a file
//! with the places of the nodes that cannot be used or written is said, and no graph with
//! unsaved changes is left without a question.

mod common;
mod design_support;

use common::{create_project_in, open_project, scratch_folder, settle};
use design_support::{Design, MAIN, Setup, design, graph, node};
use easylabs_api::Source;
use easylabs_gui::{AreaContext, AreaView, DesignEvent, ShellRequest, StoreCall};
use easylabs_ir::{BlockId, Graph, NodeId, ParamValue};
use easylabs_workbench::{
    ActionId, Area, Arrangement, Core as _, CoreFailure, CoreMethod, Dialog, PaneKind, ProjectInfo,
    TaskContext,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::kittest::Queryable as _;
use std::path::PathBuf;
use std::time::Duration;

const WIDE_GRAPH: &str = "graphs/wide.json";
const LIST: &str = "Graphs of the project";

/// A graph called `name` with one layer of width `dim`.
fn layer(name: &str, dim: i64) -> Graph {
    graph(
        name,
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(dim))],
        )],
    )
}

/// The project with the graph "main" of one layer, on the core.
fn on_core() -> Setup {
    Setup::new(layer("model", 4)).on_core()
}

/// The same with a second graph, "wide".
fn two_graphs() -> Setup {
    on_core().core(|core| core.graph(WIDE_GRAPH, layer("broad", 64)))
}

/// The open project.
fn info(design: &Design) -> ProjectInfo {
    let state = design.harness.state().state();
    state.project.as_ref().expect("a project").info.clone()
}

/// The graph the file `path` of the project in the folder of the test holds.
fn on_disk(design: &Design, path: &str) -> Option<Graph> {
    let project = design.core.open_project(&design.folder).unwrap();
    design.core.load_graph(&project, path).ok()
}

/// The path of the open graph, as the window knows it.
fn path(design: &Design) -> Option<String> {
    let state = design.harness.state().state();
    state.project.as_ref().and_then(|open| open.graph.clone())
}

/// The value of `dim` of the node `lin_1` of `graph`.
fn dim(graph: &Graph) -> Option<&ParamValue> {
    let node = graph.nodes.iter().find(|n| n.id.as_str() == "lin_1")?;
    node.params.get("dim")
}

/// Moves the node `lin_1` of the graph called `name` one step to the right.
fn move_node(design: &mut Design, name: &str) {
    design.click_node("lin_1");
    design.focus_canvas(name);
    design.press(Modifiers::CTRL, Key::ArrowRight);
}

/// Takes `old` out of the field "dim" of the node `lin_1` and types `new`.
fn set_dim(design: &mut Design, old: &str, new: &str) {
    design.click_node("lin_1");
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "dim")
        .focus();
    design.harness.run();
    design.press(Modifiers::NONE, Key::End);
    erase(design, old);
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "dim")
        .type_text(new);
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
}

/// Takes `typed` back, the last that stands in the field with the focus.
fn erase(design: &mut Design, typed: &str) {
    for _ in typed.chars() {
        design.press(Modifiers::NONE, Key::Backspace);
    }
}

/// Chooses `entry` in the list of the graphs.
#[track_caller]
fn choose(design: &mut Design, entry: &str) {
    design.click(Role::ComboBox, LIST);
    design.click(Role::Button, entry);
    // The area goes to the graph in the frame after the choice.
    design.steps(2);
    design.idle();
}

/// Types the name `text` into the question for one.
fn type_name(design: &mut Design, text: &str) {
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Name of the graph")
        .type_text(text);
    design.harness.run();
}

#[track_caller]
fn assert_shown(design: &Design, part: &str) {
    assert!(
        design.shown_containing(part),
        "{part}: {:#?}",
        design.labels()
    );
}

fn asked_to_close(design: &mut Design) {
    design
        .harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    design.steps(3);
    assert!(asking(design), "closing asks first");
}

/// Whether the question about unsaved changes of the window is on screen.
fn asking(design: &Design) -> bool {
    let state = design.harness.state().state();
    state.dialogs.contains(&Dialog::UnsavedChanges)
}

fn closes(design: &Design) -> bool {
    design
        .harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(&ViewportCommand::Close))
}

/// A view in the place of the area Data, from which the project is closed or another one
/// opened.
struct Doors {
    other: PathBuf,
}

const CLOSE: &str = "Close this project";
const OTHER: &str = "Open the other project";

impl AreaView for Doors {
    fn area(&self) -> Area {
        Area::Data
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button(CLOSE).clicked() {
            ctx.request(ShellRequest::Run(ActionId::CloseProject));
        }
        if ui.button(OTHER).clicked() {
            ctx.request(ShellRequest::OpenProjectAt(self.other.clone()));
        }
    }
}

/// Goes to the view with the doors and clicks `door`.
fn through(design: &mut Design, door: &str) {
    design.press(Modifiers::CTRL, Key::Num3);
    design
        .harness
        .get_all_by_role_and_label(Role::Button, door)
        .next()
        .expect("the door")
        .click();
    design.steps(3);
}

/// Goes back to Design and waits for its graph.
fn back_to_design(design: &mut Design) {
    design
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num2);
    let signals = design.signals.clone();
    settle(&mut design.harness, "the graph opens", move |app| {
        easylabs_learn::AppState::current_graph(&signals.facts()).is_some() && !app.is_busy()
    });
}

#[test]
fn a_moved_node_and_a_changed_value_are_there_when_the_project_is_opened_again() {
    let other = scratch_folder("design-files-again-other");
    let mut design = design("design-files-again", on_core().other_view(Doors { other }));
    assert!(design.core.layout(&design.folder, MAIN).is_none());
    move_node(&mut design, "model");
    set_dim(&mut design, "4", "16");
    assert_eq!(dim(&design.graph()), Some(&ParamValue::Int(16)));
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved(), "saved: {:#?}", design.labels());
    let mine = design.graph();
    let layout = design.core.layout(&design.folder, MAIN).expect("saved");
    let place = layout.positions[&NodeId::new("lin_1")];
    assert_eq!(on_disk(&design, MAIN), Some(mine.clone()));

    through(&mut design, CLOSE);
    design.idle();
    assert!(design.harness.state().state().project.is_none());
    open_project(&mut design.harness);
    back_to_design(&mut design);
    assert_eq!(design.graph(), mine);
    assert!(!design.unsaved());
    // Another change is saved with the places as they were: the window had read them.
    set_dim(&mut design, "16", "8");
    design.press(Modifiers::CTRL, Key::S);
    assert_eq!(
        on_disk(&design, MAIN).as_ref().and_then(dim),
        Some(&ParamValue::Int(8))
    );
    let again = design.core.layout(&design.folder, MAIN).expect("saved");
    assert_eq!(again.positions[&NodeId::new("lin_1")], place);
}

/// Moving the view is no change that has to be saved, so nobody is asked about it. It is not lost
/// all the same.
#[test]
fn a_view_the_person_moved_to_is_there_again_without_saving() {
    let other = scratch_folder("design-files-view-other");
    let mut design = design("design-files-view", on_core().other_view(Doors { other }));
    let opened = design.place("lin_1").expect("in sight");
    design.focus_canvas("model");
    design.press(Modifiers::COMMAND, Key::Minus);
    let left = design.place("lin_1").expect("in sight");
    assert!(left.width() < opened.width(), "{opened:?}, then {left:?}");
    assert!(!design.unsaved());

    through(&mut design, CLOSE);
    design.idle();
    assert!(design.harness.state().state().project.is_none());
    open_project(&mut design.harness);
    back_to_design(&mut design);
    design.idle();
    let again = design.place("lin_1").expect("in sight");
    assert!(
        again.min.distance(left.min) < 1.0 && again.max.distance(left.max) < 1.0,
        "{left:?}, then {again:?}"
    );
}

#[test]
fn undo_after_saving_is_unsaved_and_redo_is_saved_again() {
    let mut design = design("design-files-undo", on_core());
    move_node(&mut design, "model");
    assert!(design.unsaved(), "a moved node is a change");
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved());
    design.focus_canvas("model");
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.unsaved(), "the file holds the moved node");
    design.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert!(!design.unsaved(), "back at what the file holds");
}

#[test]
fn a_save_that_follows_another_at_once_is_no_change_from_outside() {
    let setup = on_core().core(|core| core.delay(Duration::from_millis(60)));
    let mut design = design("design-files-two-saves", setup);
    for _ in 0..2 {
        design
            .harness
            .get_by_role_and_label(Role::Button, "Insert Linear")
            .click();
        design.steps(2);
        design.harness.key_press_modifiers(Modifiers::CTRL, Key::S);
        design.steps(1);
    }
    design.idle();
    assert_eq!(design.core.calls(CoreMethod::SaveGraphWithLayout), 2);
    assert!(!design.unsaved(), "{:#?}", design.labels());
    assert_eq!(on_disk(&design, MAIN), Some(design.graph()));
    assert_eq!(design.graph().nodes.len(), 3);
}

/// A window whose save was refused because another program changed the file: the graph of
/// the window, and that of the other program.
fn refused(test: &str) -> (Design, Graph, Graph) {
    let mut design = design(test, on_core());
    design.click(Role::Button, "Insert Linear");
    let theirs = layer("theirs", 99);
    assert!(
        design
            .core
            .change_from_outside(&design.folder, MAIN, theirs.clone())
    );
    design.press(Modifiers::CTRL, Key::S);
    assert_eq!(on_disk(&design, MAIN), Some(theirs.clone()), "untouched");
    assert!(design.unsaved(), "nothing of it is saved");
    assert_shown(&design, "Another program changed the graph main");
    let mine = design.graph();
    (design, mine, theirs)
}

#[test]
fn a_file_changed_from_outside_is_read_again_when_the_user_says_so() {
    let (mut design, _, theirs) = refused("design-files-reload");
    design.click(
        Role::Button,
        "Discard my changes and load the changed graph",
    );
    design.steps(2);
    design.idle();
    assert_eq!(design.graph(), theirs);
    assert!(!design.unsaved());
    assert!(!design.shown_containing("Another program changed the graph"));
    // From here on the window builds on theirs.
    design.click(Role::Button, "Insert Linear");
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved());
    assert_eq!(on_disk(&design, MAIN), Some(design.graph()));
}

#[test]
fn a_file_changed_from_outside_is_replaced_only_when_the_user_says_so() {
    let (mut design, mine, theirs) = refused("design-files-replace");
    // Saving again is no answer, and neither is taking back what was changed.
    design.press(Modifiers::CTRL, Key::S);
    assert_eq!(on_disk(&design, MAIN), Some(theirs.clone()));
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.unsaved(), "the file holds another graph");
    design.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    design.click(Role::Button, "Replace the file with my graph");
    assert_eq!(on_disk(&design, MAIN), Some(mine));
    assert!(!design.unsaved());
    assert!(!design.shown_containing("Another program changed the graph"));
}

#[test]
fn a_graph_goes_under_another_name_when_its_file_was_changed_from_outside() {
    let (mut design, mine, theirs) = refused("design-files-save-as");
    design.click(Role::Button, "Save under another name…");
    // Giving up the name leads back to the question, which is still open.
    design.click(Role::Button, "Cancel");
    assert_shown(&design, "Another program changed the graph main");
    design.click(Role::Button, "Save under another name…");
    type_name(&mut design, "mine");
    design.click(Role::Button, "Save under this name");
    assert_eq!(on_disk(&design, "graphs/mine.json"), Some(mine));
    assert_eq!(on_disk(&design, MAIN), Some(theirs));
    assert_eq!(path(&design).as_deref(), Some("graphs/mine.json"));
    assert!(!design.unsaved());
    assert_eq!(info(&design).graphs, [MAIN, "graphs/mine.json"]);
}

#[test]
fn places_that_cannot_be_read_are_said_and_the_file_is_kept_at_the_next_save() {
    let other = scratch_folder("design-files-unusable-other");
    let setup = on_core().other_view(Doors { other });
    let mut design = design("design-files-unusable", setup);
    through(&mut design, CLOSE);
    design.idle();
    let damaged = CoreFailure::other("EL-TEST-004", "half a file");
    assert!(design.core.set_layout(&design.folder, MAIN, Err(damaged)));
    open_project(&mut design.harness);
    back_to_design(&mut design);
    assert_eq!(design.graph().nodes.len(), 1, "the graph opens anyway");
    assert_shown(&design, "The places of the blocks could not be read");
    design.click(Role::Button, "Insert Linear");
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved());
    assert_shown(&design, "graphs/main.layout.json.old-1");
    assert!(!design.shown_containing("The places of the blocks could not be read"));
    assert!(design.core.layout(&design.folder, MAIN).is_some());
}

#[test]
fn places_that_cannot_be_written_leave_the_graph_unsaved_and_the_window_open() {
    let mut design = design("design-files-half", on_core());
    design.click(Role::Button, "Insert Linear");
    let full = CoreFailure::other("EL-TEST-005", "The disk is full.");
    design.core.set_layout_save_failure(Some(full));
    design.events();
    design.press(Modifiers::CTRL, Key::S);
    assert_eq!(on_disk(&design, MAIN), Some(design.graph()));
    let saved = DesignEvent::GraphSaved {
        path: MAIN.to_owned(),
    };
    assert!(design.events().contains(&saved), "the graph itself is");
    assert!(design.unsaved(), "the places are not");
    assert_shown(
        &design,
        "The graph is saved, but not where its blocks stand",
    );
    // Neither does undo lead back to what the file holds.
    design.press(Modifiers::CTRL, Key::Z);
    assert!(design.unsaved());
    design.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);

    asked_to_close(&mut design);
    design
        .harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    for _ in 0..40 {
        design.steps(1);
        assert!(!closes(&design), "the places would be lost");
        std::thread::sleep(Duration::from_millis(5));
    }
    design.idle();
    assert!(design.unsaved());

    design.core.set_layout_save_failure(None);
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved(), "{:#?}", design.labels());
    assert!(!design.shown_containing("but not where its blocks stand"));
    assert!(design.core.layout(&design.folder, MAIN).is_some());
}

#[test]
fn another_graph_is_made_saved_and_chosen_in_the_list() {
    let mut design = design("design-files-new", two_graphs());
    assert_eq!(path(&design).as_deref(), Some(MAIN), "the main one first");
    choose(&mut design, "New graph…");
    type_name(&mut design, "WIDE");
    assert_shown(&design, "The project has a graph of this name already.");
    erase(&mut design, "WIDE");
    type_name(&mut design, "third");
    design.click(Role::Button, "Make the graph");
    design.steps(2);
    design.idle();
    assert_eq!(path(&design).as_deref(), Some("graphs/third.json"));
    assert!(design.graph().nodes.is_empty());
    assert!(design.unsaved(), "it is on no disk yet");
    assert_eq!(on_disk(&design, "graphs/third.json"), None);
    design.press(Modifiers::CTRL, Key::S);
    assert!(!design.unsaved());
    let graphs = [MAIN, "graphs/third.json", WIDE_GRAPH];
    assert_eq!(info(&design).graphs, graphs);
    choose(&mut design, "wide");
    assert_eq!(path(&design).as_deref(), Some(WIDE_GRAPH));
    assert_eq!(design.graph(), layer("broad", 64));
    choose(&mut design, "third");
    assert_eq!(path(&design).as_deref(), Some("graphs/third.json"));
}

/// With one graph there is nothing to choose, and its list takes no room beside the tools. What
/// stands below the graphs in the list is in the menu of the rarer tools until a second graph
/// brings the list.
#[test]
fn the_list_of_the_graphs_comes_with_the_second_graph() {
    let listed = |design: &Design| {
        let list = design.harness.query_by_role_and_label(Role::ComboBox, LIST);
        list.is_some()
    };
    let mut design = design("design-files-one", on_core());
    assert!(!listed(&design), "{:#?}", design.labels());
    design.click(Role::Button, "More tools");
    design.click(Role::Button, "Save under another name…");
    type_name(&mut design, "copy");
    design.click(Role::Button, "Save under this name");
    assert_eq!(path(&design).as_deref(), Some("graphs/copy.json"));
    assert!(listed(&design), "{:#?}", design.labels());
    choose(&mut design, "main");
    assert_eq!(path(&design).as_deref(), Some(MAIN));

    // Experts see at any time which graph is open.
    let expert = self::design(
        "design-files-one-expert",
        on_core().settings(|all| all.workspace.arrangement = Arrangement::Expert),
    );
    assert!(listed(&expert), "{:#?}", expert.labels());
}

#[test]
fn the_head_of_the_graph_says_that_something_is_not_saved_and_names_no_file() {
    const UNSAVED: &str = "Unsaved changes";
    let mut design = design("design-files-unsaved-head", on_core());
    assert!(!design.shown(UNSAVED), "{:#?}", design.labels());
    design.click(Role::Button, "Insert Linear");
    assert!(design.unsaved());
    assert!(design.shown(UNSAVED), "{:#?}", design.labels());

    design.press(Modifiers::CTRL, Key::S);
    design.steps(2);
    design.idle();
    assert!(!design.unsaved());
    assert!(!design.shown(UNSAVED), "{:#?}", design.labels());
}

#[test]
fn a_new_graph_begins_in_the_menu_of_the_rarer_tools() {
    let mut design = design("design-files-first-new", on_core());
    design.click(Role::Button, "More tools");
    design.click(Role::Button, "New graph…");
    type_name(&mut design, "second");
    design.click(Role::Button, "Make the graph");
    design.steps(2);
    design.idle();
    assert_eq!(path(&design).as_deref(), Some("graphs/second.json"));
    assert!(design.graph().nodes.is_empty());
}

#[test]
fn a_graph_with_unsaved_changes_is_left_only_after_the_answer() {
    let mut design = design("design-files-leave", two_graphs());
    design.click(Role::Button, "Insert Linear");
    let mine = design.graph();
    choose(&mut design, "wide");
    assert_shown(&design, "main has unsaved changes");
    assert_eq!(path(&design).as_deref(), Some(MAIN), "still here");
    design.click(Role::Button, "Stay here");
    assert_eq!(design.graph(), mine);
    assert!(design.unsaved());

    choose(&mut design, "wide");
    design.click(Role::Button, "Save and go on");
    design.steps(2);
    design.idle();
    assert_eq!(path(&design).as_deref(), Some(WIDE_GRAPH));
    assert_eq!(on_disk(&design, MAIN), Some(mine));

    design.click(Role::Button, "Insert Linear");
    choose(&mut design, "main");
    design.click(Role::Button, "Discard the changes");
    design.steps(2);
    design.idle();
    assert_eq!(path(&design).as_deref(), Some(MAIN));
    assert_eq!(on_disk(&design, WIDE_GRAPH), Some(layer("broad", 64)));
}

#[test]
fn a_save_that_is_refused_keeps_the_graph_that_was_to_be_left() {
    let mut design = design("design-files-leave-refused", two_graphs());
    design.click(Role::Button, "Insert Linear");
    let mine = design.graph();
    let theirs = layer("theirs", 99);
    assert!(
        design
            .core
            .change_from_outside(&design.folder, MAIN, theirs.clone())
    );
    choose(&mut design, "wide");
    design.click(Role::Button, "Save and go on");
    design.steps(2);
    design.idle();
    assert_eq!(path(&design).as_deref(), Some(MAIN));
    assert_eq!(design.graph(), mine);
    assert_eq!(on_disk(&design, MAIN), Some(theirs));
    assert_shown(&design, "Another program changed the graph main");
}

#[test]
fn closing_the_window_asks_and_saves_through_the_core() {
    let mut design = design("design-files-close", on_core());
    move_node(&mut design, "model");
    asked_to_close(&mut design);
    design
        .harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    design.wait_for("the window closes once the graph is saved", closes);
    assert!(design.core.layout(&design.folder, MAIN).is_some());
}

#[test]
fn another_project_takes_the_place_only_after_the_answer() {
    let other = scratch_folder("design-files-switch-other");
    let doors = Doors {
        other: other.clone(),
    };
    let mut design = design("design-files-switch", on_core().other_view(doors));
    create_project_in(&design.core, &other);
    design.click(Role::Button, "Insert Linear");
    let mine = design.graph();
    through(&mut design, OTHER);
    design.wait_for("the question about the changes", asking);
    assert_eq!(info(&design).folder, design.folder, "still the first one");
    design
        .harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    design.wait_for("the other project opens", |design| {
        let state = design.harness.state().state();
        let open = state.project.as_ref();
        open.is_some_and(|open| open.info.folder == other)
    });
    assert_eq!(on_disk(&design, MAIN), Some(mine));
    back_to_design(&mut design);
    assert_eq!(design.graph(), layer("model", 4), "the graph of the other");
    assert!(!design.unsaved());
}

#[test]
fn a_variant_is_made_and_discarded_through_the_core() {
    let mut own = design_support::linear_block();
    own.spec.id = BlockId::new("my.linear");
    own.spec.source = Source::Formula("x * 2".to_owned());
    own.file = Some(PathBuf::from("blocks/my.linear.formula"));
    let mut graph = layer("model", 4);
    graph.nodes[0].block = own.spec.id.clone();
    let setup = Setup::new(graph).on_core().core(|core| core.block(own));
    let mut design = design("design-files-variant", setup);
    let variant = BlockId::new("my.linear_variant_1");
    let known = |design: &Design| {
        let task = TaskContext::detached();
        let blocks = design.core.blocks(&info(design), &task).unwrap();
        blocks.iter().any(|block| block.spec.id == variant)
    };
    design.click_node("lin_1");
    design.click(Role::Button, "Source, formula");
    design.click(Role::Button, "Make a variant");
    assert!(known(&design));
    assert_shown(&design, "The variant my.linear_variant_1 is ready.");
    design.click(Role::Button, "Discard the variant");
    assert!(known(&design), "it is asked about first");
    assert_shown(&design, "Really discard the variant my.linear_variant_1?");
    assert!(
        !design.shown_containing("Use it at this place in the graph?"),
        "one question at a time: {:#?}",
        design.labels()
    );
    let answer = |label: &str| {
        let button = design.harness.get_by_role_and_label(Role::Button, label);
        (button.rect(), button.is_focused())
    };
    let ((keep, focused), (discard, _)) = (answer("Keep it"), answer("Discard it"));
    assert!(focused, "the safe answer has the keyboard");
    assert!(
        keep.left() < discard.left() || keep.bottom() <= discard.top(),
        "and comes first: {keep:?} and {discard:?}"
    );
    design.click(Role::Button, "Keep it");
    assert!(known(&design));
    let harness = &design.harness;
    let asks = harness.get_by_role_and_label(Role::Button, "Discard the variant");
    assert!(asks.is_focused(), "the keyboard is back where it came from");
    design.click(Role::Button, "Discard the variant");
    design.click(Role::Button, "Discard it");
    assert!(!known(&design));
    assert!(!design.shown_containing("The variant my.linear_variant_1 is ready."));

    // One that is made and used is known to the window at once.
    design.click(Role::Button, "Make a variant");
    design.click(Role::Button, "Use the variant");
    assert_eq!(design.graph().nodes[0].block, variant);
    assert!(!design.shown_containing("Unknown block"));
}

/// A variant keeps the title of the block it was made from. The list of blocks names both by
/// their ids as well, so that nobody puts the wrong one into the graph; a built-in block with that
/// title says what it is for and needs no id.
#[test]
fn blocks_of_the_project_with_one_title_say_their_ids_in_the_list() {
    let own = |id: &str| {
        let mut own = design_support::linear_block();
        own.spec.id = BlockId::new(id);
        own.spec.source = Source::Formula("x * 2".to_owned());
        own.file = Some(PathBuf::from(format!("blocks/{id}.formula")));
        own
    };
    let ids = ["my.linear", "my.linear_variant_1"];
    let [first, second] = ids.map(own);
    let setup = Setup::new(layer("model", 4))
        .on_core()
        .core(|core| core.block(first).block(second));
    let mut design = design("design-files-one-title", setup);
    assert!(design.shown("Insert Linear"), "{:#?}", design.labels());
    for id in ids {
        let row = format!("Insert Linear ({id})");
        assert!(design.shown(&row), "{:#?}", design.labels());
    }
    design.click(Role::Button, "Insert Linear (my.linear_variant_1)");
    let variant = BlockId::new("my.linear_variant_1");
    let added = design.graph().nodes.iter().any(|n| n.block == variant);
    assert!(added, "{:#?}", design.graph());
}

/// The variant is offered to the node it was made for, also when another one was chosen while
/// it was being made: there it would take the place of a block it has nothing to do with.
#[test]
fn a_variant_is_offered_to_the_node_it_was_made_for() {
    let mut own = design_support::linear_block();
    own.spec.id = BlockId::new("my.linear");
    own.spec.source = Source::Formula("x * 2".to_owned());
    own.file = Some(PathBuf::from("blocks/my.linear.formula"));
    let width = [("dim", ParamValue::Int(4))];
    let nodes = vec![
        node("first", "my.linear", &[], &width),
        node("second", "std.linear", &[], &width),
    ];
    let setup = Setup::new(graph("model", nodes)).core(|core| core.block(own));
    let mut design = design("design-files-variant-node", setup);
    design.click_node("first");
    design.click(Role::Button, "Source, formula");
    let make = "Make a variant";
    design
        .harness
        .get_by_role_and_label(Role::Button, make)
        .scroll_to_me();
    design.harness.run();
    design.store.hold(StoreCall::CreateVariant);
    design
        .harness
        .get_by_role_and_label(Role::Button, make)
        .click();
    design.wait_for("the variant is being made", |design| {
        design.store.held(StoreCall::CreateVariant) == 1
    });
    design.click_node_now("second");
    design.steps(3);
    design.store.release(StoreCall::CreateVariant);
    design.idle();
    let ready = "The variant my.linear_variant_1 is ready.";
    assert!(!design.shown_containing(ready), "{:#?}", design.labels());
    design.click_node("first");
    assert_shown(&design, ready);
}

/// A block that is compiled into EasyLabs has no source to read or to copy: the inspector has
/// no such part, and nothing in it offers a copy.
#[test]
fn no_variant_is_offered_for_a_built_in_block() {
    let mut design = design("design-files-built-in", on_core());
    design.click_node("lin_1");
    assert_shown(&design, "GETS DATA FROM");
    assert!(!design.shown_containing("Source, "));
    assert!(!design.shown("Make a variant"));
}
