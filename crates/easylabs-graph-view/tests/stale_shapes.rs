//! Shapes at wires that belong to an older state of the graph stay readable: they are
//! written in the quiet text colour, which holds its contrast on the canvas, not in the
//! colour of what cannot be used.

mod common;

use common::{App, annotated, drawn_shapes, harness_in, id};
use easylabs_egui_kit::theme_of;
use easylabs_graph_model::{CanvasPoint, DocStamp, EditLabel, Entry};
use easylabs_theme::{DesignTokens, Role, ThemeKind, contrast_ratio};
use egui::{Color32, Shape};

fn texts(shape: &Shape, found: &mut Vec<(String, Color32)>) {
    match shape {
        Shape::Text(text) => found.push((text.galley.text().to_owned(), text.fallback_color)),
        Shape::Vec(shapes) => {
            for inner in shapes {
                texts(inner, found);
            }
        }
        _ => {}
    }
}

/// The sample spread out, with shapes from a state of the graph before the last change.
fn stale() -> App {
    spread(true)
}

/// The sample spread out, with shapes from before the last change (`old`) or from now.
fn spread(old: bool) -> App {
    let mut app = App::new();
    let places = [
        ("input_ids_1", 0.0, 40.0),
        ("embedding_1", 340.0, 40.0),
        ("linear_1", 680.0, 40.0),
        ("relu_1", 680.0, 220.0),
    ];
    let moves: Vec<_> = places
        .iter()
        .map(|(node, x, y)| (id(node), CanvasPoint::new(*x, *y)))
        .collect();
    let edit = app.doc.plan_move(&moves).expect("the sample can be spread");
    let step = Entry {
        edit,
        label: EditLabel::MoveNodes { count: moves.len() },
        merge: None,
    };
    app.history
        .commit(&mut app.doc, step)
        .expect("the move fits");
    let now = app.doc.stamp();
    let stamp = if old {
        DocStamp {
            revision: now.revision + 1,
            ..now
        }
    } else {
        now
    };
    let mut annotations = annotated(stamp);
    annotations.node_problems.clear();
    annotations.port_problems.clear();
    app.annotations = Some(annotations);
    app
}

#[test]
fn stale_shapes_are_written_in_a_readable_colour() {
    let tokens = DesignTokens::builtin().expect("the shipped design loads");
    for kind in ThemeKind::ALL {
        let palette = tokens.palette(kind);
        let colour = |role: Role| {
            let c = palette.color(role);
            Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
        };
        let harness = harness_in(kind, stale());
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            texts(&clipped.shape, &mut found);
        }
        let shapes: Vec<_> = found
            .iter()
            .filter(|(text, _)| text.contains('['))
            .collect();
        assert!(!shapes.is_empty(), "{kind:?}: no shape drawn in {found:?}");
        for (text, drawn) in shapes {
            assert_ne!(*drawn, colour(Role::TextDisabled), "{kind:?}: {text}");
            assert_eq!(*drawn, colour(Role::TextMuted), "{kind:?}: {text}");
        }
        let min = if kind == ThemeKind::HighContrast {
            7.0
        } else {
            4.5
        };
        assert!(contrast_ratio(palette.text_muted, palette.canvas_bg) >= min);
    }
}

/// The pieces of dashed lines drawn in `colour`.
fn dashes(shape: &Shape, colour: Color32) -> usize {
    match shape {
        Shape::LineSegment { stroke, .. } if stroke.color == colour => 1,
        Shape::Vec(shapes) => shapes.iter().map(|inner| dashes(inner, colour)).sum(),
        _ => 0,
    }
}

/// Shapes of an older state differ from current ones by their form, not only by their
/// colour: their edge is dashed, in a colour that holds its contrast on the canvas.
#[test]
fn stale_shapes_have_a_dashed_edge() {
    let tokens = DesignTokens::builtin().expect("the shipped design loads");
    for kind in ThemeKind::ALL {
        let edge = {
            let c = tokens.palette(kind).color(Role::BorderStrong);
            Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
        };
        let count = |old: bool| {
            let harness = harness_in(kind, spread(old));
            harness
                .output()
                .shapes
                .iter()
                .map(|clipped| dashes(&clipped.shape, edge))
                .sum::<usize>()
        };
        let (old, now) = (count(true), count(false));
        assert!(
            old > now,
            "{kind:?}: {old} dashes for old shapes, {now} for current ones"
        );
    }
}

/// The note that the shapes are stale stands in the upper left corner of the canvas, as far from
/// the upper edge as from the left one.
#[test]
fn the_note_about_stale_shapes_stands_in_the_corner() {
    let harness = harness_in(ThemeKind::Dark, stale());
    let canvas = harness.state().last().rect;
    let edge = theme_of(&harness.ctx).color(Role::Info);
    let note = drawn_shapes(&harness)
        .iter()
        .find_map(|shape| match shape {
            Shape::Rect(rect) if rect.stroke.color == edge => Some(rect.rect),
            _ => None,
        })
        .expect("the note is drawn");
    let (aside, above) = (note.left() - canvas.left(), note.top() - canvas.top());
    assert!(
        aside > 0.0 && (aside - above).abs() < 0.5,
        "{aside} from the left, {above} from above"
    );
}
