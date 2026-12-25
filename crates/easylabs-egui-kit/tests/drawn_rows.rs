//! The helper that reads the rows of text from a painted frame: it finds a text that lies on
//! another one, and does not count what a window hides, what a painter cuts off, neighbours,
//! and the lines of one text.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{DrawnRow, drawn_rows, harness_with_theme, rows_on_each_other};
use easylabs_theme::{Scale, ThemeKind};
use egui::{Align2, Color32, FontId, Painter, Rect, Ui, pos2};

/// How far two rows may reach into each other in these tests.
const SLACK: f32 = 2.0;

const NAME: &str = "Attention with a long name";
const BADGE: &str = "BUILT IN";

/// The rows a frame with `draw` in it shows, where an opaque rectangle hides what `hides` says.
fn rows_of(mut draw: impl FnMut(&mut Ui), hides: impl Fn(Rect) -> bool) -> Vec<DrawnRow> {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        draw(ui)
    });
    harness.run();
    drawn_rows(&harness, hides)
}

/// Paints `text` from `left` on, in a line all calls share; gives its place.
fn write(painter: &Painter, left: f32, text: &str) -> Rect {
    painter.text(
        pos2(left, 40.0),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        Color32::WHITE,
    )
}

#[test]
fn a_text_on_another_one_is_found() {
    let rows = rows_of(
        |ui| {
            write(ui.painter(), 20.0, NAME);
            write(ui.painter(), 60.0, BADGE);
        },
        |_| true,
    );
    let found = rows_on_each_other(&rows, SLACK);
    assert_eq!(found.len(), 1, "{found:?}");
    let (name, badge, place) = found[0];
    assert_eq!((name.text.as_str(), badge.text.as_str()), (NAME, BADGE));
    assert!(name.ink.contains_rect(place) && badge.ink.contains_rect(place));
}

#[test]
fn a_rectangle_hides_what_lies_below_it_only_where_the_test_says_so() {
    let draw = |ui: &mut Ui| {
        let name = write(ui.painter(), 20.0, NAME);
        let window = Rect::from_x_y_ranges(60.0..=140.0, name.y_range()).expand(4.0);
        ui.painter().rect_filled(window, 0.0, Color32::BLACK);
        write(ui.painter(), 62.0, BADGE);
    };
    let hidden = rows_of(draw, |_| true);
    assert!(rows_on_each_other(&hidden, SLACK).is_empty(), "{hidden:?}");
    let name = &hidden[0];
    assert_eq!(name.text, NAME);
    assert_eq!(name.seen.len(), 2, "left and right of the window: {name:?}");

    let on_top = rows_of(draw, |_| false);
    assert_eq!(rows_on_each_other(&on_top, SLACK).len(), 1, "{on_top:?}");
}

#[test]
fn a_rectangle_painted_before_a_text_or_all_over_it_leaves_nothing_to_find() {
    let all_hidden = rows_of(
        |ui| {
            let name = write(ui.painter(), 20.0, NAME);
            ui.painter()
                .rect_filled(name.expand(1.0), 0.0, Color32::BLACK);
            write(ui.painter(), 20.0, BADGE);
        },
        |_| true,
    );
    let texts: Vec<_> = all_hidden.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, [BADGE]);
}

#[test]
fn neighbours_lines_of_one_text_and_what_is_cut_off_do_not_count() {
    let rows = rows_of(
        |ui| {
            let left = Rect::everything_left_of(60.0);
            write(&ui.painter().with_clip_rect(left), 20.0, NAME);
            write(ui.painter(), 61.0, BADGE);
            ui.add_space(80.0);
            ui.set_max_width(140.0);
            ui.label("Ägypten, jpqg: a text of several lines, one below the other, in one label.");
            ui.horizontal(|ui| {
                ui.label("jpqg");
                ui.label("beside it");
            });
            ui.label("Ägypten below them");
        },
        |_| true,
    );
    assert!(rows.len() > 7, "several lines: {rows:?}");
    let cut = &rows[0];
    assert_eq!(cut.text, NAME);
    assert!(cut.ink.right() <= 60.0, "{cut:?}");
    let found = rows_on_each_other(&rows, SLACK);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_text_painted_twice_at_one_place_looks_like_one() {
    let rows = rows_of(
        |ui| {
            write(ui.painter(), 20.0, NAME);
            write(ui.painter(), 20.0, NAME);
        },
        |_| true,
    );
    assert_eq!(rows.len(), 2);
    assert!(rows_on_each_other(&rows, SLACK).is_empty());
}
