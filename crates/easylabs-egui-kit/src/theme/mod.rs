//! The design values as an egui theme.
//!
//! This module is the only place of the crate that holds colours and lengths: everything
//! else asks the [`KitTheme`] for a [`Role`] or a field of [`Metrics`].
//!
//! [`apply_theme_settings`] turns [`DesignTokens`] and the user's [`ThemeSettings`] into
//! egui's `Style` and zoom factor, and keeps both in the context, where [`theme`] and
//! [`tokens`] find them. It is meant for the start and for each change of a setting; called
//! with what is already applied, it does nothing.

mod fallback;
pub mod fit;
mod fonts;
pub(crate) mod icon_shapes;
mod metrics;
pub mod proportions;
mod settings;
mod shades;
pub(crate) mod sign_shapes;
mod style;

pub use fonts::install_fonts;
pub use metrics::{FontSizes, Metrics};
pub use settings::{CornerRounding, Density, TextSize, ThemeSettings};
pub(crate) use style::style_slider;

use easylabs_theme::{DesignTokens, Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::widget_style::ButtonStyle;
use egui::{Color32, Context, CornerRadius, Id, Margin, Theme, Ui};
use std::sync::Arc;

/// The name of the egui text style for page titles: `TextStyle::Name(TITLE_STYLE.into())`.
pub const TITLE_STYLE: &str = "easylabs.title";

/// The number of colour roles of a palette.
const ROLE_COUNT: usize = Role::ALL.len();

/// The key of the applied theme in the data of the context.
fn applied_key() -> Id {
    Id::unique("easylabs_egui_kit.theme")
}

/// The design values and the settings in force, as kept in the context.
#[derive(Debug)]
struct Applied {
    /// The design values as given.
    tokens: Arc<DesignTokens>,
    /// The look made from them under the settings.
    theme: Arc<KitTheme>,
}

/// The look of the interface in force: colours by role, lengths and type sizes, ready to
/// draw with.
#[derive(Debug, Clone, PartialEq)]
pub struct KitTheme {
    /// The settings the look was made for.
    settings: ThemeSettings,
    /// Whether the surfaces are dark.
    dark: bool,
    /// The lengths.
    metrics: Metrics,
    /// The type sizes.
    fonts: FontSizes,
    /// The colour of each role, indexed by the role.
    colors: [Color32; ROLE_COUNT],
    /// The colours of diagram series.
    plot_series: Vec<Color32>,
}

impl KitTheme {
    /// The look of `tokens` under `settings`.
    pub fn new(tokens: &DesignTokens, settings: &ThemeSettings) -> Self {
        let palette = tokens.palette(settings.kind);
        let mut colors = [Color32::TRANSPARENT; ROLE_COUNT];
        for &role in Role::ALL {
            if let Some(slot) = colors.get_mut(role as usize) {
                *slot = to_color32(palette.color(role));
            }
        }
        let black = Rgba8::rgb(0, 0, 0);
        let white = Rgba8::rgb(255, 255, 255);
        Self {
            settings: *settings,
            // A window closer to black than to white is a dark theme.
            dark: contrast_ratio(palette.window_bg, black)
                < contrast_ratio(palette.window_bg, white),
            metrics: Metrics::resolve(tokens, settings),
            fonts: FontSizes::resolve(&tokens.typography, settings.text_size),
            colors,
            plot_series: palette
                .plot_series
                .iter()
                .copied()
                .map(to_color32)
                .collect(),
        }
    }

    /// The settings this look was made for.
    pub fn settings(&self) -> &ThemeSettings {
        &self.settings
    }

    /// Whether the surfaces are dark and the text light.
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// Whether controls and windows are set apart by strong lines instead of soft fills and
    /// shadows: in high contrast.
    pub fn outlines(&self) -> bool {
        self.settings.kind == ThemeKind::HighContrast
    }

    /// The lengths.
    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// How far from the edge of a scroll area its content fades out where it goes on behind that
    /// edge. A row cut in half looks broken; one that fades says that there is more. In high
    /// contrast it is 0: nothing there is paler than it has to be.
    pub fn scroll_fade(&self) -> f32 {
        if self.outlines() {
            0.0
        } else {
            1.5 * self.metrics.gap_l
        }
    }

    /// The type sizes.
    pub fn fonts(&self) -> &FontSizes {
        &self.fonts
    }

    /// The colour of `role`.
    pub fn color(&self, role: Role) -> Color32 {
        self.colors
            .get(role as usize)
            .copied()
            .unwrap_or(Color32::TRANSPARENT)
    }

    /// The colours of the series of a diagram, in the order they are used.
    pub fn plot_series(&self) -> &[Color32] {
        &self.plot_series
    }

    /// A corner radius of `radius` points, for egui.
    pub fn corner(&self, radius: f32) -> CornerRadius {
        CornerRadius::same(to_u8(radius))
    }

    /// An even margin of `length` points, for egui.
    pub fn margin(&self, length: f32) -> Margin {
        Margin::same(to_i8(length))
    }

    /// A margin of `x` points left and right and `y` points above and below, for egui.
    pub fn margin_xy(&self, x: f32, y: f32) -> Margin {
        Margin::symmetric(to_i8(x), to_i8(y))
    }
}

/// A design colour as egui's colour.
pub fn to_color32(color: Rgba8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
}

/// A length as egui's whole-point radius.
fn to_u8(length: f32) -> u8 {
    length.round().clamp(0.0, f32::from(u8::MAX)) as u8
}

/// A length as egui's whole-point margin.
fn to_i8(length: f32) -> i8 {
    length.round().clamp(0.0, f32::from(i8::MAX)) as i8
}

/// Applies `tokens` as `kind` at `scale`, with everything else as the design values give
/// it. See [`apply_theme_settings`].
pub fn apply_theme(ctx: &Context, tokens: &DesignTokens, kind: ThemeKind, scale: Scale) {
    apply_theme_settings(ctx, tokens, &ThemeSettings::new(kind, scale));
}

/// Applies `tokens` under `settings`: egui's style (colours by role, spacing, corner radii,
/// text styles, motion) for both of egui's light and dark slots, egui's theme, and the zoom
/// factor of the scale. Keeps the values in the context for [`theme`] and [`tokens`], and
/// starts the kit's end-of-frame work (focus ring, announcements).
///
/// Takes effect from the next frame, which it asks for. Returns `false`, and does nothing,
/// when exactly these values are applied already; so a call with unchanged settings costs a
/// comparison and no frame.
pub fn apply_theme_settings(
    ctx: &Context,
    tokens: &DesignTokens,
    settings: &ThemeSettings,
) -> bool {
    let unchanged = ctx
        .data(|data| data.get_temp::<Arc<Applied>>(applied_key()))
        .is_some_and(|applied| applied.theme.settings == *settings && *applied.tokens == *tokens);
    if unchanged {
        return false;
    }
    let theme = KitTheme::new(tokens, settings);
    let style = Arc::new(style::build(&ctx.global_style(), &theme));
    ctx.set_style_of(Theme::Dark, Arc::clone(&style));
    ctx.set_style_of(Theme::Light, style);
    // The one part of the look that a style has no value for: the edges of the buttons.
    ctx.replace_widget_theme::<ButtonStyle>(style::Buttons::new(&theme));
    ctx.set_theme(if theme.dark {
        Theme::Dark
    } else {
        Theme::Light
    });
    ctx.set_zoom_factor(settings.scale.factor());
    let applied = Arc::new(Applied {
        tokens: Arc::new(tokens.clone()),
        theme: Arc::new(theme),
    });
    ctx.data_mut(|data| data.insert_temp(applied_key(), applied));
    crate::plugin::install(ctx);
    ctx.request_repaint();
    true
}

/// The look in force for `ui`. See [`theme_of`].
pub fn theme(ui: &Ui) -> Arc<KitTheme> {
    theme_of(ui.ctx())
}

/// The look in force in `ctx`. Before [`apply_theme_settings`] it is made from egui's own
/// style, so drawing never fails for want of a theme.
pub fn theme_of(ctx: &Context) -> Arc<KitTheme> {
    ctx.data(|data| data.get_temp::<Arc<Applied>>(applied_key()))
        .map_or_else(
            || Arc::new(KitTheme::from_style(&ctx.global_style())),
            |applied| Arc::clone(&applied.theme),
        )
}

/// The design values in force, or `None` before [`apply_theme_settings`].
pub fn tokens(ui: &Ui) -> Option<Arc<DesignTokens>> {
    ui.ctx()
        .data(|data| data.get_temp::<Arc<Applied>>(applied_key()))
        .map(|applied| Arc::clone(&applied.tokens))
}
