//! Groups of which one is chosen: radio buttons for assistive technology, one stop of the Tab
//! key, the arrow keys inside, and never two chosen at once.

mod common;

use common::{SMALL, tab_to};
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, harness_with_theme,
    rows_on_each_other, test_settings,
};
use easylabs_egui_kit::{
    Choice, Density, Icon, TextSize, ThemeSettings, choice_cards, segments, theme_of,
};
use easylabs_theme::{MIN_INTERACTIVE_PX, Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::{Role as A11yRole, Toggled};
use egui::{Color32, Key, Pos2, Rect, Shape, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Speed {
    Quick,
    Usual,
    Thorough,
}

/// What a group has chosen, and how often it said that this changed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chosen {
    speed: Option<Speed>,
    changes: u32,
}

impl Chosen {
    fn at(speed: Speed) -> Self {
        Self {
            speed: Some(speed),
            changes: 0,
        }
    }
}

/// Three segments between two buttons.
fn speeds(ui: &mut Ui, chosen: &mut Chosen) {
    let _ = ui.button("Before");
    let choices = [
        (Some(Speed::Quick), "Quick"),
        (Some(Speed::Usual), "Usual"),
        (Some(Speed::Thorough), "Thorough"),
    ];
    let changed = segments(ui, "speed", "How long", &mut chosen.speed, &choices);
    chosen.changes += u32::from(changed);
    let _ = ui.button("After");
}

/// The same as cards, of which the middle one cannot be chosen.
fn speed_cards(ui: &mut Ui, chosen: &mut Chosen) {
    let _ = ui.button("Before");
    let card = |speed, title, text, icon, enabled| Choice {
        value: Some(speed),
        title,
        text,
        icon,
        enabled,
    };
    let choices = [
        card(
            Speed::Quick,
            "Quick",
            "A first look.",
            Some(Icon::Play),
            true,
        ),
        card(Speed::Usual, "Usual", "Needs more data.", None, false),
        card(Speed::Thorough, "Thorough", "", None, true),
    ];
    let changed = choice_cards(ui, "speed", "How long", &mut chosen.speed, &choices);
    chosen.changes += u32::from(changed);
    let _ = ui.button("After");
}

fn harness_of(app: fn(&mut Ui, &mut Chosen), chosen: Chosen) -> Harness<'static, Chosen> {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [480.0, 480.0],
        chosen,
        app,
    );
    harness.run();
    harness
}

/// The names of the radio buttons that say they are chosen.
fn marked<S>(harness: &Harness<'_, S>) -> Vec<String> {
    harness
        .query_all_by_role(A11yRole::RadioButton)
        .map(|button| button.accesskit_node())
        .filter(|button| button.toggled() == Some(Toggled::True))
        .filter_map(|button| button.label())
        .collect()
}

/// Whether the radio button `name` has the keyboard focus.
fn focused<S>(harness: &Harness<'_, S>, name: &str) -> bool {
    harness
        .get_by_role_and_label(A11yRole::RadioButton, name)
        .is_focused()
}

#[test]
fn a_group_is_read_as_radio_buttons_and_knows_the_place_of_each() {
    for app in [speeds, speed_cards] {
        let mut harness = harness_of(app, Chosen::at(Speed::Thorough));
        let group = harness.get_by_role_and_label(A11yRole::RadioGroup, "How long");
        assert_eq!(group.accesskit_node().data().size_of_set(), Some(3));
        for (index, name) in ["Quick", "Usual", "Thorough"].into_iter().enumerate() {
            let button = harness.get_by_role_and_label(A11yRole::RadioButton, name);
            let node = button.accesskit_node();
            assert_eq!(node.data().position_in_set(), Some(index), "{name}");
            assert!(group.rect().contains_rect(button.rect()), "{name}");
        }
        assert_eq!(marked(&harness), ["Thorough"]);
        assert_named(&harness);
        assert_idle(&mut harness);
    }
    let harness = harness_of(speed_cards, Chosen::at(Speed::Quick));
    let quick = harness.get_by_role_and_label(A11yRole::RadioButton, "Quick");
    assert_eq!(
        quick.accesskit_node().description().as_deref(),
        Some("A first look.")
    );
    let usual = harness.get_by_role_and_label(A11yRole::RadioButton, "Usual");
    assert!(usual.accesskit_node().is_disabled());
}

#[test]
fn a_click_chooses_and_says_so_once() {
    for app in [speeds, speed_cards] {
        let mut harness = harness_of(app, Chosen::at(Speed::Quick));
        for _ in 0..2 {
            harness
                .get_by_role_and_label(A11yRole::RadioButton, "Thorough")
                .click();
            harness.run();
            assert_eq!(harness.state().speed, Some(Speed::Thorough));
            assert_eq!(
                harness.state().changes,
                1,
                "the second click changes nothing"
            );
            assert_eq!(marked(&harness), ["Thorough"]);
        }
    }
    let mut harness = harness_of(speed_cards, Chosen::at(Speed::Quick));
    harness
        .get_by_role_and_label(A11yRole::RadioButton, "Usual")
        .click();
    harness.run();
    assert_eq!(*harness.state(), Chosen::at(Speed::Quick), "it is disabled");
}

#[test]
fn tab_stops_once_in_the_group_at_the_one_that_is_chosen() {
    for app in [speeds, speed_cards] {
        let mut harness = harness_of(app, Chosen::at(Speed::Thorough));
        tab_to(&mut harness, A11yRole::Button, "Before", 1);
        harness.key_press(Key::Tab);
        harness.run();
        assert!(focused(&harness, "Thorough"));
        harness.key_press(Key::Tab);
        harness.run();
        let after = harness.get_by_role_and_label(A11yRole::Button, "After");
        assert!(after.is_focused(), "Tab goes on inside the group");
        assert_eq!(*harness.state(), Chosen::at(Speed::Thorough));
    }
}

#[test]
fn the_arrow_keys_go_around_choose_and_stay_in_the_group() {
    let start = Chosen::at(Speed::Quick);
    let mut harness = harness_of(speeds, start);
    tab_to(&mut harness, A11yRole::RadioButton, "Quick", 3);
    for (key, name, speed) in [
        (Key::ArrowRight, "Usual", Speed::Usual),
        (Key::ArrowDown, "Thorough", Speed::Thorough),
        (Key::ArrowRight, "Quick", Speed::Quick),
        (Key::ArrowUp, "Thorough", Speed::Thorough),
        (Key::ArrowLeft, "Usual", Speed::Usual),
    ] {
        harness.key_press(key);
        harness.run();
        assert_eq!(harness.state().speed, Some(speed), "{key:?}");
        assert!(focused(&harness, name), "{key:?}");
        assert_eq!(marked(&harness), [name], "{key:?}");
    }
    assert_eq!(harness.state().changes, 5);

    // One press right after the other, before the focus has settled.
    for _ in 0..4 {
        harness.key_press(Key::ArrowDown);
    }
    harness.run();
    assert_eq!(harness.state().speed, Some(Speed::Thorough));
    assert!(focused(&harness, "Thorough"));
    assert_eq!(harness.state().changes, 9);
}

#[test]
fn the_arrow_keys_leave_out_what_cannot_be_chosen() {
    let mut harness = harness_of(speed_cards, Chosen::at(Speed::Quick));
    tab_to(&mut harness, A11yRole::RadioButton, "Quick", 3);
    for (name, speed) in [("Thorough", Speed::Thorough), ("Quick", Speed::Quick)] {
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_eq!(harness.state().speed, Some(speed));
        assert!(focused(&harness, name));
    }
}

#[test]
fn a_group_without_a_choice_so_far_begins_at_its_first_one() {
    for app in [speeds, speed_cards] {
        let nothing = Chosen {
            speed: None,
            changes: 0,
        };
        let mut harness = harness_of(app, nothing);
        assert!(marked(&harness).is_empty());
        tab_to(&mut harness, A11yRole::RadioButton, "Quick", 3);
        assert_eq!(*harness.state(), nothing, "the focus alone chooses nothing");
        harness.key_press(Key::Space);
        harness.run();
        assert_eq!(harness.state().speed, Some(Speed::Quick));
        assert_eq!(harness.state().changes, 1);
    }
}

#[test]
fn a_choice_of_the_program_takes_no_focus_away() {
    let mut harness = harness_of(speeds, Chosen::at(Speed::Quick));
    tab_to(&mut harness, A11yRole::RadioButton, "Quick", 3);
    harness.state_mut().speed = Some(Speed::Thorough);
    harness.run();
    assert_eq!(marked(&harness), ["Thorough"]);
    assert!(focused(&harness, "Quick"));
    assert_eq!(harness.state().changes, 0, "nobody chose it in the group");
}

/// The rectangles in the accent colour that frame something at `place`.
fn framed<S>(harness: &Harness<'_, S>, place: Rect) -> usize {
    let accent = theme_of(&harness.ctx).color(Role::Accent);
    harness
        .output()
        .shapes
        .iter()
        .filter(|clipped| {
            matches!(
                &clipped.shape,
                Shape::Rect(edge) if edge.stroke.color == accent
                    && !edge.stroke.is_empty()
                    && place.expand(0.5).contains_rect(edge.rect)
            )
        })
        .count()
}

/// Both groups, drawn frame by frame while another one is chosen: exactly one is framed in each
/// frame, and no letter moves.
#[test]
fn exactly_one_is_framed_in_every_frame_and_nothing_moves() {
    for app in [speeds, speed_cards] {
        let mut harness = harness_of(app, Chosen::at(Speed::Thorough));
        let group = harness
            .get_by_role_and_label(A11yRole::RadioGroup, "How long")
            .rect();
        let letters = drawn_rows(&harness, |_| false);
        let quick = harness
            .get_by_role_and_label(A11yRole::RadioButton, "Quick")
            .rect();
        harness.hover_at(quick.center());
        harness.step();
        harness.drag_at(quick.center());
        harness.step();
        harness.drop_at(quick.center());
        for frame in 0..4 {
            harness.step();
            assert_eq!(framed(&harness, group), 1, "frame {frame}");
            assert_eq!(drawn_rows(&harness, |_| false), letters, "frame {frame}");
        }
        assert_eq!(harness.state().speed, Some(Speed::Quick));
        assert_eq!(framed(&harness, quick), 1);
    }
}

/// Texts of every length, also a word wider than a narrow window.
static WORDS: [&str; 5] = [
    "Fast",
    "Takes longer",
    "Thorough, with all that belongs to it",
    "Hyperparametervisualizationworkbenches",
    "Off",
];

const SENTENCE: &str = "This takes longer, but afterwards the model writes sentences that fit \
                        together better and break off less often.";

/// A group with `count` of [`WORDS`] in a window `width` wide.
fn long_ones(
    settings: ThemeSettings,
    width: f32,
    count: usize,
    cards: bool,
) -> Harness<'static, usize> {
    let mut harness = harness_with_settings(settings, [width, 2400.0], 0, move |ui, chosen| {
        if cards {
            let choices: Vec<Choice<'_, usize>> = WORDS[..count]
                .iter()
                .enumerate()
                .map(|(value, &title)| Choice {
                    value,
                    title,
                    text: if value.is_multiple_of(2) {
                        SENTENCE
                    } else {
                        ""
                    },
                    icon: (value == 1).then_some(Icon::Clock),
                    enabled: true,
                })
                .collect();
            choice_cards(ui, "long", "How thorough", chosen, &choices);
        } else {
            let choices: Vec<(usize, &str)> = WORDS[..count].iter().copied().enumerate().collect();
            segments(ui, "long", "How thorough", chosen, &choices);
        }
    });
    harness.run();
    harness
}

#[test]
fn every_choice_is_large_enough_and_holds_its_text_at_every_size() {
    for percent in [85, 100, 150, 200] {
        for density in [Density::COMPACT, Density::STANDARD, Density::COMFORTABLE] {
            for (width, cards) in [(300.0, false), (480.0, false), (300.0, true), (900.0, true)] {
                let settings = ThemeSettings {
                    text_size: TextSize::new(percent).unwrap(),
                    density,
                    ..test_settings(ThemeKind::Light, Scale::default())
                };
                let harness = long_ones(settings, width, WORDS.len(), cards);
                let place = format!("{percent} % {density:?} in {width}, cards: {cards}");
                let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 2400.0));
                let buttons: Vec<Rect> = harness
                    .query_all_by_role(A11yRole::RadioButton)
                    .map(|button| button.rect())
                    .collect();
                assert_eq!(buttons.len(), WORDS.len(), "{place}");
                for (index, button) in buttons.iter().enumerate() {
                    assert!(window.contains_rect(*button), "{place}: {button:?}");
                    assert!(button.width() >= MIN_INTERACTIVE_PX, "{place}: {button:?}");
                    assert!(button.height() >= MIN_INTERACTIVE_PX, "{place}: {button:?}");
                    for other in &buttons[index + 1..] {
                        let both = button.intersect(*other);
                        assert!(
                            both.width() < 0.1 || both.height() < 0.1,
                            "{place}: {button:?} on {other:?}"
                        );
                    }
                }
                let rows = drawn_rows(&harness, |_| false);
                assert!(rows.len() >= WORDS.len(), "{place}: {rows:?}");
                for row in &rows {
                    let own = buttons
                        .iter()
                        .any(|button| button.shrink(1.0).contains_rect(row.ink));
                    assert!(own, "{place}: {row:?} in {buttons:?}");
                }
                let met = rows_on_each_other(&rows, 1.0);
                assert!(met.is_empty(), "{place}: {met:?}");
            }
        }
    }
}

#[test]
fn segments_stand_in_one_row_while_there_is_room() {
    let rows = |width: f32, count: usize| {
        let settings = test_settings(ThemeKind::Dark, Scale::default());
        let harness = long_ones(settings, width, count, false);
        let mut tops: Vec<f32> = harness
            .query_all_by_role(A11yRole::RadioButton)
            .map(|button| button.rect().top())
            .collect();
        tops.dedup();
        tops.len()
    };
    assert_eq!(rows(480.0, 2), 1);
    assert_eq!(rows(600.0, 3), 1);
    assert_eq!(rows(1600.0, 5), 1);
    assert_eq!(rows(300.0, 3), 3);
}

/// How well `text` is read on `ground`, both without anything shining through.
fn contrast(text: Color32, ground: Color32) -> f32 {
    let opaque = |color: Color32| {
        assert_eq!(color.a(), u8::MAX, "{color:?}");
        Rgba8::rgb(color.r(), color.g(), color.b())
    };
    contrast_ratio(opaque(text), opaque(ground))
}

/// The word of a segment is read on what is painted below it: at rest, under the pointer, pressed
/// and chosen.
#[test]
fn a_word_is_read_in_every_state_of_its_segment() {
    for kind in ThemeKind::ALL {
        let needed = if kind == ThemeKind::HighContrast {
            7.0
        } else {
            4.5
        };
        let mut harness = harness_with_theme(
            kind,
            Scale::default(),
            SMALL,
            Chosen::at(Speed::Quick),
            speeds,
        );
        harness.run();
        let usual = harness
            .get_by_role_and_label(A11yRole::RadioButton, "Usual")
            .rect();
        for state in ["at rest", "pointed at", "pressed"] {
            match state {
                "pointed at" => harness.hover_at(usual.center()),
                "pressed" => harness.drag_at(usual.center()),
                _ => {}
            }
            harness.run();
            for name in ["Quick", "Usual"] {
                let button = harness
                    .get_by_role_and_label(A11yRole::RadioButton, name)
                    .rect();
                let (ground, ink) = painted(&harness, button);
                let read = contrast(ink, ground);
                assert!(read >= needed, "{kind} {name} {state}: {read}");
            }
        }
    }
}

/// The colour below the middle of `place` and the colour of the word there.
fn painted<S>(harness: &Harness<'_, S>, place: Rect) -> (Color32, Color32) {
    let theme = theme_of(&harness.ctx);
    let mut ground = theme.color(Role::PaneBg);
    let mut ink = None;
    for clipped in &harness.output().shapes {
        match &clipped.shape {
            Shape::Rect(shape) if shape.rect.contains(place.center()) => {
                ground = ground.blend(shape.fill);
            }
            Shape::Text(text) if place.contains(text.visual_bounding_rect().center()) => {
                ink = Some(text.fallback_color);
            }
            _ => {}
        }
    }
    let ink = ink.unwrap_or_else(|| panic!("no word at {place:?}"));
    (ground, ink)
}
