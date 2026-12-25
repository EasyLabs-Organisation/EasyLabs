//! Small comparison pictures of every building block in the three themes.
//!
//! Pictures are rewritten only after looking at the `.diff.png` (`UPDATE_SNAPSHOTS=true`).
//! A change of the design values changes every picture.

mod common;

use common::sample_card;
use easylabs_egui_kit::testing::{Pictures, harness_with_theme};
use easylabs_egui_kit::{
    ActionButton, Choice, FieldState, FieldView, Icon, Sign, Tile, ViewState, badge, button,
    choice_cards, empty_state, help, icon_button, message_card, page, pane, param_field,
    primary_button, progress_row, quiet_button, segments, state_view, tile_grid,
};
use easylabs_theme::{Role, Scale, ThemeKind};
use egui::Color32;
use egui_kittest::SnapshotResults;
use egui_kittest::kittest::Queryable as _;
use std::fs;
use std::path::Path;

/// A size that fits each block without much empty space.
const SIZE: [f32; 2] = [360.0, 240.0];

/// The stored pictures of this test program, compared in the temporary folder of the build.
fn pictures() -> Pictures {
    Pictures::new(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"),
        env!("CARGO_TARGET_TMPDIR"),
    )
}

/// Takes one picture of `ui` in each theme, as `<name>_<theme>`.
fn in_three_themes(
    results: &mut SnapshotResults,
    name: &str,
    size: [f32; 2],
    ui: impl Fn(&mut egui::Ui) + Clone + 'static,
) {
    for kind in ThemeKind::ALL {
        let draw = ui.clone();
        let mut harness =
            harness_with_theme(kind, Scale::default(), size, (), move |ui, ()| draw(ui));
        results.add(pictures().compare(&mut harness, &format!("{name}_{kind}")));
    }
}

#[test]
fn building_blocks_in_three_themes() {
    let mut results = SnapshotResults::new();
    in_three_themes(&mut results, "pane", SIZE, |ui| {
        pane(ui, "library", "Library", "15 of 15", |ui| {
            let _ = ui.button("Adam");
            let _ = ui.button("AdamW");
        });
    });
    in_three_themes(&mut results, "state_empty", SIZE, |ui| {
        state_view(
            ui,
            ViewState::Empty {
                title: "No run yet",
                hint: "Start one and its loss curve appears here.",
                action: Some("Start run"),
            },
        );
    });
    in_three_themes(&mut results, "state_loading", SIZE, |ui| {
        state_view(
            ui,
            ViewState::Loading {
                label: "Loading the project",
                progress: Some(0.4),
                cancel: true,
            },
        );
    });
    in_three_themes(&mut results, "progress_row", [360.0, 80.0], |ui| {
        progress_row(ui, "Downloading CUDA", Some(0.7), true);
    });
    in_three_themes(&mut results, "param_field", [360.0, 200.0], |ui| {
        let mut set = "0.01".to_owned();
        param_field(
            ui,
            &mut set,
            &FieldView {
                label: "Learning rate",
                summary: "How large each step of training is.",
                hint: "0.001",
                state: FieldState::Set,
            },
        );
        let mut wrong = "fast".to_owned();
        param_field(
            ui,
            &mut wrong,
            &FieldView {
                label: "Width",
                summary: "Number of features.",
                hint: "64",
                state: FieldState::Invalid("Enter a whole number."),
            },
        );
    });
    in_three_themes(&mut results, "message_card", [420.0, 400.0], |ui| {
        message_card(ui, &sample_card());
    });
    in_three_themes(&mut results, "state_error", [420.0, 400.0], |ui| {
        let card = sample_card();
        state_view(ui, ViewState::Error(&card));
    });
    results.unwrap();
}

#[test]
fn actions_and_choices_in_three_themes() {
    let mut results = SnapshotResults::new();
    in_three_themes(&mut results, "actions", [420.0, 300.0], |ui| {
        page::section(ui, "actions", "This run", None, |ui| {
            page::button_row(ui, |ui| {
                ui.add(ActionButton::new("Start").icon(Icon::Play).primary());
                button(ui, Icon::Save, "Save");
                quiet_button(ui, Icon::Clock, "Later");
                icon_button(ui, Icon::More, "More");
            });
            page::button_row(ui, |ui| {
                ui.add(ActionButton::new("Delete").icon(Icon::Delete).danger());
                ui.add_enabled(false, ActionButton::new("Not now").primary());
            });
            page::button_row(ui, |ui| {
                ui.label("Speed");
                help(ui, "Speed", "How large each step of training is.");
                badge(ui, "Recommended", Role::Accent);
                page::chip(ui, Some(Sign::Done), "Checked", Role::Success);
            });
            let speeds = [(0, "Quick"), (1, "Usual"), (2, "Thorough")];
            segments(ui, "speed", "Speed", &mut 1, &speeds);
        });
    });
    in_three_themes(&mut results, "tiles", [560.0, 260.0], |ui| {
        let tiles = [
            Tile::new("Small text model", "Learns to go on writing sentences.")
                .icon(Icon::Text)
                .note("About 5 minutes")
                .badge("Recommended"),
            Tile::new("Sort pictures", "Says in one word what a picture shows.")
                .icon(Icon::Picture)
                .note("Needs pictures that are sorted already")
                .selected(true),
        ];
        tile_grid(ui, "start", "How to begin", &tiles);
    });
    in_three_themes(&mut results, "choice_cards", [420.0, 260.0], |ui| {
        let choice = |value, title, text, icon, enabled| Choice {
            value,
            title,
            text,
            icon: Some(icon),
            enabled,
        };
        let choices = [
            choice(
                0,
                "This computer",
                "Slower, but it is here.",
                Icon::Computer,
                true,
            ),
            choice(1, "Graphics card", "Much faster.", Icon::Chip, true),
            choice(
                2,
                "A server",
                "No server is set up yet.",
                Icon::Server,
                false,
            ),
        ];
        choice_cards(ui, "where", "Where to train", &mut 1, &choices);
    });
    in_three_themes(&mut results, "empty_state", [420.0, 300.0], |ui| {
        let (title, text) = ("No training data yet", "Add a text file, or drop it here.");
        empty_state(ui, Icon::Data, title, text, |ui| {
            primary_button(ui, "Add a file");
        });
    });
    results.unwrap();
}

/// Two systems may round a colour differently by a step or so, and the comparison lets that
/// through (`kittest.toml`). Four steps are another picture on every system.
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS has no software renderer")]
fn a_colour_that_is_four_steps_off_is_noticed() {
    // Where pictures are rewritten, nothing is compared.
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        return;
    }
    let gray = |level: u8| {
        harness_with_theme(
            ThemeKind::Light,
            Scale::default(),
            [64.0, 64.0],
            (),
            move |ui, ()| {
                let all = ui.max_rect();
                ui.painter()
                    .rect_filled(all, 0.0, Color32::from_gray(level));
            },
        )
    };
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("a-colour-that-is-off");
    let stored = folder.join("stored");
    fs::create_dir_all(&stored).expect("the folder of the stored picture can be made");
    let picture = gray(100).render().expect("the picture can be drawn");
    picture
        .save(stored.join("gray.png"))
        .expect("the picture can be stored");

    let pictures = Pictures::new(&stored, folder.join("compared"));
    let found = [100, 101, 104].map(|level| pictures.compare(&mut gray(level), "gray").is_ok());
    // What is left there would look like a picture of a failed test.
    let _ = fs::remove_dir_all(&folder);
    assert_eq!(found, [true, true, false]);
}

#[test]
fn message_card_with_open_details_and_keyboard_focus() {
    let details = common::texts(easylabs_i18n::Language::En).technical_details;
    let mut results = SnapshotResults::new();
    for kind in ThemeKind::ALL {
        let mut harness =
            harness_with_theme(kind, Scale::default(), [420.0, 520.0], (), |ui, ()| {
                message_card(ui, &sample_card());
            });
        common::tab_to(
            &mut harness,
            egui::accesskit::Role::DisclosureTriangle,
            &details,
            6,
        );
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(
            harness
                .query_by_role(egui::accesskit::Role::MultilineTextInput)
                .is_some()
        );
        results.add(pictures().compare(&mut harness, &format!("message_card_open_{kind}")));
    }
    results.unwrap();
}
