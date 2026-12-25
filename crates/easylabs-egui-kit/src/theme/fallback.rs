//! A look made from egui's own style, for drawing before the design values are applied.

use super::{FontSizes, KitTheme, Metrics, ROLE_COUNT, TITLE_STYLE};
use crate::ThemeSettings;
use easylabs_theme::{Role, Scale, ThemeKind};
use egui::{Color32, Style, TextStyle, Visuals};

impl KitTheme {
    /// A look that reads every colour and length from `style`. Used only when no design
    /// values are applied; it keeps the building blocks drawable, it is not a design.
    pub(super) fn from_style(style: &Style) -> Self {
        let visuals = &style.visuals;
        let mut colors = [Color32::TRANSPARENT; ROLE_COUNT];
        for &role in Role::ALL {
            if let Some(slot) = colors.get_mut(role as usize) {
                *slot = color_of(role, visuals);
            }
        }
        let kind = if visuals.dark_mode {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        Self {
            settings: ThemeSettings::new(kind, Scale::default()),
            dark: visuals.dark_mode,
            metrics: metrics_of(style),
            fonts: fonts_of(style),
            colors,
            plot_series: vec![visuals.selection.stroke.color, visuals.hyperlink_color],
        }
    }
}

/// The colour egui's style uses for the job of `role`.
fn color_of(role: Role, visuals: &Visuals) -> Color32 {
    let widgets = &visuals.widgets;
    match role {
        Role::WindowBg | Role::PaneBg | Role::CanvasBg | Role::NodeBg => visuals.panel_fill,
        Role::HeaderBg | Role::NodeHeaderBg => visuals.faint_bg_color,
        Role::InsetBg => visuals.extreme_bg_color,
        Role::RaisedBg => visuals.window_fill,
        Role::HoverBg => widgets.hovered.weak_bg_fill,
        Role::Border | Role::CanvasGrid | Role::NodeBorder => {
            widgets.noninteractive.bg_stroke.color
        }
        Role::BorderStrong => visuals.window_stroke.color,
        Role::Text | Role::Wire | Role::PortWired => visuals.text_color(),
        Role::TextMuted | Role::TextDisabled | Role::PortOpen => visuals.weak_text_color(),
        Role::TextOnAccent => widgets.active.fg_stroke.color,
        Role::Accent | Role::FocusRing | Role::NodeSelected | Role::WireSelected => {
            visuals.selection.stroke.color
        }
        Role::AccentMuted | Role::SelectionBg => visuals.selection.bg_fill,
        Role::Success | Role::Info | Role::PortBatch => visuals.hyperlink_color,
        Role::Warning => visuals.warn_fg_color,
        Role::Danger | Role::WireInvalid => visuals.error_fg_color,
    }
}

/// Lengths derived from egui's spacing and line widths.
fn metrics_of(style: &Style) -> Metrics {
    let unit = style.spacing.item_spacing.x;
    let widgets = &style.visuals.widgets;
    let interactive = style.spacing.interact_size.y;
    let focus = style
        .visuals
        .selection
        .stroke
        .width
        .max(widgets.hovered.bg_stroke.width);
    Metrics {
        gap_xs: unit / 2.0,
        gap_s: unit,
        gap_m: unit * 1.5,
        gap_l: unit * 2.0,
        gap_xl: unit * 3.0,
        pane_padding: unit * 1.5,
        item_gap: unit,
        min_interactive: interactive,
        header_height: interactive,
        radius_s: widgets.inactive.corner_radius.average(),
        radius_m: style.visuals.menu_corner_radius.average(),
        radius_l: style.visuals.window_corner_radius.average(),
        hairline: widgets.noninteractive.bg_stroke.width,
        stroke: widgets.hovered.bg_stroke.width,
        strong_stroke: widgets.active.bg_stroke.width,
        focus_width: focus,
        focus_gap: focus,
        stripe_width: unit / 2.0,
        progress_height: unit,
        animation_seconds: style.animation_time,
    }
}

/// Type sizes from egui's text styles.
fn fonts_of(style: &Style) -> FontSizes {
    let size = |text_style: TextStyle| text_style.resolve(style).size;
    let heading = size(TextStyle::Heading);
    FontSizes {
        small: size(TextStyle::Small),
        body: size(TextStyle::Body),
        button: size(TextStyle::Button),
        heading,
        title: style
            .text_styles
            .get(&TextStyle::Name(TITLE_STYLE.into()))
            .map_or(heading, |font| font.size),
        mono: size(TextStyle::Monospace),
    }
}
