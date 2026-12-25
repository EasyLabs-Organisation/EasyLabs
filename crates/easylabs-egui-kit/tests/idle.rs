//! Rest means rest: without input, no building block asks for a new frame. And the test
//! helper that checks this does catch a block that keeps repainting.

mod common;

use common::sample_card;
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::{
    Choice, FieldState, FieldView, Icon, Tile, ViewState, badge, choice_cards, empty_state, help,
    message_card, more_menu, pane, param_field, progress_row, quiet_button, segments, state_view,
    tile_grid,
};
use easylabs_theme::{Role, Scale, ThemeKind};

#[test]
fn every_building_block_rests_after_the_first_frame() {
    for kind in ThemeKind::ALL {
        let card = sample_card();
        let mut harness = harness_with_theme(
            kind,
            Scale::default(),
            [640.0, 1600.0],
            String::new(),
            move |ui, text| {
                pane(ui, "all", "All blocks", "All of them", |ui| {
                    state_view(
                        ui,
                        ViewState::Empty {
                            title: "Nothing yet",
                            hint: "Open a project.",
                            action: Some("Open"),
                        },
                    );
                    state_view(
                        ui,
                        ViewState::Loading {
                            label: "Loading",
                            progress: None,
                            cancel: true,
                        },
                    );
                    progress_row(ui, "Downloading", Some(0.3), true);
                    message_card(ui, &card);
                    let view = FieldView {
                        label: "Width",
                        summary: "Number of features.",
                        hint: "64",
                        state: FieldState::Default,
                    };
                    param_field(ui, text, &view);
                    empty_state(ui, Icon::Data, "No data yet", "Add a file.", |ui| {
                        quiet_button(ui, Icon::Add, "Add");
                    });
                    let tile = |chosen| Tile::new("Tile", "One way.").selected(chosen);
                    tile_grid(ui, "tiles", "Ways", &[tile(true), tile(false)]);
                    segments(ui, "size", "Size", &mut 1, &[(1, "Small"), (2, "Large")]);
                    let choice = |value| Choice {
                        value,
                        title: "Choice",
                        text: "What it means.",
                        icon: Some(Icon::Clock),
                        enabled: true,
                    };
                    choice_cards(ui, "cards", "Which one", &mut 1, &[choice(1), choice(2)]);
                    badge(ui, "Ready", Role::Success);
                    help(ui, "Width", "How many features there are.");
                    more_menu(ui, "More", |_| ());
                });
            },
        );
        assert_named(&harness);
        assert_idle(&mut harness);
    }
}

#[test]
#[should_panic(expected = "asked for a new frame")]
fn assert_idle_catches_a_block_that_keeps_repainting() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [200.0, 100.0],
        (),
        |ui, ()| {
            ui.ctx().request_repaint();
        },
    );
    assert_idle(&mut harness);
}
