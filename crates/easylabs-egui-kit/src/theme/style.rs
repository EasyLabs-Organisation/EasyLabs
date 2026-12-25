//! egui's `Style` from a [`KitTheme`]: which role colours which part of egui.
//!
//! The light and the dark look are soft: a button is a quiet fill without an edge, and a window
//! or a menu stands out by its shadow and a fine line. What takes a value (fields, boxes,
//! numbers) keeps an edge of 3 : 1, so that it is found. In high contrast every control and every
//! window has a strong line, and nothing throws a shadow.

use super::{KitTheme, TITLE_STYLE};
use easylabs_theme::Role;
use egui::class::HasClasses as _;
use egui::style::{
    HandleShape, ScrollAnimation, ScrollFadeStyle, ScrollStyle, Selection, WidgetVisuals, Widgets,
};
use egui::theme::{DefaultStyle, StyleProvider};
use egui::widget_style::{ButtonStyle, StyleArgs};
use egui::{Color32, DragValue, FontId, Shadow, Stroke, Style, TextStyle, Visuals, vec2};
use std::collections::BTreeMap;

/// How much of the fill of a button under the pointer a button at rest shows. It lets the
/// surface below through, so a button is as quiet on a card as on the page.
const BUTTON_AT_REST: f32 = 0.6;

/// `base` with the colours, spacing, text styles and motion of `theme`. Settings of `base`
/// that the theme does not own (interaction, debugging) are kept.
pub(super) fn build(base: &Style, theme: &KitTheme) -> Style {
    let metrics = theme.metrics();
    let mut style = base.clone();
    style.visuals = visuals(theme);
    style.text_styles = text_styles(theme);

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(metrics.item_gap, metrics.item_gap);
    spacing.button_padding = vec2(metrics.gap_s * 1.5, metrics.gap_xs);
    spacing.interact_size = vec2(
        spacing.interact_size.x.max(metrics.min_interactive),
        metrics.min_interactive,
    );
    spacing.indent = metrics.gap_l;
    // Between the mark of a radio button or a check box and its text. With the 4 points of egui
    // the mark reads as the first letter of the text.
    spacing.icon_spacing = metrics.gap_xs * 1.5;
    spacing.window_margin = theme.margin(metrics.gap_m);
    spacing.menu_margin = theme.margin(metrics.gap_s);
    spacing.slider_rail_height = metrics.gap_xs;
    spacing.scroll = ScrollStyle {
        fade: ScrollFadeStyle {
            strength: if theme.scroll_fade() > 0.0 { 1.0 } else { 0.0 },
            size: theme.scroll_fade(),
        },
        ..scroll_bars(spacing.scroll)
    };

    let reduce = theme.settings().reduce_motion;
    style.animation_time = metrics.animation_seconds;
    style.scroll_animation = if reduce {
        ScrollAnimation::none()
    } else {
        base.scroll_animation
    };
    style.visuals.text_cursor.blink = !reduce;
    style
}

/// Scroll bars that are seen wherever there is something to scroll: thin at rest, wider under
/// the pointer.
///
/// A bar has the room of its full width, and only while it is there. So it covers nothing, and
/// nothing moves when the pointer reaches it.
fn scroll_bars(base: ScrollStyle) -> ScrollStyle {
    const AT_REST: f32 = 5.0;
    const UNDER_THE_POINTER: f32 = 9.0;
    const FROM_THE_EDGE: f32 = 1.0;
    ScrollStyle {
        floating: true,
        bar_width: UNDER_THE_POINTER,
        bar_outer_margin: FROM_THE_EDGE,
        floating_width: AT_REST,
        floating_allocated_width: UNDER_THE_POINTER + FROM_THE_EDGE,
        // The colour of the text. Half of it holds 3 : 1 against every surface.
        foreground_color: true,
        dormant_handle_opacity: 0.5,
        active_handle_opacity: 0.6,
        interact_handle_opacity: 0.8,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 1.0,
        ..base
    }
}

/// One text style per kind of text of the design.
fn text_styles(theme: &KitTheme) -> BTreeMap<TextStyle, FontId> {
    let fonts = theme.fonts();
    BTreeMap::from([
        (TextStyle::Small, FontId::proportional(fonts.small)),
        (TextStyle::Body, FontId::proportional(fonts.body)),
        (TextStyle::Button, FontId::proportional(fonts.button)),
        (TextStyle::Heading, FontId::proportional(fonts.heading)),
        (TextStyle::Monospace, FontId::monospace(fonts.mono)),
        (
            TextStyle::Name(TITLE_STYLE.into()),
            FontId::proportional(fonts.title),
        ),
    ])
}

/// The colours of egui by role.
fn visuals(theme: &KitTheme) -> Visuals {
    let metrics = theme.metrics();
    let outlines = theme.outlines();
    let color = |role| theme.color(role);
    let mut visuals = if theme.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = theme.is_dark();
    visuals.weak_text_color = Some(color(Role::TextMuted));
    visuals.hyperlink_color = color(Role::Accent);
    visuals.faint_bg_color = color(Role::HeaderBg);
    visuals.extreme_bg_color = color(Role::InsetBg);
    visuals.text_edit_bg_color = Some(color(Role::InsetBg));
    visuals.code_bg_color = color(Role::InsetBg);
    visuals.warn_fg_color = color(Role::Warning);
    visuals.error_fg_color = color(Role::Danger);
    visuals.panel_fill = color(Role::PaneBg);
    visuals.window_fill = color(Role::RaisedBg);
    visuals.window_stroke = Stroke::new(
        metrics.hairline,
        color(if outlines {
            Role::BorderStrong
        } else {
            Role::Border
        }),
    );
    visuals.window_corner_radius = theme.corner(metrics.radius_l);
    visuals.menu_corner_radius = theme.corner(metrics.radius_l);
    visuals.window_shadow = window_shadow(theme);
    visuals.popup_shadow = menu_shadow(theme);
    // A bar of another colour at the top of the front window is one more line to look at.
    visuals.window_highlight_topmost = outlines;
    // The room to the left already says what belongs to a section that is folded out.
    visuals.indent_has_left_vline = outlines;
    // The edge of the field that is typed in, and the text of a chosen entry. A whole number of
    // points: egui rounds what a wider edge takes from the padding, and half a point would move
    // the text.
    visuals.selection = Selection {
        bg_fill: color(Role::SelectionBg),
        stroke: Stroke::new(
            metrics.focus_width,
            color(if outlines { Role::Text } else { Role::Accent }),
        ),
    };
    visuals.text_cursor.stroke = Stroke::new(metrics.focus_width, color(Role::Text));
    visuals.handle_shape = HandleShape::Circle;
    visuals.widgets = widgets(theme);
    visuals
}

/// The soft shadow of a window. In high contrast there is none: a strong line sets it apart.
fn window_shadow(theme: &KitTheme) -> Shadow {
    if theme.outlines() {
        return Shadow::NONE;
    }
    Shadow {
        offset: [0, 8],
        blur: 32,
        spread: 0,
        color: shade(theme),
    }
}

/// The soft shadow of a menu, a list or a hint. It lies closer to the page than a window.
fn menu_shadow(theme: &KitTheme) -> Shadow {
    if theme.outlines() {
        return Shadow::NONE;
    }
    Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: shade(theme),
    }
}

/// The colour of a shadow. A dark page swallows most of it, so it is stronger there.
fn shade(theme: &KitTheme) -> Color32 {
    Color32::from_black_alpha(if theme.is_dark() { 112 } else { 32 })
}

/// The look of controls in each state. Text is always `text`; a pressed control and the one with
/// the keyboard focus are filled with the quiet accent.
///
/// `weak_bg_fill` is what a button is filled with, `bg_fill` a box and a radio button. The edges
/// are those of what takes a value; [`Buttons`] takes them off the buttons of the soft themes.
fn widgets(theme: &KitTheme) -> Widgets {
    let metrics = theme.metrics();
    let outlines = theme.outlines();
    let color = |role| theme.color(role);
    let corner_radius = theme.corner(metrics.radius_s);
    let state = |fill: Role, edge: Role, mark_width: f32| WidgetVisuals {
        bg_fill: color(fill),
        weak_bg_fill: color(fill),
        // As wide in every state: egui takes the width of the edge off the padding, also of a
        // button that brings an edge of its own.
        bg_stroke: Stroke::new(metrics.hairline, color(edge)),
        corner_radius,
        fg_stroke: Stroke::new(mark_width, color(Role::Text)),
        // egui grows a hovered control by default, which moves its text.
        expansion: 0.0,
    };
    let at_rest = state(Role::RaisedBg, Role::BorderStrong, metrics.hairline);
    let hovered = state(
        Role::HoverBg,
        if outlines {
            Role::BorderStrong
        } else {
            Role::TextMuted
        },
        metrics.stroke,
    );
    Widgets {
        noninteractive: state(Role::PaneBg, Role::Border, metrics.hairline),
        inactive: WidgetVisuals {
            weak_bg_fill: if outlines {
                color(Role::RaisedBg)
            } else {
                color(Role::HoverBg).gamma_multiply(BUTTON_AT_REST)
            },
            ..at_rest
        },
        hovered,
        active: state(Role::AccentMuted, Role::Accent, metrics.stroke),
        open: hovered,
    }
}

/// The look of a slider on top of the style in force: a rail in the strong border colour, its part
/// up to the handle and the handle in the accent. In high contrast the rail is of one colour.
///
/// egui fills a handle at rest with the colour of the rail. The edge of the handle is as wide here
/// as the slider is high, so it covers that fill in every state.
pub(crate) fn style_slider(style: &mut Style, theme: &KitTheme) {
    /// The height of a slider in egui's radii of its handle.
    const RADII: f32 = 2.5;
    /// The width of the handle, in its height.
    const UPRIGHT: f32 = 0.5;
    let metrics = theme.metrics();
    let accent = theme.color(Role::Accent);
    let height = style.spacing.interact_size.y;
    // egui lets the filled part of the rail reach this far beyond the middle of the handle, so it
    // must not be more than half of its width.
    let corner = theme.corner((height / RADII * UPRIGHT).floor());
    let visuals = &mut style.visuals;
    visuals.handle_shape = HandleShape::Rect {
        aspect_ratio: UPRIGHT,
    };
    visuals.slider_trailing_fill = !theme.outlines();
    visuals.selection.bg_fill = accent;
    let widgets = &mut visuals.widgets;
    for (state, larger) in [
        (&mut widgets.inactive, 0.0),
        (&mut widgets.hovered, metrics.hairline),
        (&mut widgets.active, metrics.focus_width),
    ] {
        state.fg_stroke = Stroke::new(height, accent);
        state.corner_radius = corner;
        state.expansion = larger;
    }
    widgets.inactive.bg_fill = theme.color(Role::BorderStrong);
}

/// The buttons of egui, without an edge where the look is soft.
///
/// egui draws a button and what takes a value (a field, a box, a radio button) with one and the
/// same edge. The latter needs it to be found, a filled button does not. So the edge stays in the
/// style, and is taken off the buttons here. Everything else is what egui makes of the style in
/// force: the sizes, what the classes of a button ask for (chosen, small, without a frame), and
/// after it the fill and the edge a button brings itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Buttons {
    /// Whether every button keeps its edge.
    outlines: bool,
}

impl Buttons {
    /// The buttons of `theme`.
    pub(super) fn new(theme: &KitTheme) -> Self {
        Self {
            outlines: theme.outlines(),
        }
    }
}

impl StyleProvider<ButtonStyle> for Buttons {
    fn style(&mut self, args: &StyleArgs<'_>) -> ButtonStyle {
        let mut button =
            <DefaultStyle as StyleProvider<ButtonStyle>>::style(&mut DefaultStyle, args);
        if self.outlines {
            return button;
        }
        let frame = &mut button.atom_layout.frame;
        if args.classes.has_class(&DragValue::CLASS) {
            // A number to drag or to type over: it looks like the field it becomes.
            if frame.fill != Color32::TRANSPARENT {
                frame.fill = args.style.visuals.text_edit_bg_color();
            }
        } else {
            // The padding gets the width of the edge, so a button is as large as one with an edge.
            *frame = frame.apply_stroke_and_expansion_without_layout_shift(Stroke::NONE, 0.0);
        }
        button
    }
}
