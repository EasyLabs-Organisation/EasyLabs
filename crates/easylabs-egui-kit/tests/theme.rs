//! The design values turned into an egui theme: colours by role, sizes, text, and the
//! user's settings (theme, scale, density, corners, text size, motion).

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{
    assert_idle, harness_with_settings, harness_with_theme, test_settings,
};
use easylabs_egui_kit::{
    CornerRounding, Density, FontSizes, Metrics, TITLE_STYLE, TextSize, ThemeSettings, apply_theme,
    apply_theme_settings, primary_button, theme_of, to_color32, tokens,
};
use easylabs_theme::{DesignTokens, MIN_INTERACTIVE_PX, Role, Scale, ThemeKind};
use egui::accesskit::Role as A11yRole;
use egui::{FontFamily, TextStyle};
use egui_kittest::kittest::Queryable as _;

fn builtin() -> DesignTokens {
    DesignTokens::builtin().unwrap_or_else(|error| panic!("built-in tokens: {error}"))
}

fn scale(percent: u16) -> Scale {
    Scale::new(percent).unwrap_or_else(|error| panic!("scale {percent}: {error}"))
}

#[test]
fn high_contrast_sets_the_colours_of_the_roles() {
    let tokens = builtin();
    let palette = tokens.palette(ThemeKind::HighContrast);
    let ctx = egui::Context::default();
    apply_theme(&ctx, &tokens, ThemeKind::HighContrast, Scale::default());

    let style = ctx.global_style();
    let visuals = &style.visuals;
    let role = |role: Role| to_color32(palette.color(role));
    assert!(
        visuals.dark_mode,
        "the high contrast palette is light on black"
    );
    assert_eq!(visuals.panel_fill, role(Role::PaneBg));
    assert_eq!(visuals.window_fill, role(Role::RaisedBg));
    assert_eq!(visuals.extreme_bg_color, role(Role::InsetBg));
    assert_eq!(visuals.code_bg_color, role(Role::InsetBg));
    assert_eq!(visuals.faint_bg_color, role(Role::HeaderBg));
    assert_eq!(visuals.hyperlink_color, role(Role::Accent));
    assert_eq!(visuals.weak_text_color, Some(role(Role::TextMuted)));
    assert_eq!(visuals.warn_fg_color, role(Role::Warning));
    assert_eq!(visuals.error_fg_color, role(Role::Danger));
    assert_eq!(visuals.selection.bg_fill, role(Role::SelectionBg));
    assert_eq!(visuals.window_stroke.color, role(Role::BorderStrong));
    assert_eq!(
        visuals.widgets.noninteractive.fg_stroke.color,
        role(Role::Text)
    );
    assert_eq!(
        visuals.widgets.noninteractive.bg_stroke.color,
        role(Role::Border)
    );
    assert_eq!(visuals.widgets.inactive.fg_stroke.color, role(Role::Text));
    assert_eq!(visuals.widgets.inactive.weak_bg_fill, role(Role::RaisedBg));
    assert_eq!(
        visuals.widgets.inactive.bg_stroke.color,
        role(Role::BorderStrong)
    );
    assert_eq!(visuals.widgets.hovered.weak_bg_fill, role(Role::HoverBg));
    assert_eq!(visuals.widgets.active.bg_stroke.color, role(Role::Accent));

    // Every role of the palette is reachable through the applied theme.
    let applied = theme_of(&ctx);
    for &each in Role::ALL {
        assert_eq!(applied.color(each), role(each), "role {each}");
    }
    let series: Vec<_> = palette
        .plot_series
        .iter()
        .copied()
        .map(to_color32)
        .collect();
    assert_eq!(applied.plot_series(), series.as_slice());
}

#[test]
fn light_is_light_and_dark_is_dark() {
    let tokens = builtin();
    let ctx = egui::Context::default();
    apply_theme(&ctx, &tokens, ThemeKind::Light, Scale::default());
    assert!(!ctx.global_style().visuals.dark_mode);
    assert_eq!(ctx.theme(), egui::Theme::Light);
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        to_color32(tokens.palette(ThemeKind::Light).pane_bg)
    );

    apply_theme(&ctx, &tokens, ThemeKind::Dark, Scale::default());
    assert!(ctx.global_style().visuals.dark_mode);
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    // Both egui styles carry the chosen theme, so a system switch between light and dark
    // cannot bring egui's own colours back.
    assert_eq!(
        ctx.style_of(egui::Theme::Light).visuals.panel_fill,
        to_color32(tokens.palette(ThemeKind::Dark).pane_bg)
    );
}

#[test]
fn the_theme_switches_at_run_time_without_a_restart() {
    let tokens = builtin();
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        primary_button(ui, "Train");
    });
    let dark_bg = to_color32(tokens.palette(ThemeKind::Dark).pane_bg);
    assert_eq!(harness.ctx.global_style().visuals.panel_fill, dark_bg);

    let light = test_settings(ThemeKind::Light, Scale::default());
    assert!(apply_theme_settings(&harness.ctx, &tokens, &light));
    harness.run();
    let light_bg = to_color32(tokens.palette(ThemeKind::Light).pane_bg);
    assert_eq!(harness.ctx.global_style().visuals.panel_fill, light_bg);
    assert_eq!(theme_of(&harness.ctx).settings().kind, ThemeKind::Light);

    // The same settings again change nothing and ask for no new frame: it is safe to call
    // the function with unchanged settings.
    assert!(!apply_theme_settings(&harness.ctx, &tokens, &light));
    assert_idle(&mut harness);
}

#[test]
fn scale_200_percent_draws_everything_twice_as_large() {
    let button_height = |percent: u16| {
        let harness = harness_with_theme(ThemeKind::Dark, scale(percent), SMALL, (), |ui, ()| {
            primary_button(ui, "Train");
        });
        assert!((harness.ctx.zoom_factor() - f32::from(percent) / 100.0).abs() < 1e-6);
        // `rect` is in points; the screen shows pixels.
        let points = harness
            .get_by_role_and_label(A11yRole::Button, "Train")
            .rect()
            .height();
        points * harness.ctx.pixels_per_point()
    };
    let normal = button_height(100);
    let doubled = button_height(200);
    assert!(
        (doubled - 2.0 * normal).abs() < 1.0,
        "100 %: {normal} px, 200 %: {doubled} px"
    );
}

#[test]
fn text_styles_follow_the_typography() {
    let tokens = builtin();
    let ctx = egui::Context::default();
    apply_theme(&ctx, &tokens, ThemeKind::Dark, Scale::default());
    let style = ctx.global_style();
    let size = |text_style: TextStyle| {
        style
            .text_styles
            .get(&text_style)
            .unwrap_or_else(|| panic!("{text_style:?} is not set"))
            .clone()
    };
    let typography = &tokens.typography;
    assert_eq!(size(TextStyle::Body).size, typography.body.size);
    assert_eq!(size(TextStyle::Small).size, typography.small.size);
    assert_eq!(size(TextStyle::Button).size, typography.button.size);
    assert_eq!(size(TextStyle::Heading).size, typography.heading.size);
    assert_eq!(size(TextStyle::Monospace).size, typography.mono.size);
    assert_eq!(size(TextStyle::Monospace).family, FontFamily::Monospace);
    assert_eq!(
        size(TextStyle::Name(TITLE_STYLE.into())).size,
        typography.title.size
    );
}

#[test]
fn density_corners_and_text_size_are_inputs() {
    let tokens = builtin();
    let standard = ThemeSettings::new(ThemeKind::Dark, Scale::default());
    let compact = ThemeSettings {
        density: Density::COMPACT,
        ..standard
    };
    let comfortable = ThemeSettings {
        density: Density::COMFORTABLE,
        ..standard
    };
    let base = Metrics::resolve(&tokens, &standard);
    let small = Metrics::resolve(&tokens, &compact);
    let large = Metrics::resolve(&tokens, &comfortable);
    assert_eq!(base.pane_padding, tokens.spacing.pane_padding);
    assert!(small.pane_padding < base.pane_padding && base.pane_padding < large.pane_padding);
    assert!(small.item_gap < base.item_gap && base.item_gap < large.item_gap);
    assert!(small.min_interactive <= base.min_interactive);
    // However dense: nothing clickable drops below the minimum of the design rules.
    let densest = ThemeSettings {
        density: Density::new(Density::MIN).unwrap_or_else(|error| panic!("{error}")),
        ..standard
    };
    assert!(Metrics::resolve(&tokens, &densest).min_interactive >= MIN_INTERACTIVE_PX);

    let square = ThemeSettings {
        corners: CornerRounding::SQUARE,
        ..standard
    };
    assert_eq!(Metrics::resolve(&tokens, &square).radius_m, 0.0);
    assert_eq!(base.radius_m, tokens.radius.m);
    let round = ThemeSettings {
        corners: CornerRounding::ROUND,
        ..standard
    };
    assert!(Metrics::resolve(&tokens, &round).radius_m > base.radius_m);

    let larger = TextSize::new(150).unwrap_or_else(|error| panic!("{error}"));
    let sizes = FontSizes::resolve(&tokens.typography, larger);
    assert_eq!(sizes.body, tokens.typography.body.size * 1.5);
    assert_eq!(sizes.mono, tokens.typography.mono.size * 1.5);

    // And they reach egui.
    let ctx = egui::Context::default();
    let settings = ThemeSettings {
        density: Density::COMPACT,
        corners: CornerRounding::SQUARE,
        text_size: larger,
        ..standard
    };
    apply_theme_settings(&ctx, &tokens, &settings);
    let style = ctx.global_style();
    let metrics = Metrics::resolve(&tokens, &settings);
    assert_eq!(style.spacing.interact_size.y, metrics.min_interactive);
    assert_eq!(style.spacing.item_spacing.x, metrics.item_gap);
    assert_eq!(
        style.visuals.widgets.inactive.corner_radius,
        egui::CornerRadius::ZERO
    );
    assert_eq!(
        style
            .text_styles
            .get(&TextStyle::Body)
            .map(|font| font.size),
        Some(sizes.body)
    );
}

#[test]
fn settings_outside_their_range_are_refused() {
    for (refused, code) in [
        (Density::new(Density::MIN - 1).err(), "EL-KIT-001"),
        (Density::new(Density::MAX + 1).err(), "EL-KIT-001"),
        (
            CornerRounding::new(CornerRounding::MAX + 1).err(),
            "EL-KIT-001",
        ),
        (TextSize::new(TextSize::MIN - 1).err(), "EL-KIT-001"),
        (TextSize::new(TextSize::MAX + 1).err(), "EL-KIT-001"),
    ] {
        let error = refused.unwrap_or_else(|| panic!("a value outside the range was taken"));
        assert_eq!(error.code(), code);
    }
    for percent in [Density::MIN, 100, Density::MAX] {
        assert!(Density::new(percent).is_ok());
    }
    assert!(CornerRounding::new(CornerRounding::MIN).is_ok());
    assert!(TextSize::new(TextSize::MAX).is_ok());
    assert_eq!(Density::default(), Density::STANDARD);
    assert_eq!(CornerRounding::default(), CornerRounding::STANDARD);
    assert_eq!(TextSize::default().percent(), 100);
}

#[test]
fn motion_follows_the_tokens_unless_reduced() {
    let tokens = builtin();
    let ctx = egui::Context::default();
    let mut settings = ThemeSettings::new(ThemeKind::Dark, Scale::default());
    apply_theme_settings(&ctx, &tokens, &settings);
    assert_eq!(
        ctx.global_style().animation_time,
        tokens.motion.animation_seconds
    );
    assert!(ctx.global_style().visuals.text_cursor.blink);

    settings.reduce_motion = true;
    apply_theme_settings(&ctx, &tokens, &settings);
    assert_eq!(ctx.global_style().animation_time, 0.0);
    assert!(!ctx.global_style().visuals.text_cursor.blink);
}

#[test]
fn the_tokens_live_in_the_context() {
    let design = builtin();
    let ctx = egui::Context::default();
    let mut before = None;
    let mut after = None;
    // Without a window nobody uploads the textures of a frame; egui wants that said.
    ctx.run_ui(egui::RawInput::default(), |ui| before = Some(tokens(ui)))
        .textures_delta
        .clear();
    apply_theme(&ctx, &design, ThemeKind::Dark, Scale::default());
    ctx.run_ui(egui::RawInput::default(), |ui| after = Some(tokens(ui)))
        .textures_delta
        .clear();
    assert_eq!(before, Some(None), "no tokens before the theme is applied");
    assert_eq!(after.flatten().as_deref(), Some(&design));
}

#[test]
fn a_context_without_a_theme_still_has_one() {
    // Drawing before `apply_theme` must not fail: the kit falls back to egui's own look.
    let ctx = egui::Context::default();
    let fallback = theme_of(&ctx);
    assert_eq!(
        fallback.color(Role::PaneBg),
        ctx.global_style().visuals.panel_fill
    );
    assert!(fallback.metrics().min_interactive > 0.0);
    assert!(fallback.metrics().focus_width > 0.0);
}

#[test]
fn a_harness_with_settings_applies_all_of_them() {
    let settings = ThemeSettings {
        density: Density::COMPACT,
        ..test_settings(ThemeKind::Light, scale(150))
    };
    let harness = harness_with_settings(settings, SMALL, (), |ui, ()| {
        primary_button(ui, "Train");
    });
    assert_eq!(*theme_of(&harness.ctx).settings(), settings);
    assert!((harness.ctx.zoom_factor() - 1.5).abs() < 1e-6);
    assert_eq!(harness.ctx.global_style().animation_time, 0.0);
}
