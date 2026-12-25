//! Where a graph stands in the window when it opens and after "Show the whole graph", from left
//! to right and from top to bottom: all of it where it can be read that way, else its
//! beginning. A view the person moved to is kept; a graph nobody moved finds its place in every
//! window anew.

mod common;
mod design_support;

use common::WIDE;
use design_support::{Design, MAIN, Setup, design, graph, node, template};
use easylabs_egui_kit::testing::region_rect;
use easylabs_graph_model::{FlowDirection, GraphLayout, NodeGroup, SavedView};
use easylabs_gui::StoreCall;
use easylabs_i18n::Language;
use easylabs_ir::{Graph, NodeId, ParamValue};
use easylabs_workbench::{Arrangement, DEFAULT_QUIET_MS, GraphCheck, Navigation};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, vec2};
use egui_kittest::kittest::Queryable as _;
use std::sync::{Arc, Mutex};

/// The room left free around a graph in the canvas.
const MARGIN: f32 = 32.0;

/// How wide a node is drawn in its real size, in either direction.
const NODE_WIDTH: f32 = 160.0;

const FLOWS: [FlowDirection; 2] = [FlowDirection::LeftToRight, FlowDirection::TopToBottom];

/// An input called `n_0` and `layers` layers behind it, called `n_1` and so on.
fn chain(layers: usize) -> Graph {
    let mut nodes = vec![node("n_0", "std.input", &[], &[])];
    for index in 1..=layers {
        let (id, before) = (format!("n_{index}"), format!("n_{}", index - 1));
        let width = [("dim", ParamValue::Int(4))];
        nodes.push(node(&id, "std.linear", &[("x", &before, "y")], &width));
    }
    graph("model", nodes)
}

/// How far the nodes of [`chain`] stand apart along `flow`, as the arrangement places them.
fn step(flow: FlowDirection) -> f32 {
    match flow {
        FlowDirection::LeftToRight => 240.0,
        FlowDirection::TopToBottom => 164.0,
    }
}

/// The nodes of [`chain`] one after the other along `flow`, without a saved view.
fn in_a_row(flow: FlowDirection, layers: usize) -> GraphLayout {
    let place = |index: usize| {
        let id = NodeId::new(format!("n_{index}"));
        (id, [index as f32 * step(flow), 0.0])
    };
    GraphLayout {
        flow,
        positions: (0..=layers).map(place).collect(),
        ..GraphLayout::empty()
    }
}

/// The canvas in the window.
fn canvas(design: &Design) -> Rect {
    let id = easylabs_graph_view::canvas_id("model").accesskit_id();
    design
        .harness
        .root()
        .query_by(|node| node.locate().0 == id)
        .expect("the canvas is shown")
        .rect()
}

/// Fails unless the first node stands at the beginning of the canvas, drawn `width` points
/// wide, and the last one, `last`, is out of sight.
#[track_caller]
fn begins(design: &Design, flow: FlowDirection, width: f32, last: &str) {
    let canvas = canvas(design);
    let first = design.place("n_0").expect("the first node is in sight");
    assert!(
        canvas.contains_rect(first),
        "{flow:?}: the first node at {first:?} in {canvas:?}"
    );
    let gap = match flow {
        FlowDirection::LeftToRight => first.min.x - canvas.min.x,
        FlowDirection::TopToBottom => first.min.y - canvas.min.y,
    };
    assert!(
        (gap - MARGIN).abs() < 1.0,
        "{flow:?}: the graph begins {gap} from the edge"
    );
    assert!(
        (first.width() - width).abs() < 1.0,
        "{flow:?}: the first node is {} wide",
        first.width()
    );
    let last = design.place(last);
    assert!(
        last.is_none_or(|last| !canvas.intersects(last)),
        "{flow:?}: the last node at {last:?} in {canvas:?}"
    );
}

#[test]
fn a_long_graph_opens_at_its_beginning_in_its_real_size() {
    for flow in FLOWS {
        let setup = Setup::new(chain(17)).layout(in_a_row(flow, 17));
        let design = design("design-view-long", setup);
        begins(&design, flow, NODE_WIDTH, "n_17");
    }
}

/// Beside the canvas stand other panes. A program that clicks for a person where a node is
/// said to be would put a block into the graph there.
#[test]
fn no_node_is_said_to_stand_outside_the_canvas() {
    for flow in FLOWS {
        let setup = Setup::new(chain(17)).layout(in_a_row(flow, 17));
        let design = design("design-view-places", setup);
        let canvas = canvas(&design);
        assert_eq!(design.place("n_17"), None, "{flow:?}");
        let places = (0..=17).filter_map(|index| design.place(&format!("n_{index}")));
        for at in places {
            assert!(canvas.contains_rect(at), "{flow:?}: {at:?} in {canvas:?}");
        }
    }
}

#[test]
fn a_short_graph_opens_as_a_whole() {
    for flow in FLOWS {
        let setup = Setup::new(chain(2)).layout(in_a_row(flow, 2));
        let design = design("design-view-short", setup);
        let canvas = canvas(&design);
        for id in ["n_0", "n_1", "n_2"] {
            let at = design.place(id).expect("the node is in sight");
            assert!(
                canvas.contains_rect(at),
                "{flow:?}: {id} at {at:?} in {canvas:?}"
            );
            // Small enough for all of it, and large enough to be read.
            let zoom = at.width() / NODE_WIDTH;
            assert!((0.69..=1.01).contains(&zoom), "{flow:?}: {id} at {zoom}");
        }
    }
}

/// The models people open first, in the window as it opens the first time: arranged by the
/// window, each is in sight as a whole and can be read. The one with four experts is larger; it
/// begins at its input.
#[test]
fn the_templates_open_as_a_whole_in_the_first_window() {
    let whole = [
        "simple-sentences",
        "tiny-bytes",
        "tiny-mlp",
        "tiny-transformer",
        "signal-classifier",
        "char-lm",
    ];
    for language in [Language::En, Language::De] {
        let open = |name: &str| {
            let (graph, blocks) = template(name, language);
            let setup = Setup::new(graph)
                .blocks(blocks)
                .size(vec2(1280.0, 800.0))
                .settings(move |all| {
                    all.language = Some(language);
                    all.workspace.navigation = Navigation::default();
                });
            design("design-view-template", setup)
        };
        for name in whole {
            let design = open(name);
            let canvas = canvas(&design);
            for node in &design.graph().nodes {
                let id = node.id.as_str();
                let at = design.place(id);
                let at = at.unwrap_or_else(|| panic!("{name}: {id} is out of sight"));
                assert!(
                    canvas.contains_rect(at) && at.width() >= 0.69 * NODE_WIDTH,
                    "{language:?} {name}: {id} at {at:?} in {canvas:?}"
                );
            }
        }
        let design = open("moe-experts");
        let (canvas, first) = (canvas(&design), design.place("ids"));
        let first = first.expect("the input is in sight");
        assert!(
            canvas.contains_rect(first) && first.width() >= 0.99 * NODE_WIDTH,
            "{language:?}: the input at {first:?} in {canvas:?}"
        );
    }
}

#[test]
fn fit_to_window_shows_all_of_a_graph_or_else_its_beginning() {
    for flow in FLOWS {
        let setup = Setup::new(chain(5)).layout(in_a_row(flow, 5));
        let mut whole = design("design-view-fit", setup);
        whole.click(Role::Button, "Show the whole graph");
        let canvas = canvas(&whole);
        for index in 0..=5 {
            let at = whole
                .place(&format!("n_{index}"))
                .expect("the node is in sight");
            assert!(
                canvas.contains_rect(at),
                "{flow:?}: n_{index} at {at:?} in {canvas:?}"
            );
        }

        // Too long for the smallest zoom, a quarter of the real size.
        let setup = Setup::new(chain(40)).layout(in_a_row(flow, 40));
        let mut long = design("design-view-fit-long", setup);
        long.click(Role::Button, "Show the whole graph");
        begins(&long, flow, 0.25 * NODE_WIDTH, "n_40");
    }
}

/// New blocks go behind the one that was put in or clicked last. Another one that stands there
/// already is not covered, and where the canvas ends, the view goes along.
#[test]
fn every_new_block_is_in_sight_and_covers_no_other() {
    for flow in FLOWS {
        let layout = GraphLayout {
            flow,
            ..GraphLayout::empty()
        };
        let setup = Setup::new(graph("model", Vec::new())).layout(layout);
        let mut design = design("design-view-insert", setup);
        let insert = |design: &mut Design| {
            design.click(Role::Button, "Insert Linear");
            let nodes = design.graph().nodes;
            let id = nodes.last().expect("a block was put in").id.to_string();
            let (canvas, at) = (canvas(design), design.place(&id));
            let at = at.expect("the new node is in sight");
            assert!(
                canvas.shrink(MARGIN - 1.0).contains_rect(at),
                "{flow:?}: {id} at {at:?} in {canvas:?}"
            );
            id
        };
        let (first, second) = (insert(&mut design), insert(&mut design));
        design.click_node(&first);
        let third = insert(&mut design);
        let [second, third] = [second, third].map(|id| design.place(&id).expect("in sight"));
        assert!(
            !second.intersects(third),
            "{flow:?}: {second:?} and {third:?}"
        );
        for _ in 0..5 {
            insert(&mut design);
        }
    }
}

/// While a graph is changed, checked and saved, the toolbar says something shorter or longer,
/// and its main button offers another step. The canvas below it stays where it is, however wide
/// the window. What the last check found stays too, until a check takes longer than a moment.
#[test]
fn the_canvas_stays_in_its_place_while_a_graph_is_changed_checked_and_saved() {
    for language in [Language::En, Language::De] {
        let hold = Arc::new(Mutex::new(()));
        let held = Arc::clone(&hold);
        let setup = Setup::new(chain(1))
            .settings(move |all| all.language = Some(language))
            .core(move |core| {
                core.check_rule(move |_| {
                    drop(held.lock().unwrap());
                    GraphCheck::default()
                })
            });
        let mut design = design("design-view-still", setup);
        let texts = design.harness.state().texts();
        let [found, checking] = ["no_output", "checking"].map(|state| {
            let key = format!("design.status.{state}");
            texts.text(&key)
        });
        design.quiet_moment_passes();
        for width in (1000_u16..=1720).step_by(80) {
            design.harness.set_size(vec2(f32::from(width), 800.0));
            design.idle();
            let before = canvas(&design).top();
            let still = |design: &Design, what: &str| {
                let now = canvas(design).top();
                assert!(
                    (now - before).abs() < 0.5,
                    "{language:?} {width}: from {before} to {now} once it is {what}"
                );
            };
            design.click_node("n_1");
            design.focus_canvas("model");
            design.press(Modifiers::NONE, Key::Delete);
            assert!(design.shown(&found), "{:#?}", design.labels());
            still(&design, "changed");

            let closed = hold.lock().unwrap();
            design.clock.advance(DEFAULT_QUIET_MS);
            design.steps(2);
            assert!(design.shown(&found), "{:#?}", design.labels());
            assert!(!design.shown(&checking), "{:#?}", design.labels());
            design.clock.advance(1_000);
            design.wait_for("the check runs", |design| design.shown(&checking));
            still(&design, "being checked");
            drop(closed);
            design.idle();
            still(&design, "checked");

            design.press(Modifiers::CTRL, Key::S);
            assert!(!design.unsaved());
            still(&design, "saved");
            design.press(Modifiers::CTRL, Key::Z);
            design.quiet_moment_passes();
        }
    }
}

/// People look for the main button at the right end of the tools. In the window as it opens it
/// stands there in one row with them; a narrower window takes a second row, and the button stays
/// at the right.
#[test]
fn the_main_button_stands_at_the_right_end_of_the_tools() {
    for language in [Language::En, Language::De] {
        for width in [1280.0, 1040.0] {
            let setup = Setup::new(chain(1))
                .size(vec2(width, 800.0))
                .settings(move |all| {
                    all.language = Some(language);
                    all.workspace.navigation = Navigation::default();
                });
            let mut design = design("design-view-toolbar", setup);
            design.quiet_moment_passes();
            let texts = design.harness.state().texts();
            let button = |key: &str| {
                let label = texts.text(key);
                let found = design
                    .harness
                    .get_by_role_and_label(Role::Button, label.as_str());
                found.rect()
            };
            let tool = button("design.toolbar.fit");
            let main = button("design.toolbar.connect_output");
            let gap = canvas(&design).right() - main.right();
            assert!(
                (0.0..=12.0).contains(&gap),
                "{language:?} {width}: the button ends {gap} from the right edge"
            );
            let below = main.center().y - tool.center().y;
            assert!(
                width < 1280.0 || below.abs() < 2.0,
                "{language:?} {width}: the button stands {below} below the tools"
            );
        }
    }
}

#[test]
fn a_saved_view_comes_back_with_its_middle_in_the_middle_of_the_canvas() {
    for (flow, half) in [
        (FlowDirection::LeftToRight, [80.0, 28.0]),
        (FlowDirection::TopToBottom, [42.0, 80.0]),
    ] {
        let mut layout = in_a_row(flow, 17);
        // The middle of the node `n_8`.
        let center = [8.0 * step(flow) + half[0], half[1]];
        layout.view = Some(SavedView { center, zoom: 0.5 });
        let design = design("design-view-saved", Setup::new(chain(17)).layout(layout));
        let (canvas, at) = (canvas(&design), design.place("n_8"));
        let at = at.expect("the node is in sight");
        assert!(
            at.center().distance(canvas.center()) < 8.0,
            "{flow:?}: the node at {at:?} in {canvas:?}"
        );
        assert!(
            (at.width() - 0.5 * NODE_WIDTH).abs() < 8.0,
            "{flow:?}: the node at {at:?}"
        );
    }
}

/// Nobody asked for the place a graph is given when it opens. It is not written into the file
/// beside it: in a window of another size it would show the middle of the graph and neither its
/// beginning nor its end.
#[test]
fn only_a_view_the_person_moved_to_is_saved_with_the_graph() {
    let setup = Setup::new(chain(17)).layout(in_a_row(FlowDirection::LeftToRight, 17));
    let mut design = design("design-view-kept", setup);
    let saved = |design: &mut Design| {
        design.click_node("n_1");
        design.focus_canvas("model");
        design.press(Modifiers::CTRL, Key::ArrowDown);
        design.press(Modifiers::CTRL, Key::S);
        assert!(!design.unsaved(), "{:#?}", design.labels());
        let stored = design.store.stored(&design.folder, MAIN).expect("saved");
        stored.layout.expect("the places are saved as well").view
    };
    assert_eq!(saved(&mut design), None, "nobody moved the view");
    design.press(Modifiers::COMMAND, Key::Minus);
    let view = saved(&mut design).expect("the view was zoomed");
    assert!(view.zoom < 1.0, "{view:?}");
}

/// The room for the graph changes with the window and with the panes beside it. A graph nobody
/// moved takes the room there is; a view the person moved to is theirs and keeps its size.
#[test]
fn a_graph_nobody_moved_stands_in_the_middle_of_every_window() {
    for flow in FLOWS {
        let setup = Setup::new(chain(2)).layout(in_a_row(flow, 2));
        let mut design = design("design-view-sizes", setup);
        // The first node, and the output of the model behind the last one.
        let ends =
            |design: &Design| ["n_0", "Model"].map(|id| design.place(id).expect("it is in sight"));
        let opened = ends(&design);
        for size in [vec2(1720.0, 1000.0), vec2(1480.0, 760.0), WIDE] {
            design.harness.set_size(size);
            design.idle();
            let (canvas, [first, last]) = (canvas(&design), ends(&design));
            let all = first.union(last);
            assert!(canvas.contains_rect(all), "{flow:?} {size:?}: {all:?}");
            assert!(
                all.center().distance(canvas.center()) < 1.0,
                "{flow:?} {size:?}: {all:?} in {canvas:?}"
            );
        }
        let [first, last] = ends(&design);
        assert!(
            first.min.distance(opened[0].min) < 1.0,
            "{flow:?}: {first:?}"
        );
        assert!(last.min.distance(opened[1].min) < 1.0, "{flow:?}: {last:?}");

        design.focus_canvas("model");
        design.press(Modifiers::COMMAND, Key::Minus);
        let small = ends(&design)[0].width();
        design.harness.set_size(vec2(1720.0, 1000.0));
        design.idle();
        let kept = ends(&design)[0].width();
        assert!((kept - small).abs() < 1.0, "{flow:?}: {small}, then {kept}");
    }
}

/// The file beside a graph can be older than the graph: a view that shows none of its blocks would
/// open on an empty canvas.
#[test]
fn a_saved_view_that_shows_nothing_of_the_graph_is_passed_over() {
    for flow in FLOWS {
        let mut layout = in_a_row(flow, 2);
        layout.view = Some(SavedView {
            center: [9_000.0, 9_000.0],
            zoom: 1.0,
        });
        let design = design("design-view-nothing", Setup::new(chain(2)).layout(layout));
        let canvas = canvas(&design);
        for id in ["n_0", "n_1", "n_2"] {
            let at = design.place(id).expect("the node is in sight");
            assert!(canvas.contains_rect(at), "{flow:?}: {id} at {at:?}");
        }
    }
}

/// A new arrangement puts every node somewhere else. Whoever stood at the end of a long row sees
/// the graph after it, and not the empty place where its end was.
#[test]
fn an_arranged_graph_is_in_sight() {
    let across = FlowDirection::LeftToRight;
    for tool in ["Arrange", "Top to bottom"] {
        let mut layout = in_a_row(across, 40);
        // The middle of the last node.
        let center = [40.0 * step(across) + 80.0, 28.0];
        layout.view = Some(SavedView { center, zoom: 1.0 });
        let setup = Setup::new(chain(40)).layout(layout);
        let mut design = design("design-view-arranged", setup);
        assert_eq!(design.place("n_0"), None, "the end of the row is in sight");
        design.click(Role::Button, "More tools");
        design.click(Role::Button, tool);
        let (canvas, first) = (canvas(&design), design.place("n_0"));
        let first = first.unwrap_or_else(|| panic!("{tool}: the graph is out of sight"));
        assert!(
            canvas.contains_rect(first),
            "{tool}: the first node at {first:?} in {canvas:?}"
        );
    }
}

/// The arrows mean what is seen: also from top to bottom, where the graph of the model lies on
/// its side.
#[test]
fn a_node_moves_the_way_the_arrow_points() {
    for flow in FLOWS {
        let setup = Setup::new(chain(2)).layout(in_a_row(flow, 2));
        let mut design = design("design-view-arrows", setup);
        design.click_node("n_1");
        design.focus_canvas("model");
        for (key, way) in [
            (Key::ArrowRight, vec2(1.0, 0.0)),
            (Key::ArrowDown, vec2(0.0, 1.0)),
        ] {
            let before = design.place("n_1").expect("in sight");
            design.press(Modifiers::CTRL, key);
            let moved = design.place("n_1").expect("in sight").min - before.min;
            let along = moved.dot(way);
            assert!(
                along > 1.0 && (moved - along * way).length() < 1.0,
                "{flow:?}: {key:?} moved the node by {moved:?}"
            );
        }
    }
}

/// A collapsed group in focus is one thing for the keys of the window, too: Delete takes all
/// of it, never only the hidden node the focus rests on.
#[test]
fn delete_on_a_collapsed_group_takes_the_whole_group() {
    let flow = FlowDirection::LeftToRight;
    let members = [NodeId::new("n_1"), NodeId::new("n_2")];
    let mut group = NodeGroup::new("block", "Projection", members);
    group.collapsed = true;
    let layout = GraphLayout {
        groups: vec![group],
        ..in_a_row(flow, 2)
    };
    let mut design = design("design-view-collapsed", Setup::new(chain(2)).layout(layout));
    // The keyboard comes to the first node and goes on to the box.
    design.focus_canvas("model");
    for _ in 0..3 {
        design.press(Modifiers::NONE, Key::ArrowLeft);
    }
    design.press(Modifiers::NONE, Key::ArrowRight);
    design.press(Modifiers::NONE, Key::Delete);
    let left: Vec<String> = design
        .graph()
        .nodes
        .iter()
        .map(|node| node.id.to_string())
        .collect();
    assert_eq!(left, ["n_0"]);
}

/// The same keys mean two things: on the canvas they zoom the graph, everywhere else they make
/// the whole window larger, as the settings then say.
#[test]
fn the_zoom_keys_zoom_the_graph_on_the_canvas_and_the_window_elsewhere() {
    let flow = FlowDirection::LeftToRight;
    let mut design = design(
        "design-view-zoom-keys",
        Setup::new(chain(1)).layout(in_a_row(flow, 1)),
    );
    let size = |design: &Design| design.harness.state().settings().appearance.scale_percent;
    // The node in the middle stays whole in sight.
    let before = design.place("n_1").expect("the node is in sight").width();

    design.focus_canvas("model");
    design.press(Modifiers::COMMAND, Key::Plus);
    let after = design.place("n_1").expect("the node is in sight").width();
    assert!(
        after > before * 1.2,
        "the graph is zoomed: {before}, {after}"
    );
    assert_eq!(size(&design), 100, "the window keeps its size");

    let view = design.harness.get_by_role_and_label(Role::Button, "View");
    view.focus();
    design.harness.run();
    design.press(Modifiers::COMMAND, Key::Plus);
    assert_eq!(size(&design), 125, "the window is larger");
}

/// The view is found before anybody sees the canvas: a graph that stood somewhere else in its
/// first picture would jump when it opens. Where the buttons of the free arrangement leave no room
/// for the bar of a task, the reading has a row of its own, which goes as the graph comes: the canvas
/// is higher then.
#[test]
fn a_graph_stands_where_it_stays_in_its_first_picture() {
    let windows = [(WIDE, 100), (vec2(480.0, 900.0), 200)];
    for (flow, (size, percent)) in FLOWS
        .into_iter()
        .flat_map(|flow| windows.map(|w| (flow, w)))
    {
        let setup = Setup::new(chain(3)).layout(in_a_row(flow, 3)).size(size);
        let mut setup = setup.settings(move |all| {
            all.appearance.text_size_percent = percent;
            if percent > 100 {
                all.workspace.arrangement = Arrangement::Expert;
            }
        });
        setup.hold_load = true;
        let case = format!("{flow:?} at {percent} %");
        let mut design = design("design-view-first", setup);
        design.harness.key_press_modifiers(Modifiers::CTRL, Key::O);
        // Its blocks are known by then: they decide how large the nodes are.
        design.wait_for("the project is open and only its graph is read", |design| {
            design.harness.state().state().project.is_some()
                && design.store.calls(StoreCall::Load) == 1
                && design.harness.state().running_tasks() == ["task.design_load"]
        });
        design
            .harness
            .key_press_modifiers(Modifiers::CTRL, Key::Num2);
        design.steps(3);
        assert_eq!(design.place("n_0"), None, "{case}: it is still read");
        let height = |design: &Design| {
            let bar = region_rect(&design.harness, "Status bar");
            bar.expect("the status bar is there").height()
        };
        let while_reading = height(&design);
        design.store.release(StoreCall::Load);
        design.wait_for("the graph is on the canvas", |design| {
            design.place("n_0").is_some()
        });
        let place = |design: &Design| design.place("n_0").expect("it is on the canvas");
        let first = place(&design);
        design.idle();
        let now = place(&design);
        let moved = (now.min - first.min)
            .length()
            .max((now.max - first.max).length());
        assert!(moved < 0.5, "{case}: from {first:?} to {now:?}");
        let had_a_row = height(&design) < while_reading - 1.0;
        assert_eq!(had_a_row, percent > 100, "{case}");
    }
}
