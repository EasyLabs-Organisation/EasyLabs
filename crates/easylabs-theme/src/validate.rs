//! The check of a whole set of design values against the rules of the crate.

use crate::{
    CONTRAST_RULES, DesignTokens, FontFamilies, FontRole, FontSource, MIN_BODY_PX,
    MIN_INTERACTIVE_PX, MIN_PLOT_SERIES, NON_TEXT_MIN_HIGH_CONTRAST, PLOT_SERIES_MIN, Palette,
    Role, ThemeKind, TokenFault, color::contrast,
};

/// How small a length may be.
#[derive(Clone, Copy)]
enum Floor {
    /// Zero is allowed: a distance, a radius, a duration.
    Zero,
    /// A size that has to exist.
    Positive,
}

impl DesignTokens {
    /// Checks the values against every rule of the crate and lists what is broken; an empty
    /// list means the design is acceptable.
    ///
    /// The rules are [`CONTRAST_RULES`], the series of the diagrams ([`MIN_PLOT_SERIES`] colours,
    /// each at [`PLOT_SERIES_MIN`] on `pane_bg`), the floors [`MIN_INTERACTIVE_PX`] and
    /// [`MIN_BODY_PX`], licences and paths of font files, and finite non-negative lengths.
    /// [`DesignTokens::from_toml`] and [`DesignTokens::load`] refuse a file with any fault.
    pub fn validate(&self) -> Vec<TokenFault> {
        let mut faults = Vec::new();
        for theme in ThemeKind::ALL {
            check_palette(theme, self.palette(theme), &mut faults);
        }
        check_lengths(self, &mut faults);
        check_lines(self, &mut faults);
        check_floors(self, &mut faults);
        check_fonts(&self.typography.families, &mut faults);
        faults
    }
}

fn check_palette(theme: ThemeKind, palette: &Palette, faults: &mut Vec<TokenFault>) {
    let mut translucent: Vec<Role> = Vec::new();
    let mut surface_is_translucent = |role: Role, faults: &mut Vec<TokenFault>| {
        if palette.color(role).is_opaque() {
            return false;
        }
        if !translucent.contains(&role) {
            translucent.push(role);
            faults.push(TokenFault::TranslucentBackground { theme, role });
        }
        true
    };
    for rule in CONTRAST_RULES {
        if surface_is_translucent(rule.bg, faults) {
            continue;
        }
        let ratio = contrast(palette.color(rule.fg), palette.color(rule.bg));
        let min = rule.minimum(theme);
        if ratio < f64::from(min) {
            faults.push(TokenFault::Contrast {
                theme,
                fg: rule.fg,
                bg: rule.bg,
                ratio: ratio as f32,
                min,
            });
        }
    }
    let found = palette.plot_series.len();
    if found < MIN_PLOT_SERIES {
        faults.push(TokenFault::TooFewPlotSeries {
            theme,
            found,
            min: MIN_PLOT_SERIES,
        });
    }
    if surface_is_translucent(Role::PaneBg, faults) {
        return;
    }
    // In the high contrast theme a series is a line with meaning, held like one.
    let min = match theme {
        ThemeKind::HighContrast => NON_TEXT_MIN_HIGH_CONTRAST.max(PLOT_SERIES_MIN),
        ThemeKind::Dark | ThemeKind::Light => PLOT_SERIES_MIN,
    };
    for (index, series) in palette.plot_series.iter().enumerate() {
        let ratio = contrast(*series, palette.pane_bg);
        if ratio < f64::from(min) {
            faults.push(TokenFault::PlotSeriesContrast {
                theme,
                index,
                ratio: ratio as f32,
                min,
            });
        }
    }
}

fn check_floors(tokens: &DesignTokens, faults: &mut Vec<TokenFault>) {
    let found = tokens.sizing.min_interactive;
    if found < MIN_INTERACTIVE_PX {
        faults.push(TokenFault::InteractiveTooSmall {
            found,
            min: MIN_INTERACTIVE_PX,
        });
    }
    let found = tokens.typography.body.size;
    if found < MIN_BODY_PX {
        faults.push(TokenFault::BodyTooSmall {
            found,
            min: MIN_BODY_PX,
        });
    }
}

/// Every length of the design with its name and what it may not fall below.
fn lengths(tokens: &DesignTokens) -> Vec<(&'static str, f32, Floor)> {
    use Floor::{Positive, Zero};
    let (spacing, radius, stroke, sizing) = (
        &tokens.spacing,
        &tokens.radius,
        &tokens.stroke,
        &tokens.sizing,
    );
    let typography = &tokens.typography;
    let mut all = vec![
        ("spacing.unit", spacing.unit, Positive),
        ("spacing.xs", spacing.xs, Zero),
        ("spacing.s", spacing.s, Zero),
        ("spacing.m", spacing.m, Zero),
        ("spacing.l", spacing.l, Zero),
        ("spacing.xl", spacing.xl, Zero),
        ("spacing.pane_padding", spacing.pane_padding, Zero),
        ("spacing.item_gap", spacing.item_gap, Zero),
        ("radius.s", radius.s, Zero),
        ("radius.m", radius.m, Zero),
        ("radius.l", radius.l, Zero),
        ("stroke.hairline", stroke.hairline, Positive),
        ("stroke.normal", stroke.normal, Positive),
        ("stroke.strong", stroke.strong, Positive),
        ("stroke.focus", stroke.focus, Positive),
        ("sizing.min_interactive", sizing.min_interactive, Positive),
        ("sizing.header_height", sizing.header_height, Positive),
        ("sizing.tab_bar_height", sizing.tab_bar_height, Positive),
        ("sizing.rail_width", sizing.rail_width, Positive),
        ("sizing.node_min_width", sizing.node_min_width, Positive),
        (
            "sizing.node_header_height",
            sizing.node_header_height,
            Positive,
        ),
        ("sizing.node_row_height", sizing.node_row_height, Positive),
        ("sizing.port_radius", sizing.port_radius, Positive),
        ("sizing.port_hit_radius", sizing.port_hit_radius, Positive),
        ("sizing.wire_width", sizing.wire_width, Positive),
        (
            "sizing.wire_hit_tolerance",
            sizing.wire_hit_tolerance,
            Positive,
        ),
        ("sizing.grid_step", sizing.grid_step, Positive),
        (
            "motion.animation_seconds",
            tokens.motion.animation_seconds,
            Zero,
        ),
    ];
    let roles: [(&str, &str, &FontRole); 6] = [
        (
            "typography.body.size",
            "typography.body.line_height",
            &typography.body,
        ),
        (
            "typography.small.size",
            "typography.small.line_height",
            &typography.small,
        ),
        (
            "typography.button.size",
            "typography.button.line_height",
            &typography.button,
        ),
        (
            "typography.heading.size",
            "typography.heading.line_height",
            &typography.heading,
        ),
        (
            "typography.title.size",
            "typography.title.line_height",
            &typography.title,
        ),
        (
            "typography.mono.size",
            "typography.mono.line_height",
            &typography.mono,
        ),
    ];
    for (size, line_height, role) in roles {
        all.push((size, role.size, Positive));
        all.push((line_height, role.line_height, Positive));
    }
    all
}

/// Every kind of text whose line is lower than its letters.
fn check_lines(tokens: &DesignTokens, faults: &mut Vec<TokenFault>) {
    let typography = &tokens.typography;
    for (field, role) in [
        ("typography.body.line_height", &typography.body),
        ("typography.small.line_height", &typography.small),
        ("typography.button.line_height", &typography.button),
        ("typography.heading.line_height", &typography.heading),
        ("typography.title.line_height", &typography.title),
        ("typography.mono.line_height", &typography.mono),
    ] {
        if role.line_height < role.size {
            faults.push(TokenFault::LineTooLow {
                field,
                size: role.size,
                line_height: role.line_height,
            });
        }
    }
}

fn check_lengths(tokens: &DesignTokens, faults: &mut Vec<TokenFault>) {
    for (field, value, floor) in lengths(tokens) {
        let allowed = value.is_finite()
            && match floor {
                Floor::Zero => value >= 0.0,
                Floor::Positive => value > 0.0,
            };
        if !allowed {
            faults.push(TokenFault::BadNumber { field, value });
        }
    }
}

/// Whether `path` stays inside the folder it is relative to, whichever separator it uses.
fn path_is_inside(path: &str) -> bool {
    let separators = |c: char| c == '/' || c == '\\';
    !path.trim().is_empty()
        && !path.starts_with(separators)
        && !path.contains(':')
        && !path.split(separators).any(|part| part == "..")
}

fn check_fonts(families: &FontFamilies, faults: &mut Vec<TokenFault>) {
    for (family, fonts) in [
        ("proportional", &families.proportional),
        ("monospace", &families.monospace),
    ] {
        if fonts.is_empty() {
            faults.push(TokenFault::EmptyFontFamily { family });
        }
        for (index, font) in fonts.iter().enumerate() {
            let FontSource::File { path, license } = font else {
                continue;
            };
            if license.trim().is_empty() {
                faults.push(TokenFault::FontWithoutLicense { family, index });
            }
            if !path_is_inside(path) {
                faults.push(TokenFault::FontPathUnsafe { family, index });
            }
        }
    }
}
