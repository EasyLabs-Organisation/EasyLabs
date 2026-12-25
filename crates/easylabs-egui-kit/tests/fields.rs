//! The parameter field: a labelled text input with help, default and error.

mod common;

use common::{SMALL, tab_to};
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, harness_with_theme, test_settings,
};
use easylabs_egui_kit::{
    FieldResponse, FieldState, FieldView, TextSize, ThemeSettings, a11y, line_field, param_field,
    theme_of,
};
use easylabs_theme::{Role as ColorRole, Scale, ThemeKind};
use egui::accesskit::{Invalid, Role};
use egui::{Rect, Shape, Stroke};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// The text of the field and what the field reported.
#[derive(Default)]
struct Field {
    text: String,
    error: Option<&'static str>,
    changes: u32,
    commits: u32,
}

fn harness_for(field: Field) -> Harness<'static, Field> {
    harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        field,
        |ui, field| {
            let state = match field.error {
                Some(message) => FieldState::Invalid(message),
                None if field.text.is_empty() => FieldState::Default,
                None => FieldState::Set,
            };
            let view = FieldView {
                label: "Learning rate",
                summary: "How large each step of training is.",
                hint: "0.001",
                state,
            };
            let FieldResponse {
                changed, committed, ..
            } = param_field(ui, &mut field.text, &view);
            field.changes += u32::from(changed);
            field.commits += u32::from(committed);
        },
    )
}

#[test]
fn the_label_names_the_input_and_the_summary_describes_it() {
    let harness = harness_for(Field::default());
    let input = harness.get_by_role_and_label(Role::TextInput, "Learning rate");
    let description = input.accesskit_node().description().unwrap_or_default();
    assert!(
        description.contains("How large each step"),
        "{description:?}"
    );
    assert_eq!(input.accesskit_node().placeholder(), Some("0.001"));
    assert_eq!(input.accesskit_node().data().invalid(), None);
    harness.get_by_label("How large each step of training is.");
    assert_named(&harness);
}

#[test]
fn typing_changes_the_text_and_leaving_commits_it() {
    let mut harness = harness_for(Field::default());
    tab_to(&mut harness, Role::TextInput, "Learning rate", 3);
    harness
        .get_by_role_and_label(Role::TextInput, "Learning rate")
        .type_text("0,01");
    harness.run();
    assert_eq!(harness.state().text, "0,01");
    assert!(harness.state().changes >= 1);
    assert_eq!(harness.state().commits, 0);

    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().commits, 1);
    assert_idle(&mut harness);
}

#[test]
fn an_invalid_value_is_marked_and_explained() {
    let harness = harness_for(Field {
        text: "fast".to_owned(),
        error: Some("Enter a number, for example 0.001."),
        ..Field::default()
    });
    let input = harness.get_by_role_and_label(Role::TextInput, "Learning rate");
    assert_eq!(input.value().as_deref(), Some("fast"));
    assert_eq!(input.accesskit_node().data().invalid(), Some(Invalid::True));
    let description = input.accesskit_node().description().unwrap_or_default();
    assert!(description.contains("Enter a number"), "{description:?}");
    // Shown as text, not only as a colour.
    harness.get_by_label("Enter a number, for example 0.001.");
    assert_named(&harness);
}

/// Where the field of [`harness_for`] stands, where its letters do, and its edge.
fn field_letters_edge(harness: &Harness<'_, Field>) -> (Rect, Rect, Stroke) {
    let field = harness
        .get_by_role_and_label(Role::TextInput, "Learning rate")
        .rect();
    let letters = drawn_rows(harness, |_| false)
        .into_iter()
        .find(|row| row.text == harness.state().text)
        .expect("the text of the field is drawn")
        .ink;
    let edge = harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if (shape.rect.center() - field.center()).length() < 0.1 => {
                Some(shape.stroke)
            }
            _ => None,
        })
        .expect("the frame of the field is drawn");
    (field, letters, edge)
}

#[test]
fn a_refused_value_gets_a_strong_red_edge_and_nothing_moves() {
    let mut harness = harness_for(Field {
        text: "fast".to_owned(),
        ..Field::default()
    });
    let kit = theme_of(&harness.ctx);
    let (field, letters, edge) = field_letters_edge(&harness);
    assert_eq!(edge.color, kit.color(ColorRole::BorderStrong));

    harness.state_mut().error = Some("Enter a number, for example 0.001.");
    harness.run();
    let refused = field_letters_edge(&harness);
    assert_eq!((refused.0, refused.1), (field, letters));
    assert_eq!(refused.2.color, kit.color(ColorRole::Danger));
    assert!(refused.2.width > edge.width, "{:?}", refused.2);

    harness.state_mut().error = None;
    harness.run();
    assert_eq!(field_letters_edge(&harness), (field, letters, edge));
    assert_idle(&mut harness);
}

#[test]
fn the_text_of_a_field_stands_as_high_as_that_of_the_button_beside_it() {
    const WORD: &str = "Loss";
    for percent in [100, 125, 200] {
        let settings = ThemeSettings {
            text_size: TextSize::new(percent).unwrap(),
            ..test_settings(ThemeKind::Light, Scale::default())
        };
        let mut harness = harness_with_settings(settings, SMALL, WORD.to_owned(), |ui, text| {
            ui.horizontal(|ui| {
                let field = ui.add(line_field(text).desired_width(120.0));
                a11y::name(ui.ctx(), field.id, "Figure", None);
                let _ = ui.button(WORD);
            });
        });
        harness.run();
        let rows = drawn_rows(&harness, |_| true);
        let words: Vec<_> = rows.iter().filter(|row| row.text == WORD).collect();
        assert_eq!(words.len(), 2, "{percent} %: {rows:?}");
        let (field, button) = (words[0].ink, words[1].ink);
        assert!(
            (field.top() - button.top()).abs() < 1.0,
            "{percent} %: {field:?} beside {button:?}"
        );
    }
}
