//! The message card: what, why, what to do, actions, and technical details.

mod common;

use common::{sample_card, tab_to, texts};
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::{
    CardContent, Severity, a11y, message_card, message_card_with, primary_button, theme_of,
};
use easylabs_i18n::Language;
use easylabs_theme::{Role as ColorRole, Scale, ThemeKind};
use egui::Shape;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// The card, and the last action the person chose.
struct Card {
    content: CardContent,
    chosen: Option<usize>,
}

fn harness_for(content: CardContent) -> Harness<'static, Card> {
    let card = Card {
        content,
        chosen: None,
    };
    harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [480.0, 480.0],
        card,
        |ui, card| {
            if let Some(index) = message_card(ui, &card.content) {
                card.chosen = Some(index);
            }
        },
    )
}

fn is_expanded<S>(harness: &Harness<'_, S>, label: &str) -> Option<bool> {
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, label)
        .accesskit_node()
        .data()
        .is_expanded()
}

#[test]
fn the_card_shows_what_and_what_to_do_and_folds_why_away() {
    let english = texts(Language::En);
    let content = sample_card();
    let mut harness = harness_for(content.clone());
    let card = harness.get_by_role_and_label(Role::Group, "Shapes do not fit");
    let description = card.accesskit_node().description().unwrap_or_default();
    for part in [&content.what, &content.fix] {
        assert!(description.contains(part.as_str()), "{description}");
        harness.get_by_label(part);
    }
    assert!(
        harness.query_by_label(&content.why).is_none(),
        "why is folded away"
    );
    assert!(harness.query_by_label(&english.why).is_none());
    assert_named(&harness);

    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &english.technical_details)
        .click();
    harness.run();
    harness.get_by_label(&english.why);
    harness.get_by_label(&content.why);
    assert_named(&harness);
}

/// Without what to do, why is the only hint a card has left.
#[test]
fn a_card_that_does_not_say_what_to_do_keeps_why_in_view() {
    let english = texts(Language::En);
    let content = CardContent {
        fix: String::new(),
        ..sample_card()
    };
    let mut harness = harness_for(content.clone());
    harness.get_by_label(&content.why);
    assert!(
        harness.query_by_label(&english.why).is_none(),
        "it stands without a heading"
    );
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &english.technical_details)
        .click();
    harness.run();
    assert_eq!(
        harness.query_all_by_label(&content.why).count(),
        1,
        "why is not said a second time in the fold"
    );
}

#[test]
fn the_copy_button_puts_title_code_text_and_version_on_the_clipboard() {
    let english = texts(Language::En);
    let mut harness = harness_for(sample_card());
    assert!(harness.query_by_label(&english.copy_report).is_none());
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &english.technical_details)
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, &english.copy_report)
        .click();
    let mut copied = None;
    for _ in 0..6 {
        harness.step();
        for command in &harness.output().platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                copied = Some(text.clone());
            }
        }
    }
    let report = [
        "Shapes do not fit",
        "EL-API-232",
        "add_2: [8, 64, 128] != [8, 64, 256]",
        concat!("EasyLabs ", env!("CARGO_PKG_VERSION")),
    ]
    .join("\n");
    assert_eq!(copied, Some(report));
    assert_eq!(
        a11y::announcement(&harness.ctx),
        Some(english.copied.clone())
    );
}

#[test]
fn technical_details_open_and_close_by_keyboard() {
    let details = texts(Language::En).technical_details;
    let mut harness = harness_for(sample_card());
    assert_eq!(is_expanded(&harness, &details), Some(false));
    assert!(
        harness.query_by_role(Role::MultilineTextInput).is_none(),
        "the details are shown before they are opened"
    );

    tab_to(&mut harness, Role::DisclosureTriangle, &details, 6);
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(is_expanded(&harness, &details), Some(true));
    let field = harness.get_by_role_and_label(Role::MultilineTextInput, &details);
    let text = field.value().unwrap_or_default();
    assert!(text.contains("EL-API-232"), "the code is missing: {text:?}");
    assert!(
        text.contains("add_2: [8, 64, 128]"),
        "the detail is missing: {text:?}"
    );
    assert!(
        field.accesskit_node().data().is_read_only(),
        "the details can be edited"
    );

    // The code can be reached by keyboard (to select and copy it), and so can the button that
    // copies it for a report.
    tab_to(&mut harness, Role::MultilineTextInput, &details, 6);
    let copy_report = texts(Language::En).copy_report;
    tab_to(&mut harness, Role::Button, &copy_report, 6);

    tab_to(&mut harness, Role::DisclosureTriangle, &details, 8);
    harness.key_press(egui::Key::Space);
    harness.run();
    assert_eq!(is_expanded(&harness, &details), Some(false));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn an_action_reports_its_index_by_pointer_and_by_keyboard() {
    let mut harness = harness_for(sample_card());
    harness
        .get_by_role_and_label(Role::Button, "Insert adapter")
        .click();
    harness.run();
    assert_eq!(harness.state().chosen, Some(1));

    tab_to(&mut harness, Role::Button, "Set width to 128", 6);
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().chosen, Some(0));
}

/// A view has one main action. Where another button is it, those of the card look as usual, and
/// they do the same.
#[test]
fn the_first_action_stands_out_only_as_the_main_one() {
    for (main, standing_out) in [(true, 2), (false, 1)] {
        let mut harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            [480.0, 480.0],
            None,
            move |ui, chosen: &mut Option<usize>| {
                primary_button(ui, "Start");
                *chosen = message_card_with(ui, &sample_card(), main).or(*chosen);
            },
        );
        let accent = theme_of(&harness.ctx).color(ColorRole::Accent);
        let shapes = &harness.output().shapes;
        let filled = shapes
            .iter()
            .filter(|drawn| matches!(&drawn.shape, Shape::Rect(shape) if shape.fill == accent));
        assert_eq!(filled.count(), standing_out, "main: {main}");
        harness
            .get_by_role_and_label(Role::Button, "Set width to 128")
            .click();
        harness.run();
        assert_eq!(*harness.state(), Some(0), "main: {main}");
    }
}

#[test]
fn empty_parts_and_a_card_without_actions_leave_nothing_behind() {
    let english = texts(Language::En);
    let content = CardContent {
        severity: Severity::Info,
        why: String::new(),
        actions: Vec::new(),
        ..sample_card()
    };
    let mut harness = harness_for(content.clone());
    harness.get_by_label(&content.what);
    harness.get_by_label(&content.fix);
    let buttons = harness.query_all_by_role(Role::Button).count();
    assert_eq!(buttons, 0, "a card without actions has no buttons");
    // Nor does the fold hold a heading for a why there is not.
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &english.technical_details)
        .click();
    harness.run();
    assert!(harness.query_by_label(&english.why).is_none());
}

#[test]
fn two_cards_keep_their_details_apart() {
    let details = texts(Language::En).technical_details;
    let first = sample_card();
    let second = CardContent {
        title: "Out of memory".to_owned(),
        code: "EL-API-401".to_owned(),
        ..sample_card()
    };
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [480.0, 900.0],
        (first, second),
        |ui, (first, second)| {
            message_card(ui, first);
            message_card(ui, second);
        },
    );
    let headers: Vec<_> = harness
        .query_all_by_role_and_label(Role::DisclosureTriangle, &details)
        .collect();
    assert_eq!(headers.len(), 2);
    headers[1].click();
    harness.run();
    let states: Vec<_> = harness
        .query_all_by_role_and_label(Role::DisclosureTriangle, &details)
        .map(|node| node.accesskit_node().data().is_expanded())
        .collect();
    assert_eq!(states, vec![Some(false), Some(true)]);
    assert_eq!(
        harness.query_all_by_role(Role::MultilineTextInput).count(),
        1
    );
}

#[test]
fn a_card_is_as_wide_as_its_place_however_short_its_text() {
    let content = CardContent {
        severity: Severity::Warning,
        title: "Not saved".to_owned(),
        what: "The disk is full.".to_owned(),
        why: String::new(),
        fix: String::new(),
        actions: Vec::new(),
        ..sample_card()
    };
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [480.0, 480.0],
        0.0_f32,
        |ui, room| {
            *room = ui.available_width();
            message_card(ui, &content);
        },
    );
    harness.run();
    let card = harness
        .get_by_role_and_label(Role::Group, "Not saved")
        .rect();
    let room = *harness.state();
    assert!((card.width() - room).abs() < 1.0, "{card:?} in {room}");
}

/// The title is higher than the sign before it; the two stand on one middle line.
#[test]
fn the_sign_stands_beside_the_middle_of_the_title() {
    let content = CardContent {
        severity: Severity::Error,
        ..sample_card()
    };
    let title = content.title.clone();
    let harness = harness_for(content);
    let title = harness
        .query_all_by_role(Role::Label)
        .find(|node| node.value().as_deref() == Some(title.as_str()))
        .expect("the card shows its title")
        .rect();
    // What is painted left of the title and is no higher than it: the sign, not the stripe.
    let sign = harness
        .output()
        .shapes
        .iter()
        .map(|clipped| clipped.shape.visual_bounding_rect())
        .filter(|bounds| bounds.is_positive() && bounds.is_finite())
        .filter(|bounds| bounds.right() <= title.left() && bounds.height() <= title.height() + 2.0)
        .filter(|bounds| title.y_range().contains(bounds.center().y))
        .reduce(|all, bounds| all | bounds)
        .expect("a sign stands before the title");
    assert!(
        (sign.center().y - title.center().y).abs() <= 1.0,
        "the sign at {sign:?}, the title at {title:?}"
    );
}
