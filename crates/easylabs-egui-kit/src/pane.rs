//! The pane: a named region with a header, the frame of every area's content.
//!
//! A pane never cuts off what it holds. Whatever its body draws below the end of the pane is
//! reached by scrolling, in a window of any size and at any size of the text.

use crate::display::one_line;
use crate::theme::proportions::{PINNED_LEAVES_CONTROLS, STATUS_MIN_WIDTH_LINES};
use crate::{KitTheme, a11y, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::emath::GuiRounding as _;
use egui::{
    Align, AsIdSalt, CornerRadius, Frame, Label, Layout, Rect, Response, RichText, ScrollArea,
    Stroke, TextStyle, TextWrapMode, Ui, UiBuilder, UiStackInfo, WidgetText, pos2, vec2,
};

/// What the header of a pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Header {
    /// The title and beside it the status.
    Whole,
    /// The status alone, because a tab above the pane shows the title. Without a status there is
    /// no header.
    Status,
    /// Nothing: there is no header.
    Nothing,
}

/// What a [`pane`] drew.
#[derive(Debug, Clone)]
pub struct PaneResponse<R> {
    /// What the body returned.
    pub inner: R,
    /// The region of the pane.
    pub response: Response,
    /// Where the header stands, as far as it is in view. In a low pane it scrolls along with
    /// the body and may be out of view; this is then not positive, as for a pane without one.
    pub header: Rect,
}

/// Fills the space `ui` offers with a pane: a header with `title` on the left and a short, quiet
/// `status` on the right, and below it the body drawn by `add_body`, inset by the pane
/// padding and clipped to the pane. The header has the ground of the pane; in high contrast a
/// line ends it.
///
/// A body taller than the pane scrolls. A body that fits the height it is offered, such as
/// one that ends in a scroll area of its own, looks as it would without that: there is no
/// second scroll bar. The header stays in view while the pane is high enough for a few
/// controls below it; in a lower pane it scrolls along, and the body is offered the whole
/// height of the pane.
///
/// Beside a long title in a narrow pane there may be no room for the status; the header then
/// shows the title alone. For assistive technology the pane is one region named `title`,
/// described by `status`, with its place in the window. `id_salt` tells panes of the same
/// parent apart.
pub fn pane<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    status: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> PaneResponse<R> {
    framed(ui, id_salt, title, status, Header::Whole, add_body)
}

/// As [`pane`], for one that stands below a tab with its `title`: its header does not say the
/// title again. It holds the `status` alone, and without a status there is no header.
pub fn pane_below_tab<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    status: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> PaneResponse<R> {
    framed(ui, id_salt, title, status, Header::Status, add_body)
}

/// As [`pane`], for one whose body begins with a title of its own: there is no header, and the
/// body has its room. For assistive technology it is a region named `title` and described by
/// `status` all the same.
pub fn pane_without_header<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    status: &str,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> PaneResponse<R> {
    framed(ui, id_salt, title, status, Header::Nothing, add_body)
}

/// Draws a pane; `shows` says what its header holds.
fn framed<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    status: &str,
    shows: Header,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> PaneResponse<R> {
    let theme = theme(ui);
    let metrics = *theme.metrics();
    let own_title = (shows == Header::Whole).then_some(title);
    let own_status = if shows == Header::Nothing { "" } else { status };
    let header_height = if own_title.is_none() && own_status.is_empty() {
        0.0
    } else {
        metrics.header_height
    };
    let fill = theme.color(Role::PaneBg);
    let builder = UiBuilder::new()
        .id_salt(id_salt)
        // What scrolls in the pane fades out into its ground, so egui has to know the colour.
        .ui_stack_info(UiStackInfo::default().with_frame(Frame::new().fill(fill)))
        .accessibility_role(A11yRole::Region)
        .accessibility_label(one_line(title));
    let mut header = Rect::NOTHING;
    let scope = ui.scope_builder(builder, |ui| {
        let full = ui.max_rect();
        ui.expand_to_include_rect(full);
        ui.painter().rect_filled(full, CornerRadius::ZERO, fill);
        header = Rect::from_min_size(full.min, vec2(full.width(), header_height));
        let below = Rect::from_min_max(header.left_bottom(), full.max);
        let pinned = below.height() >= PINNED_LEAVES_CONTROLS * metrics.min_interactive;
        if pinned {
            draw_header(ui, &theme, header, own_title, own_status);
        }

        // The body keeps its ids when the header lets go or stays, and with them the
        // keyboard focus and what is folded out.
        let body_id = ui.scope_id().with("easylabs.pane.body");
        let view = if pinned { below } else { full };
        let builder = UiBuilder::new()
            .id_salt("easylabs.pane.view")
            .max_rect(view)
            .layout(Layout::top_down(Align::Min));
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(view.intersect(ui.clip_rect()));
            let at_rest = ui.available_rect_before_wrap().min;
            // The bar of the pane stands in the padding of the body and needs no room beside it.
            // What scrolls inside the body gets the bars of the theme back.
            let bars = ui.spacing().scroll;
            ui.spacing_mut().scroll.floating_allocated_width = 0.0;
            ScrollArea::vertical()
                .id_salt("easylabs.pane.scroll")
                .auto_shrink([false, false])
                // Never higher than the view: its end would be out of reach.
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    ui.spacing_mut().scroll = bars;
                    // How far the content is scrolled, in whole pixels: at rest a body stands
                    // exactly where it would without scrolling.
                    let at_rest = at_rest.round_to_pixels(ui.pixels_per_point()).round_ui();
                    let view = view.translate(ui.max_rect().min - at_rest);
                    let mut top = view.top();
                    if !pinned {
                        let strip = Rect::from_min_size(view.min, header.size());
                        draw_header(ui, &theme, strip, own_title, own_status);
                        ui.expand_to_include_rect(strip);
                        top = strip.bottom();
                        header = strip.intersect(ui.clip_rect());
                    }
                    let start = pos2(view.left(), top);
                    let mut room =
                        Rect::from_min_size(start, view.size()).shrink(metrics.pane_padding);
                    room.max.y = room.max.y.max(room.min.y + metrics.min_interactive);
                    let builder = UiBuilder::new()
                        .scope_id(body_id)
                        .max_rect(room)
                        .layout(Layout::top_down(Align::Min));
                    let body = ui.scope_builder(builder, add_body);
                    // A body that ends within the pane needs no scrolling for the padding.
                    let end = body.response.rect.bottom();
                    if end > view.bottom() {
                        ui.expand_to_include_y(end + metrics.pane_padding);
                    }
                    body.inner
                })
                .inner
        })
        .inner
    });
    let description = (!status.is_empty()).then_some(status);
    a11y::name(ui.ctx(), scope.response.id, title, description);
    a11y::set_bounds(ui.ctx(), scope.response.id, scope.response.rect);
    PaneResponse {
        inner: scope.inner,
        response: scope.response,
        header,
    }
}

/// Draws the header of a pane into `strip`, unless that is empty: `title` on the left and
/// `status` on the right, or the status alone. What is wider than its room is cut and ends in
/// dots.
///
/// The strip is no bar of its own: the letters of the title are enough to set it apart. In high
/// contrast the line that every edge has there stands below it.
fn draw_header(ui: &mut Ui, theme: &KitTheme, strip: Rect, title: Option<&str>, status: &str) {
    if !strip.is_positive() {
        return;
    }
    let metrics = *theme.metrics();
    if theme.outlines() {
        ui.painter().hline(
            strip.x_range(),
            strip.bottom(),
            Stroke::new(metrics.hairline, theme.color(Role::Border)),
        );
    }
    let builder = UiBuilder::new()
        .max_rect(strip.shrink2(vec2(metrics.pane_padding, 0.0)))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, |ui| {
        let status = RichText::new(one_line(status)).small().weak();
        let Some(title) = title else {
            ui.add(Label::new(status).selectable(false).truncate());
            return;
        };
        // The letters of a heading, in the size of running text, for which the header has room.
        let letters = TextStyle::Heading.resolve(ui.style()).family;
        let title = RichText::new(one_line(title)).family(letters).strong();
        ui.add(Label::new(title).selectable(false).truncate());
        if !status.is_empty() && has_room(ui, &status) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(status).selectable(false).truncate());
            });
        }
    });
}

/// Whether the title leaves room for the whole `status`, or for enough of a longer one. A text
/// is never cut below its first letter: without room that letter would lie on the title.
fn has_room(ui: &Ui, status: &RichText) -> bool {
    let whole = WidgetText::from(status.clone())
        .into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            TextStyle::Body,
        )
        .size();
    ui.available_width() >= whole.x.min(whole.y * STATUS_MIN_WIDTH_LINES)
}
