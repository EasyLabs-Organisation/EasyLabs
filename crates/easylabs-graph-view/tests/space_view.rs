//! The view in space as a person uses it: by keyboard and pointer, with a screen reader,
//! with large graphs; it changes only camera, selection and focus, never the document.

mod common;
mod space_support;

use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::theme_of;
use easylabs_graph_model::space::{
    BOX_LIMIT, OrbitCamera, PITCH_STEP_DEGREES, YAW_STEP_DEGREES, ZOOM_MAX, ZOOM_STEP,
};
use easylabs_graph_model::testing::GraphShape;
use easylabs_graph_model::{Focus, GraphDoc, GraphLayout, PortCatalog};
use easylabs_graph_view::{SPACE_LOCALE_DE, SPACE_LOCALE_EN, space_id};
use easylabs_ir::{Graph, Language, NodeId};
use easylabs_theme::{Role as ColorRole, Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{Color32, Key, Modifiers, PointerButton, Pos2, Rect, ScrollArea, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use space_support::{SpaceApp, space_harness};
use std::collections::{BTreeMap, BTreeSet};

fn focus_view(harness: &mut Harness<'_, SpaceApp>) {
    let id = harness.state().last().id;
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.run();
    assert!(
        harness.state().last().focused,
        "the view has the keyboard focus"
    );
}

fn press(harness: &mut Harness<'_, SpaceApp>, key: Key) {
    harness.key_press(key);
    harness.run();
}

fn click(harness: &mut Harness<'_, SpaceApp>, at: Pos2, button: PointerButton) {
    harness.hover_at(at);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    harness.run();
}

fn drag(harness: &mut Harness<'_, SpaceApp>, from: Pos2, to: Pos2, button: PointerButton) {
    harness.hover_at(from);
    harness.event(egui::Event::PointerButton {
        pos: from,
        button,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.step();
    }
    harness.event(egui::Event::PointerButton {
        pos: to,
        button,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

/// Turns the wheel at `at` by `points`; less than nothing goes down.
fn wheel(harness: &mut Harness<'_, SpaceApp>, at: Pos2, points: f32) {
    harness.hover_at(at);
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

/// The small sample in a view `high` points high inside a scroll area, with room to scroll
/// to below it: a pane of a low window.
fn in_a_scroll_area(high: f32) -> Harness<'static, SpaceApp> {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [640.0, 460.0],
        SpaceApp::small(Language::En),
        move |ui, app: &mut SpaceApp| {
            ScrollArea::vertical().show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), high);
                ui.allocate_ui(size, |ui| app.show(ui));
                ui.add_space(600.0);
            });
        },
    );
    harness.run();
    harness
}

fn chosen(harness: &Harness<'_, SpaceApp>) -> Option<String> {
    harness
        .state()
        .state
        .focus
        .node()
        .map(|node| node.to_string())
}

#[test]
fn the_keyboard_turns_tilts_zooms_resets_and_chooses_blocks_in_the_order_of_the_flow() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::small(Language::En));
    focus_view(&mut harness);
    let start = harness.state().camera;

    press(&mut harness, Key::ArrowRight);
    let turned = harness.state().camera;
    assert!(
        (turned.yaw_degrees() - (start.yaw_degrees() + YAW_STEP_DEGREES)).abs() < 1e-3,
        "{turned:?}"
    );
    press(&mut harness, Key::ArrowLeft);
    press(&mut harness, Key::ArrowLeft);
    assert!(
        (harness.state().camera.yaw_degrees() - (start.yaw_degrees() - YAW_STEP_DEGREES)).abs()
            < 1e-3
    );
    press(&mut harness, Key::ArrowUp);
    assert!(
        (harness.state().camera.pitch_degrees() - (start.pitch_degrees() + PITCH_STEP_DEGREES))
            .abs()
            < 1e-3
    );
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    assert!(
        (harness.state().camera.pitch_degrees() - (start.pitch_degrees() - PITCH_STEP_DEGREES))
            .abs()
            < 1e-3
    );
    let fitted = start.zoom();
    press(&mut harness, Key::Plus);
    assert!((harness.state().camera.zoom() - fitted * ZOOM_STEP).abs() < 1e-4);
    press(&mut harness, Key::Minus);
    press(&mut harness, Key::Minus);
    assert!((harness.state().camera.zoom() - fitted / ZOOM_STEP).abs() < 1e-4);
    assert!(
        harness.state().last().focused,
        "the arrows stay with the view"
    );
    press(&mut harness, Key::Home);
    assert_eq!(
        harness.state().camera,
        start,
        "Home turns, tilts and fits as at the start"
    );
    assert_eq!(
        (start.yaw_degrees(), start.pitch_degrees()),
        (
            OrbitCamera::default().yaw_degrees(),
            OrbitCamera::default().pitch_degrees()
        )
    );

    // N and P walk through the blocks in the order of the flow, and wrap.
    let mut walked = Vec::new();
    for _ in 0..5 {
        press(&mut harness, Key::N);
        walked.push(chosen(&harness).expect("a block is chosen"));
    }
    assert_eq!(
        walked,
        [
            "input_ids_1",
            "relu_1",
            "embedding_1",
            "linear_1",
            "input_ids_1"
        ],
        "layer by layer, within a layer as on the flat canvas"
    );
    press(&mut harness, Key::P);
    assert_eq!(chosen(&harness).as_deref(), Some("linear_1"));
    press(&mut harness, Key::PageDown);
    assert_eq!(chosen(&harness).as_deref(), Some("input_ids_1"));
    press(&mut harness, Key::PageUp);
    assert_eq!(chosen(&harness).as_deref(), Some("linear_1"));
    // The selection is the one of the session, so the canvas and the inspector follow.
    let state = &harness.state().state;
    assert_eq!(state.focus, Focus::Node(NodeId::new("linear_1")));
    assert_eq!(
        state.selection.iter().cloned().collect::<Vec<_>>(),
        [NodeId::new("linear_1")]
    );
    // C brings the chosen block to the middle.
    press(&mut harness, Key::C);
    let middle = harness.state().last().scene.center();
    let at = harness.state().box_center("linear_1");
    assert!(
        (at - middle).length() < 40.0,
        "the chosen box stands near the middle: {at:?} vs {middle:?}"
    );
}

#[test]
fn every_choice_is_said_to_the_screen_reader_with_layer_place_and_size() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::small(Language::En));
    focus_view(&mut harness);
    press(&mut harness, Key::N);
    press(&mut harness, Key::N);
    press(&mut harness, Key::N);
    let said: Vec<String> = harness
        .state()
        .outputs
        .iter()
        .flat_map(|output| output.announcements.iter().cloned())
        .collect();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[0].starts_with("Input ids (input_ids_1), layer 1 of 3, place 1 of 2"),
        "{}",
        said[0]
    );
    assert!(
        said[0].contains("height from output out: batch × seq"),
        "{}",
        said[0]
    );
    assert!(
        said[0].contains("axes the data decides are not counted"),
        "{}",
        said[0]
    );
    assert!(
        said[1].contains("ReLU (relu_1)") && said[1].contains("size unknown"),
        "{}",
        said[1]
    );
    assert!(said[2].contains("layer 2 of 3"), "{}", said[2]);
    assert_eq!(
        easylabs_egui_kit::a11y::announcement(&harness.ctx).as_deref(),
        Some(said[2].as_str())
    );
}

#[test]
fn the_view_and_the_chosen_block_have_names_in_the_accessibility_tree() {
    let mut app = SpaceApp::small(Language::En);
    app.with_neighbours = true;
    let mut harness = space_harness(ThemeKind::Light, app);
    // Tab reaches the view after the button before it.
    press(&mut harness, Key::Tab);
    press(&mut harness, Key::Tab);
    assert!(
        harness.state().last().focused,
        "the view is a stop in the Tab order"
    );
    press(&mut harness, Key::N);
    press(&mut harness, Key::N);
    press(&mut harness, Key::N);
    assert_named(&harness);
    let view = harness.get_by_role_and_label(Role::Group, "3D view of sample");
    let description = view
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned();
    for part in [
        "4 blocks in 3 layers",
        "turned -35°, tilted 30°, zoom ",
        "order of the data flow",
        "Arrow keys turn and tilt",
    ] {
        assert!(
            description.contains(part),
            "{part} missing from {description}"
        );
    }
    let item = harness.get_by_role(Role::ListItem);
    let label = item.accesskit_node().label().unwrap_or_default().to_owned();
    assert!(
        label.starts_with("Embedding (embedding_1), layer 2 of 3"),
        "{label}"
    );
    assert_eq!(item.accesskit_node().is_selected(), Some(true));
    let bounds = item.rect();
    let drawn = harness
        .state()
        .last()
        .box_of(&NodeId::new("embedding_1"))
        .expect("drawn");
    assert!(
        (bounds.min - drawn.min).length() < 1.0 && (bounds.max - drawn.max).length() < 1.0,
        "{bounds:?} vs {drawn:?}"
    );
    // The chosen block is also written below the boxes, in words.
    let lines = &harness.state().last().lines;
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Embedding (embedding_1)")),
        "{lines:?}"
    );
    // Tab leaves the view for the button after it.
    press(&mut harness, Key::Tab);
    assert!(!harness.state().last().focused, "Tab leaves the view");
}

#[test]
fn the_pointer_turns_moves_zooms_and_chooses() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::small(Language::En));
    let scene = harness.state().last().scene;
    let start = harness.state().camera;
    drag(
        &mut harness,
        scene.center(),
        scene.center() + egui::vec2(50.0, 25.0),
        PointerButton::Primary,
    );
    let turned = harness.state().camera;
    assert!(
        turned.yaw_degrees() > start.yaw_degrees() + 5.0,
        "{turned:?}"
    );
    assert!(
        turned.pitch_degrees() > start.pitch_degrees() + 2.0,
        "{turned:?}"
    );
    drag(
        &mut harness,
        scene.center(),
        scene.center() + egui::vec2(-40.0, 10.0),
        PointerButton::Secondary,
    );
    assert_ne!(
        harness.state().camera.shift(),
        turned.shift(),
        "a secondary drag moves"
    );
    let before = harness.state().camera.zoom();
    wheel(&mut harness, scene.center(), 120.0);
    assert!(
        harness.state().camera.zoom() > before,
        "scrolling up zooms in"
    );

    harness.state_mut().camera = OrbitCamera::default();
    harness.run();
    let at = harness.state().box_center("linear_1");
    click(&mut harness, at, PointerButton::Primary);
    assert_eq!(chosen(&harness).as_deref(), Some("linear_1"));
    assert!(
        harness.state().last().focused,
        "a click gives the view the keyboard focus"
    );
    // A click beside every box chooses nothing.
    let corner = scene.left_bottom() + egui::vec2(4.0, -4.0);
    click(&mut harness, corner, PointerButton::Primary);
    assert_eq!(harness.state().state.focus, Focus::None);
    assert!(harness.state().state.selection.is_empty());
}

#[test]
fn the_wheel_over_the_boxes_scrolls_nothing_around_the_view() {
    let mut harness = in_a_scroll_area(320.0);
    let view = harness.state().last().rect;
    let scene = harness.state().last().scene;
    let zoom = harness.state().camera.zoom();
    wheel(&mut harness, scene.center(), -40.0);
    let app = harness.state();
    assert!(app.camera.zoom() < zoom, "scrolling down zooms out");
    assert_eq!(app.last().rect, view, "the view stays where it is");
    let zoom = app.camera.zoom();
    let beside = Pos2::new(view.center().x, view.max.y + 40.0);
    wheel(&mut harness, beside, -40.0);
    let app = harness.state();
    assert!(
        app.last().rect.min.y < view.min.y - 30.0,
        "beside the view the wheel scrolls what holds it: {:?}",
        app.last().rect
    );
    assert_eq!(app.camera.zoom(), zoom, "and leaves the camera alone");
}

#[test]
fn where_next_to_nothing_is_left_the_boxes_keep_a_least_height() {
    let harness = in_a_scroll_area(0.0);
    let last = harness.state().last();
    assert!(
        last.scene.height() >= 3.0 * 28.0 - 0.01,
        "room for three controls one above the other: {:?}",
        last.scene
    );
    assert!(
        last.rect.min.y < last.scene.min.y && last.scene.max.y < last.rect.max.y,
        "the lines of text keep their room above and below the boxes: {:?} in {:?}",
        last.scene,
        last.rect
    );
}

#[test]
fn the_view_never_changes_the_document() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::transformer(Language::De));
    let before = harness.state().doc.clone();
    let revision = before.revision();
    focus_view(&mut harness);
    let scene = harness.state().last().scene;
    for key in [
        Key::ArrowLeft,
        Key::ArrowUp,
        Key::Plus,
        Key::N,
        Key::N,
        Key::C,
        Key::Delete,
        Key::Backspace,
        Key::Enter,
        Key::Escape,
        Key::P,
        Key::Home,
    ] {
        press(&mut harness, key);
    }
    for modifiers in [Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT] {
        for key in [Key::Z, Key::Y, Key::G, Key::D, Key::X, Key::V, Key::A] {
            harness.key_press_modifiers(modifiers, key);
            harness.run();
        }
    }
    drag(
        &mut harness,
        scene.center(),
        scene.center() + egui::vec2(80.0, -30.0),
        PointerButton::Primary,
    );
    let at = harness.state().box_center("attn1");
    click(&mut harness, at, PointerButton::Primary);
    drag(
        &mut harness,
        at,
        at + egui::vec2(120.0, 60.0),
        PointerButton::Primary,
    );
    let doc = &harness.state().doc;
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.graph(), before.graph());
    assert_eq!(doc.layout(), before.layout());
}

/// Collects the texts `shape` draws, with their places, and the frames without a filling.
fn drawn(shape: &Shape, texts: &mut Vec<(String, Rect)>, frames: &mut Vec<Rect>) {
    match shape {
        Shape::Text(text) => {
            let place = Rect::from_min_size(text.pos, text.galley.size());
            texts.push((text.galley.text().to_owned(), place));
        }
        Shape::Rect(rect) if rect.fill == Color32::TRANSPARENT => {
            frames.push(rect.rect.expand(rect.stroke.width));
        }
        Shape::Vec(shapes) => {
            for inner in shapes {
                drawn(inner, texts, frames);
            }
        }
        _ => {}
    }
}

#[test]
fn the_ring_of_the_chosen_block_leaves_its_title_free() {
    let mut app = SpaceApp::transformer(Language::En);
    let node = NodeId::new("attn1");
    app.state.selection.set([node.clone()]);
    app.state.focus = Focus::Node(node.clone());
    let harness = space_harness(ThemeKind::Dark, app);
    let last = harness.state().last();
    let block = last.box_of(&node).expect("the box is drawn");
    let (mut texts, mut frames) = (Vec::new(), Vec::new());
    for clipped in &harness.output().shapes {
        drawn(&clipped.shape, &mut texts, &mut frames);
    }
    let ring = frames
        .iter()
        .filter(|frame| frame.contains_rect(block))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("the chosen block has a ring");
    let away = |place: &Rect| (place.center() - block.center_top()).length();
    let title = texts
        .iter()
        .filter(|(text, _)| text == "Attention")
        .map(|(_, place)| place)
        .min_by(|a, b| away(a).total_cmp(&away(b)))
        .expect("the chosen block shows its title");
    assert!(!ring.intersects(*title), "ring {ring:?}, title {title:?}");
    assert!(title.bottom() < block.top(), "the title stands above");
}

#[test]
fn a_frame_without_input_asks_for_no_further_frame() {
    // Nothing turns on its own, with motion reduced (as the test theme has it) or not.
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::transformer(Language::En));
    focus_view(&mut harness);
    press(&mut harness, Key::N);
    harness.run();
    let camera = harness.state().camera;
    assert_idle(&mut harness);
    assert_idle(&mut harness);
    assert_eq!(harness.state().camera, camera, "the camera rests");
}

#[test]
fn a_large_graph_shows_at_most_the_limit_and_says_so_in_both_languages() {
    for (language, words) in [
        (Language::En, "Shows 1500 of 10000 blocks"),
        (Language::De, "Zeigt 1500 von 10000 Bausteinen"),
    ] {
        let app = SpaceApp::large(GraphShape::Wide, 10_000, language);
        let mut harness = space_harness(ThemeKind::Light, app);
        let output = harness.state().last().clone();
        assert_eq!(output.total, 10_000);
        assert_eq!(output.shown, BOX_LIMIT);
        assert!(output.capped);
        assert_eq!(output.boxes.len(), BOX_LIMIT);
        assert!(
            output.lines.iter().any(|line| line.contains(words)),
            "{words} missing from {:?}",
            output.lines
        );
        let name = match language {
            Language::En => "3D view of synthetic",
            Language::De => "3D-Ansicht von synthetic",
        };
        let view = harness.get_by_role_and_label(Role::Group, name);
        let description = view
            .accesskit_node()
            .description()
            .unwrap_or_default()
            .to_owned();
        assert!(description.contains(words), "{description}");
        // Zoomed in far, nothing is left out any more and the note goes away.
        harness.state_mut().camera = OrbitCamera::new(-35.0, 30.0, ZOOM_MAX);
        harness.run();
        let close = harness.state().last();
        assert!(
            !close.capped && close.shown < BOX_LIMIT,
            "{} shown",
            close.shown
        );
        assert!(!close.lines.iter().any(|line| line.contains(words)));
    }
}

#[test]
fn extreme_cameras_and_graphs_draw_finite_boxes() {
    let empty = {
        let graph = Graph {
            schema_version: easylabs_ir::SCHEMA_VERSION,
            name: "empty".to_owned(),
            nodes: Vec::new(),
            outputs: Vec::new(),
        };
        GraphDoc::new(graph, GraphLayout::empty()).expect("valid").0
    };
    let mut app = SpaceApp::new(empty, PortCatalog::new(), Language::De);
    app.camera = OrbitCamera::new(f32::NAN, f32::INFINITY, f32::MAX);
    let mut harness = space_harness(ThemeKind::Dark, app);
    let output = harness.state().last().clone();
    assert_eq!((output.total, output.shown), (0, 0));
    assert!(
        output
            .lines
            .iter()
            .any(|line| line.contains("noch keine Bausteine"))
    );
    focus_view(&mut harness);
    press(&mut harness, Key::N);
    assert_eq!(chosen(&harness), None, "without blocks nothing is chosen");

    for camera in [
        OrbitCamera::new(0.0, 90.0, ZOOM_MAX),
        OrbitCamera::new(180.0, -90.0, 0.0),
        OrbitCamera::new(-1e30, 1e30, -1.0),
    ] {
        let mut app = SpaceApp::transformer(Language::En);
        app.camera = camera;
        let harness = space_harness(ThemeKind::Light, app);
        for (node, rect) in &harness.state().last().boxes {
            assert!(
                rect.min.x.is_finite() && rect.max.y.is_finite(),
                "{node}: {rect:?} with {camera:?}"
            );
        }
    }
    // A long title (from outside) is cut with an ellipsis, which the font must have.
    let mut app = SpaceApp::small(Language::En);
    let mut ports = app
        .catalog
        .get(&easylabs_ir::BlockId::new("std.linear"))
        .expect("known")
        .clone();
    ports.title = "A block whose title goes on and on\u{202e} and on".to_owned();
    app.catalog
        .insert(easylabs_ir::BlockId::new("std.linear"), ports);
    app.state.focus = Focus::Node(NodeId::new("linear_1"));
    let harness = space_harness(ThemeKind::Light, app);
    let lines = &harness.state().last().lines;
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("A block whose title goes on and on and on")),
        "hidden characters are taken out: {lines:?}"
    );
}

/// The keys and placeholders of every text, by key.
fn placeholders(source: &str) -> BTreeMap<String, BTreeSet<String>> {
    let table: toml::Table = toml::from_str(source).expect("the texts are TOML");
    table
        .into_iter()
        .map(|(key, value)| {
            let text = value.as_str().expect("every value is a text").to_owned();
            let names = text
                .split('{')
                .skip(1)
                .filter_map(|rest| rest.split_once('}').map(|(name, _)| name.to_owned()))
                .collect();
            (key, names)
        })
        .collect()
}

#[test]
fn the_texts_of_the_view_exist_in_both_languages_with_the_same_placeholders() {
    let english = placeholders(SPACE_LOCALE_EN);
    let german = placeholders(SPACE_LOCALE_DE);
    assert_eq!(english, german);
    assert!(
        english
            .keys()
            .all(|key| key.starts_with("graph_view.space."))
    );
    let table: toml::Table = toml::from_str(SPACE_LOCALE_DE).expect("TOML");
    for (key, value) in table {
        let text = value.as_str().unwrap_or_default();
        // The German texts speak to the reader as "du".
        for formal in [" Sie ", " Ihr", " Ihnen", "Klicken Sie", "Wählen Sie"] {
            assert!(!text.contains(formal), "{key}: {text}");
        }
    }
    // Every text the view writes is there.
    let source =
        include_str!("../src/space_view.rs").to_owned() + include_str!("../src/space_paint.rs");
    for key in source
        .split('"')
        .filter(|part| part.starts_with("graph_view.space."))
    {
        let known = english.contains_key(key) || english.contains_key(&format!("{key}.one"));
        assert!(known, "{key} has no text");
    }
    assert_eq!(space_id("a"), space_id("a"));
    assert_ne!(space_id("a"), space_id("b"));
}

/// The ring that says the view has the keyboard focus is inside the view as a whole: at its
/// edge everything else is cut off.
#[test]
fn the_focus_ring_of_the_view_is_in_sight_on_all_sides() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::small(Language::En));
    focus_view(&mut harness);
    let color = theme_of(&harness.ctx).color(ColorRole::FocusRing);
    let rings: Vec<(Rect, Rect)> = harness
        .output()
        .shapes
        .iter()
        .filter(|drawn| matches!(&drawn.shape, Shape::Rect(rect) if rect.stroke.color == color))
        .map(|drawn| (drawn.shape.visual_bounding_rect(), drawn.clip_rect))
        .collect();
    assert_eq!(rings.len(), 1, "nothing but the view has a ring: {rings:?}");
    let (ring, sight) = rings[0];
    assert!(
        sight.contains_rect(ring),
        "{ring:?} reaches out of {sight:?}"
    );
}

/// After a click everybody sees what was clicked; only the keyboard needs to be told where it is.
#[test]
fn the_view_gets_its_focus_ring_from_the_keyboard_and_not_from_a_click() {
    let mut harness = space_harness(ThemeKind::Dark, SpaceApp::small(Language::En));
    let color = theme_of(&harness.ctx).color(ColorRole::FocusRing);
    let scene = harness.state().last().scene;
    let around_the_view = |harness: &Harness<'_, SpaceApp>| {
        harness.output().shapes.iter().any(
            |drawn| matches!(&drawn.shape, Shape::Rect(rect) if rect.stroke.color == color && rect.rect.width() > scene.width() / 2.0),
        )
    };
    let corner = scene.left_bottom() + egui::vec2(4.0, -4.0);
    click(&mut harness, corner, PointerButton::Primary);
    assert!(harness.state().last().focused, "the click gives the focus");
    assert!(!around_the_view(&harness), "a ring after a click");
    press(&mut harness, Key::ArrowLeft);
    assert!(around_the_view(&harness), "no ring for the keyboard");
}
