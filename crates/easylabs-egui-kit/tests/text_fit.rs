//! Larger text makes the header of a pane and the height of a control grow with it, so
//! that a title never runs out of its header, at every text size and density. There is one
//! range of text sizes, and it is the one of the design.

use easylabs_egui_kit::testing::{harness_with_settings, test_settings};
use easylabs_egui_kit::{Density, Metrics, TextSize, pane, progress_row, theme};
use easylabs_theme::{
    DesignTokens, MAX_TEXT_SIZE_PERCENT, MIN_TEXT_SIZE_PERCENT, Scale, ThemeKind,
};
use egui::Rect;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;

const SIZE: [f32; 2] = [640.0, 400.0];

#[test]
fn the_title_of_a_pane_stays_in_its_header_at_every_text_size() {
    for percent in [100, 150, 200] {
        for density in [Density::COMPACT, Density::STANDARD, Density::COMFORTABLE] {
            let settings = easylabs_egui_kit::ThemeSettings {
                text_size: TextSize::new(percent).unwrap(),
                density,
                ..test_settings(ThemeKind::Dark, Scale::default())
            };
            let mut harness =
                harness_with_settings(settings, SIZE, None, |ui, header: &mut Option<f32>| {
                    *header = Some(theme(ui).metrics().header_height);
                    pane(ui, "p", "Header Title", "", |ui| {
                        progress_row(ui, "Loading the data", Some(0.5), true);
                    });
                });
            harness.run();
            let header = harness.state().expect("drawn");
            let region = harness
                .get_by_role_and_label(Role::Region, "Header Title")
                .rect();
            let band = Rect::from_min_size(region.min, egui::vec2(region.width(), header));
            let title = harness
                .get_by_role_and_label(Role::Label, "Header Title")
                .rect();
            assert!(
                band.expand(0.5).contains_rect(title),
                "{percent} % {density:?}: title {title:?} outside the header {band:?}"
            );
            // The bar of the progress row is as high as the cancel button beside it needs.
            let cancel = harness.get_by_role_and_label(Role::Button, "Cancel").rect();
            let window = Rect::from_min_size(egui::Pos2::ZERO, SIZE.into());
            assert!(window.contains_rect(cancel), "{percent} % {density:?}");
        }
    }
}

#[test]
fn heights_follow_the_line_of_the_text() {
    let tokens = DesignTokens::builtin().unwrap();
    for percent in [100, 150, 200] {
        let settings = easylabs_egui_kit::ThemeSettings {
            text_size: TextSize::new(percent).unwrap(),
            density: Density::COMPACT,
            ..test_settings(ThemeKind::Light, Scale::default())
        };
        let metrics = Metrics::resolve(&tokens, &settings);
        let factor = f32::from(percent) / 100.0;
        let body_line = tokens.typography.body.line_height * factor;
        let button_line = tokens.typography.button.line_height * factor;
        assert!(metrics.header_height >= body_line, "{percent}");
        assert!(metrics.min_interactive >= button_line, "{percent}");
    }
}

#[test]
fn there_is_one_range_of_text_sizes() {
    assert_eq!(TextSize::MIN, MIN_TEXT_SIZE_PERCENT);
    assert_eq!(TextSize::MAX, MAX_TEXT_SIZE_PERCENT);
    assert_eq!((MIN_TEXT_SIZE_PERCENT, MAX_TEXT_SIZE_PERCENT), (85, 200));
    assert!(TextSize::new(85).is_ok());
    assert!(TextSize::new(84).is_err());
    assert!(TextSize::new(201).is_err());
}

#[test]
fn small_text_keeps_the_floors_of_the_design() {
    let tokens = DesignTokens::builtin().unwrap();
    let settings = easylabs_egui_kit::ThemeSettings {
        text_size: TextSize::new(85).unwrap(),
        ..test_settings(ThemeKind::Dark, Scale::default())
    };
    let fonts = easylabs_egui_kit::FontSizes::resolve(&tokens.typography, settings.text_size);
    assert!(fonts.body >= easylabs_theme::MIN_BODY_PX);
    for size in [
        fonts.small,
        fonts.button,
        fonts.heading,
        fonts.title,
        fonts.mono,
    ] {
        assert!(size >= easylabs_theme::MIN_TEXT_PX, "{size}");
    }
}
