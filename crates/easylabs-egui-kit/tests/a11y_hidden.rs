//! What the kit hands to screen readers (a name, a description, a named scope, an
//! announcement) never carries characters that are hidden, break the line or turn the text
//! around, whoever passes the text in.

mod common;

use common::SMALL;
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::display::is_hidden_or_control;
use easylabs_egui_kit::testing::{drawn_rows, harness_with_theme};
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const HOSTILE: &str = "Safe\u{202E}txt.exe\u{200B}\nline\u{2066}\u{FEFF}\u{E0041}\t\u{1B}[31m";

fn clean(text: &str) -> bool {
    !text
        .chars()
        .any(|c| is_hidden_or_control(c) && !matches!(c, '\u{200C}' | '\u{200D}'))
}

#[test]
fn every_way_into_the_tree_drops_hidden_characters() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        a11y::named_scope(ui, Role::Group, HOSTILE, Some(HOSTILE), |ui| {
            ui.label("inside");
        });
        let response = ui.label("plain");
        a11y::name(ui.ctx(), response.id, HOSTILE, Some(HOSTILE));
        a11y::announce(ui.ctx(), HOSTILE);
    });
    harness.run_steps(2);
    let mut texts = Vec::new();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        texts.extend(node.label());
        texts.extend(node.description().map(|text| text.to_string()));
    }
    let named = texts
        .iter()
        .filter(|text| text.contains("Safetxt.exe"))
        .count();
    assert!(named >= 5, "every way reached the tree: {texts:?}");
    let hidden: Vec<&String> = texts.iter().filter(|text| !clean(text)).collect();
    assert!(hidden.is_empty(), "{hidden:?}");
    assert!(clean(&a11y::announcement(&harness.ctx).unwrap_or_default()));
}

/// Every text of every node of the tree: its name, description and value, with whether a
/// line break belongs to it (the value of a field of several lines, or of one of its rows).
fn tree_texts<S>(harness: &egui_kittest::Harness<'_, S>) -> Vec<(String, bool)> {
    let mut texts = Vec::new();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        let in_lines = |role: Role| role == Role::MultilineTextInput;
        let lines = in_lines(node.role()) || node.parent().is_some_and(|row| in_lines(row.role()));
        texts.extend(node.label().map(|text| (text, false)));
        texts.extend(node.description().map(|text| (text.to_string(), false)));
        texts.extend(node.value().map(|text| (text, lines)));
    }
    texts
}

#[test]
fn every_widget_of_the_kit_hands_its_texts_over_without_hidden_characters() {
    use easylabs_egui_kit::{
        CardContent, FieldState, FieldView, Severity, Sign, ViewState, message_card, pane,
        param_field, primary_button, progress_row, slider, state_view, status_line,
    };
    let card = CardContent {
        severity: Severity::Error,
        title: HOSTILE.to_owned(),
        what: HOSTILE.to_owned(),
        why: HOSTILE.to_owned(),
        fix: HOSTILE.to_owned(),
        code: HOSTILE.to_owned(),
        technical: format!("{HOSTILE}\n{HOSTILE}"),
        actions: vec![HOSTILE.to_owned(), HOSTILE.to_owned()],
    };
    let size = [900.0, 2400.0];
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        size,
        String::new(),
        move |ui, text| {
            primary_button(ui, HOSTILE);
            for state in [
                FieldState::Default,
                FieldState::Set,
                FieldState::Invalid(HOSTILE),
            ] {
                ui.push_id(format!("{state:?}"), |ui| {
                    param_field(
                        ui,
                        text,
                        &FieldView {
                            label: HOSTILE,
                            summary: HOSTILE,
                            hint: HOSTILE,
                            state,
                        },
                    );
                });
            }
            progress_row(ui, HOSTILE, Some(0.5), true);
            for sign in Sign::ALL {
                ui.push_id(format!("{sign:?}"), |ui| status_line(ui, sign, HOSTILE));
            }
            let mut level = 0.5_f32;
            slider(
                ui,
                egui::Slider::new(&mut level, 0.0..=1.0).text("level"),
                HOSTILE,
            );
            ui.push_id("card", |ui| message_card(ui, &card));
            ui.push_id("empty", |ui| {
                state_view(
                    ui,
                    ViewState::Empty {
                        title: HOSTILE,
                        hint: HOSTILE,
                        action: Some(HOSTILE),
                    },
                )
            });
            ui.push_id("loading", |ui| {
                state_view(
                    ui,
                    ViewState::Loading {
                        label: HOSTILE,
                        progress: None,
                        cancel: true,
                    },
                )
            });
            ui.push_id("error", |ui| state_view(ui, ViewState::Error(&card)));
            ui.allocate_ui(egui::vec2(400.0, 160.0), |ui| {
                pane(ui, "pane", HOSTILE, HOSTILE, |ui| ui.label("body"));
            });
        },
    );
    harness.run_steps(2);
    // The technical details are drawn once they are opened.
    let disclosures = harness.query_all_by_role(Role::DisclosureTriangle).count();
    assert_eq!(disclosures, 2, "both cards have their details");
    for index in 0..disclosures {
        harness
            .query_all_by_role(Role::DisclosureTriangle)
            .nth(index)
            .unwrap()
            .click();
        harness.run_steps(2);
    }
    assert_eq!(
        harness.query_all_by_role(Role::MultilineTextInput).count(),
        2,
        "the details of both cards are open"
    );

    let texts = tree_texts(&harness);
    let reached = texts
        .iter()
        .filter(|(text, _)| text.contains("Safe"))
        .count();
    assert!(reached >= 20, "every text reached the tree: {texts:?}");
    let hidden: Vec<&String> = texts
        .iter()
        .filter(|(text, lines)| {
            let text = if *lines {
                text.replace('\n', "")
            } else {
                text.clone()
            };
            !clean(&text)
        })
        .map(|(text, _)| text)
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[test]
fn buttons_tiles_and_choices_show_and_hand_over_their_texts_without_hidden_characters() {
    use easylabs_egui_kit::{
        ActionButton, Choice, Icon, Tile, badge, choice_cards, empty_state, help, icon_button,
        icon_button_with_tip, more_menu, quiet_button, segments, tile_grid,
    };
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [900.0, 1800.0],
        0,
        |ui, chosen: &mut i32| {
            ui.add(ActionButton::new(HOSTILE).danger());
            quiet_button(ui, Icon::Copy, HOSTILE);
            icon_button(ui, Icon::Close, HOSTILE);
            icon_button_with_tip(ui, Icon::Search, "find", HOSTILE);
            more_menu(ui, HOSTILE, |_| ());
            badge(ui, HOSTILE, easylabs_theme::Role::Info);
            help(ui, HOSTILE, HOSTILE);
            let tile = Tile::new(HOSTILE, HOSTILE).note(HOSTILE).badge(HOSTILE);
            tile_grid(ui, "tiles", HOSTILE, &[tile, tile.name(HOSTILE)]);
            let words = [(0, HOSTILE), (1, "other")];
            segments(ui, "segments", HOSTILE, chosen, &words);
            let choice = |value| Choice {
                value,
                title: HOSTILE,
                text: HOSTILE,
                icon: None,
                enabled: true,
            };
            choice_cards(ui, "cards", HOSTILE, chosen, &[choice(0), choice(1)]);
            empty_state(ui, Icon::Data, HOSTILE, HOSTILE, |_| ());
        },
    );
    harness.run();
    let texts = tree_texts(&harness);
    let reached = texts
        .iter()
        .filter(|(text, _)| text.contains("Safe"))
        .count();
    assert!(reached >= 20, "every text reached the tree: {texts:?}");
    let hidden: Vec<_> = texts.iter().filter(|(text, _)| !clean(text)).collect();
    assert!(hidden.is_empty(), "{hidden:?}");
    let rows = drawn_rows(&harness, |_| false);
    let hidden: Vec<_> = rows.iter().filter(|row| !clean(&row.text)).collect();
    assert!(rows.len() > 10 && hidden.is_empty(), "{hidden:?}");
}
