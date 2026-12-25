//! Nodes grow with the text: at 100, 150 and 200 % the header of a node holds a line of its
//! title and a row holds a line of a port name, and at the design text size the sizes are
//! the ones of the design.

use easylabs_egui_kit::testing::{harness_with_settings, test_settings};
use easylabs_egui_kit::{TextSize, ThemeSettings, theme};
use easylabs_graph_model::EditorSizing;
use easylabs_graph_view::editor_sizing;
use easylabs_theme::{DesignTokens, Scale, ThemeKind};
use egui::FontId;

/// The sizing at `percent` text, and the height of a drawn line of body text.
fn measured(percent: u16) -> (EditorSizing, f32) {
    let settings = ThemeSettings {
        text_size: TextSize::new(percent).unwrap(),
        ..test_settings(ThemeKind::Dark, Scale::default())
    };
    let mut harness = harness_with_settings(
        settings,
        [200.0, 100.0],
        None,
        |ui, found: &mut Option<(EditorSizing, f32)>| {
            let theme = theme(ui);
            let tokens = DesignTokens::builtin().unwrap();
            let line =
                ui.fonts_mut(|fonts| fonts.row_height(&FontId::proportional(theme.fonts().body)));
            *found = Some((editor_sizing(&tokens, &theme), line));
        },
    );
    harness.run();
    harness.state().expect("drawn")
}

#[test]
fn a_node_holds_a_line_of_its_text_at_every_text_size() {
    let tokens = DesignTokens::builtin().unwrap();
    for percent in [100, 150, 200] {
        let (sizing, line) = measured(percent);
        assert!(
            sizing.node_header_height >= line,
            "{percent} %: {sizing:?} {line}"
        );
        assert!(
            sizing.node_row_height >= line,
            "{percent} %: {sizing:?} {line}"
        );
        if percent == 100 {
            assert_eq!(sizing.node_header_height, tokens.sizing.node_header_height);
            assert_eq!(sizing.node_row_height, tokens.sizing.node_row_height);
        }
    }
    // The sizes the tests of the canvas use are the design sizes: at 200 % a line of
    // text no longer fits them, which is why the sizing grows.
    let (_, line) = measured(200);
    assert!(line > tokens.sizing.node_header_height, "{line}");
}
