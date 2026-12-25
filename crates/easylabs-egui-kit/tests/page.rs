//! The parts of a page: the strip with the main action of a pane, folds, and how titles, cards
//! and small states look.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_theme, region_rect,
};
use easylabs_egui_kit::{Sign, a11y, badge, fit, page, pane, theme_of};
use easylabs_theme::{Role as Colour, Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{
    Align, Event, FontFamily, FontId, Layout, Rect, ScrollArea, Shape, TextEdit, TextStyle, Ui,
    vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// The height a pane offers, before its strip and after it.
type Heights = (f32, f32);

/// A pane named "List" in a window of `size`: a strip with the button "Go", then twenty rows
/// that scroll by themselves.
fn list_with_strip(size: [f32; 2]) -> Harness<'static, Heights> {
    harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        size,
        (0.0, 0.0),
        |ui, heights| {
            pane(ui, "list", "List", "", |ui| {
                heights.0 = ui.available_height();
                page::footer(ui, "go", |ui| ui.button("Go"));
                heights.1 = ui.available_height();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, rows);
            });
        },
    )
}

fn rows(ui: &mut Ui) {
    for number in 1..=20 {
        let _ = ui.button(format!("Row {number}"));
    }
}

/// Where the button `label` stands, in view or not.
#[track_caller]
fn button<S>(harness: &Harness<'_, S>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::Button, label).rect()
}

/// How many scroll bars are shown.
fn scroll_bars<S>(harness: &Harness<'_, S>) -> usize {
    harness.query_all_by_role(Role::ScrollBar).count()
}

#[test]
fn the_main_action_stays_in_view_below_what_scrolls() {
    let mut harness = list_with_strip(SMALL);
    let region = region_rect(&harness, "List").expect("the pane is a region");
    let go = button(&harness, "Go");
    assert!(region.contains_rect(go), "{go:?} outside {region:?}");
    let (before, after) = *harness.state();
    assert!(after < before - go.height(), "{after} of {before}");
    assert_eq!(scroll_bars(&harness), 1);

    harness
        .get_by_role_and_label(Role::Button, "Row 20")
        .scroll_to_me();
    harness.run();
    let last = button(&harness, "Row 20");
    assert!(region.contains_rect(last), "{last:?} outside {region:?}");
    assert!(last.bottom() <= go.top(), "{last:?} under {go:?}");
    assert_eq!(button(&harness, "Go"), go);
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn in_a_low_pane_the_main_action_scrolls_along() {
    let mut harness = list_with_strip([SMALL[0], 150.0]);
    // The rows are offered as much as without the strip, and the pane scrolls both: its bar
    // stands beside that of the rows.
    let (before, after) = *harness.state();
    assert!((before - after).abs() < 0.1, "{after} instead of {before}");
    assert_eq!(scroll_bars(&harness), 2);
    let (go, first) = (button(&harness, "Go"), button(&harness, "Row 1"));
    assert!(go.bottom() <= first.top(), "{go:?} over {first:?}");
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn a_long_title_of_a_fold_takes_several_lines_and_stays_in_the_pane() {
    const LONG: &str = "Advanced: where the run is kept, how often it is saved and what it tries";
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [240.0, 300.0],
        (),
        |ui, ()| {
            pane(ui, "recipe", "Recipe", "", |ui| {
                page::fold(ui, "short", "Advanced", false, |_| ());
                page::fold(ui, "long", LONG, false, |_| ());
            });
        },
    );
    harness.run();
    let region = region_rect(&harness, "Recipe").expect("the pane is a region");
    let title = |label| {
        harness
            .get_by_role_and_label(Role::DisclosureTriangle, label)
            .rect()
    };
    let (short, long) = (title("Advanced"), title(LONG));
    assert!(region.contains_rect(long), "{long:?} outside {region:?}");
    assert!(
        long.height() > short.height() + 20.0,
        "at least three lines: {long:?} beside {short:?}"
    );
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_strip_finds_one_place_at_every_height_and_keeps_the_keyboard() {
    let mut harness = list_with_strip(SMALL);
    harness.get_by_role_and_label(Role::Button, "Go").focus();
    harness.run();
    let mut places = Vec::new();
    for height in (60_u8..=250).rev().step_by(5) {
        harness.set_size(vec2(SMALL[0], f32::from(height)));
        harness.run();
        assert_idle(&mut harness);
        let (before, after) = *harness.state();
        places.push((before - after).abs() < 0.1);
        assert!(
            harness
                .get_by_role_and_label(Role::Button, "Go")
                .is_focused(),
            "the focus is lost at a height of {height}"
        );
    }
    // Below the rows while the pane is high enough, and from one height on above them.
    assert_eq!(places.first(), Some(&false));
    assert_eq!(places.last(), Some(&true));
    assert!(places.is_sorted(), "{places:?}");
}

/// What is typed can bring the strip. The field that is typed in was the lowest one in sight, where
/// the strip stands now, and goes up into view again.
#[test]
fn a_strip_that_comes_does_not_cover_the_field_that_is_typed_in() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        vec![String::new(); 20],
        |ui, texts: &mut Vec<String>| {
            pane(ui, "form", "Form", "", |ui| {
                if texts.iter().any(|text| !text.is_empty()) {
                    page::footer(ui, "save", |ui| ui.button("Save"));
                }
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (at, text) in texts.iter_mut().enumerate() {
                            // As in the recipe, a field stays the same one when the strip comes.
                            let field = ui.add(TextEdit::singleline(text).id_salt(at));
                            a11y::name(ui.ctx(), field.id, &format!("Field {at}"), None);
                        }
                        fit::keep_focus_in_view(ui);
                    });
            });
        },
    );
    harness.run();
    let region = region_rect(&harness, "Form").expect("the pane is a region");
    let lowest = harness
        .query_all_by_role(Role::TextInput)
        .rfind(|field| region.contains_rect(field.rect()))
        .expect("fields are in sight");
    lowest.focus();
    harness.run();
    let field = |harness: &Harness<'_, Vec<String>>| {
        let mut fields = harness.query_all_by_role(Role::TextInput);
        fields
            .find(|field| field.is_focused())
            .map(|field| field.rect())
    };
    let before = field(&harness).expect("it has the keyboard");
    harness.event(Event::Text("5".to_owned()));
    // The strip comes in the frame after the one that takes the text.
    harness.run_steps(2);
    harness.run();
    let (after, save) = (field(&harness), button(&harness, "Save"));
    let after = after.expect("it still has the keyboard");
    assert!(before.bottom() > save.top(), "it stood where the strip is");
    assert!(after.bottom() <= save.top(), "{after:?} under {save:?}");
    assert!(region.contains_rect(after), "{after:?} outside {region:?}");
    assert_idle(&mut harness);
}

/// The strip and the end of the room above it move in the frame in which the strip gets more
/// or fewer lines, not in the one after it, which nothing may ask for.
#[test]
fn a_strip_that_changes_its_height_stands_at_the_bottom_at_once() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        (1, 0.0),
        |ui, (lines, room_end): &mut (usize, f32)| {
            pane(ui, "list", "List", "", |ui| {
                page::footer(ui, "go", |ui| {
                    for line in 1..=*lines {
                        let _ = ui.button(format!("Go {line}"));
                    }
                });
                *room_end = ui.available_rect_before_wrap().bottom();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, rows);
            });
        },
    );
    let last = button(&harness, "Go 1").bottom();
    let above = button(&harness, "Go 1").top() - harness.state().1;
    for lines in [3, 1, 2] {
        harness.state_mut().0 = lines;
        harness.step();
        let (first, end) = (
            button(&harness, "Go 1"),
            button(&harness, &format!("Go {lines}")).bottom(),
        );
        assert!((end - last).abs() < 1.0, "{lines}: {end} instead of {last}");
        let gap = first.top() - harness.state().1;
        assert!((gap - above).abs() < 1.0, "{lines}: {gap} above the strip");
        harness.run();
        assert_idle(&mut harness);
    }
}

#[test]
fn a_fact_is_as_high_as_a_line_of_text() {
    let harness = harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
        ui.label("A line of text");
        page::fact(ui, "File", "graphs/main.json", true);
        page::fact(ui, "Made", "yesterday", false);
    });
    let line = harness.get_by_label("A line of text").rect();
    for name in ["File: graphs/main.json", "Made: yesterday"] {
        let fact = harness.get_by_role_and_label(Role::Group, name).rect();
        assert!(fact.height() < line.height() + 2.0, "{name}: {fact:?}");
    }
}

/// The font of the text that begins with `text` in the last frame.
#[track_caller]
fn font_of<S>(harness: &Harness<'_, S>, text: &str) -> FontId {
    harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(shape) if shape.galley.text().starts_with(text) => {
                Some(shape.galley.job.sections[0].format.font_id.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("“{text}” is not drawn"))
}

#[test]
fn a_smaller_title_has_the_letters_of_a_heading_in_the_size_of_text() {
    let mut harness =
        harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
            // The window gives its headings letters of their own. Any others will do here.
            let heading = FontId::new(20.0, FontFamily::Monospace);
            let styles = &mut ui.style_mut().text_styles;
            styles.insert(TextStyle::Heading, heading);
            page::subheading(ui, "Part");
            page::fold(ui, "fold", "Advanced", false, |_| ());
            ui.label("Text");
        });
    harness.run();
    let text = font_of(&harness, "Text");
    assert_eq!(text.family, FontFamily::Proportional);
    for title in ["Part", "Advanced"] {
        let font = font_of(&harness, title);
        assert_eq!(font.family, FontFamily::Monospace, "{title}");
        assert_eq!(font.size, text.size, "{title}");
    }
}

#[test]
fn small_states_have_a_line_around_them_only_in_high_contrast() {
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            page::section(ui, "state", "State", Some("What it is like"), |ui| {
                page::chip(ui, Some(Sign::Done), "Checked", Colour::Success);
                badge(ui, "Ready", Colour::Success);
            });
        });
        harness.run();
        let theme = theme_of(&harness.ctx);
        let lines = |colour: Colour| {
            let line = |shape: &Shape| {
                matches!(
                    shape,
                    Shape::Rect(rect) if !rect.stroke.is_empty()
                        && rect.stroke.color == theme.color(colour)
                )
            };
            let shapes = &harness.output().shapes;
            shapes.iter().filter(|drawn| line(&drawn.shape)).count()
        };
        let (states, card) = if theme.outlines() {
            (2, Colour::BorderStrong)
        } else {
            (0, Colour::Border)
        };
        assert_eq!(lines(Colour::Success), states, "{kind}");
        assert_eq!(lines(card), 1, "{kind}: the card of the section");
        harness.get_by_role_and_label(Role::Group, "State");
        assert_named(&harness);
        assert_idle(&mut harness);
    }
}

/// What was measured of small states.
struct States {
    /// How high a line of body text is, and with it a sign.
    line: f32,
    /// One with a sign and one without, in a row that is much higher than both.
    signed: Rect,
    plain: Rect,
    /// How wide both are said to be.
    said: [f32; 2],
    /// One in a column narrower than its text.
    narrow: Rect,
}

#[test]
fn a_small_state_is_as_high_as_its_text_and_as_wide_as_is_said() {
    const COLUMN: f32 = 90.0;
    let nothing = States {
        line: 0.0,
        signed: Rect::ZERO,
        plain: Rect::ZERO,
        said: [0.0; 2],
        narrow: Rect::ZERO,
    };
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        nothing,
        |ui, states| {
            let done = Some(Sign::Done);
            states.line = ui.text_style_height(&TextStyle::Body);
            states.said = [done, None].map(|sign| page::chip_width(ui, sign, "Checked"));
            let row = vec2(ui.available_width(), 100.0);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                states.signed = page::chip(ui, done, "Checked", Colour::Success).rect;
                states.plain = page::chip(ui, None, "Checked", Colour::Success).rect;
            });
            ui.allocate_ui(vec2(COLUMN, 100.0), |ui| {
                let long = "Changed since it was checked";
                states.narrow = page::chip(ui, done, long, Colour::Warning).rect;
            });
        },
    );
    harness.run();
    let States {
        line,
        signed,
        plain,
        said,
        narrow,
    } = harness.state();
    // The sign has a little room above and below it.
    let height = signed.height();
    assert!(
        (line + 3.0..line + 9.0).contains(&height),
        "{height}: {line}"
    );
    assert!(
        (height - plain.height()).abs() < 0.5,
        "{signed:?} {plain:?}"
    );
    for (state, said) in [signed, plain].into_iter().zip(said) {
        assert!((state.width() - said).abs() < 1.0, "{state:?}: {said}");
    }
    assert!(narrow.width() <= COLUMN + 0.5, "{narrow:?}");
    assert!(
        narrow.height() > height + 1.0,
        "it goes on below: {narrow:?}"
    );
}

#[test]
fn the_sentence_below_the_title_of_a_page_is_no_longer_than_it_reads_well() {
    const INTRO: &str = "Here you teach a small model to write. It reads your texts again and \
                         again, and after every round it says how well it guesses the next word \
                         by now. You can stop at any time and go on later.";
    for width in [300.0, 1600.0] {
        let mut harness = harness_with_theme(
            ThemeKind::Light,
            Scale::default(),
            [width, 400.0],
            (),
            |ui, ()| page::page_header(ui, "Train", INTRO),
        );
        harness.run();
        let rows = drawn_rows(&harness, |_| false);
        assert!(rows.len() >= 3, "{width}: {rows:?}");
        for row in rows {
            assert!(row.ink.right() <= width.min(700.0), "{width}: {row:?}");
        }
    }
}

/// A heading that is a named scope around a label is read twice.
#[test]
fn every_heading_stands_once_in_the_accessibility_tree() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        page::page_header(ui, "Train", "What the model learns from.");
        page::heading(ui, "Recipe");
        page::subheading(ui, "Learning rate");
    });
    harness.run();
    for (text, description) in [
        ("Train", Some("What the model learns from.")),
        ("Recipe", None),
        ("Learning rate", None),
    ] {
        // Finding it by its name alone fails if a second node says the same.
        let heading = harness.get_by_label(text);
        let node = heading.accesskit_node();
        assert_eq!(node.role(), Role::Heading, "{text}");
        assert_eq!(node.description().as_deref(), description, "{text}");
        assert_eq!(node.value(), None, "{text}: its name says it already");
    }
    assert_named(&harness);
}
