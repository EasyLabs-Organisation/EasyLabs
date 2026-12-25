//! Tiles: cards that are one button each, side by side in a grid, for the few ways to go on
//! from a place.

use crate::badge::Pill;
use crate::display::one_line;
use crate::page::heading_letters;
use crate::theme::proportions::{TICK_SHARE, TILE_MAX_WIDTH_LINES, TILE_MIN_WIDTH_LINES};
use crate::{Icon, KitTheme, a11y, focus, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{
    AsIdSalt, Galley, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo, WidgetText,
};
use std::sync::Arc;

/// A card that is one button: an icon, a title, one or two lines of text, and a small note at
/// the bottom. [`tile_grid`] shows it.
///
/// For assistive technology it is one button named by its title or by [`Tile::name`]; its
/// text, its note and its badge describe it.
#[derive(Debug, Clone, Copy)]
#[must_use = "show it with `tile_grid`"]
pub struct Tile<'a> {
    title: &'a str,
    text: &'a str,
    name: Option<&'a str>,
    icon: Option<Icon>,
    note: &'a str,
    badge: &'a str,
    selected: Option<bool>,
    enabled: bool,
}

impl<'a> Tile<'a> {
    /// A tile with `title` and, below it, `text`; the text may be empty.
    pub fn new(title: &'a str, text: &'a str) -> Self {
        Self {
            title,
            text,
            name: None,
            icon: None,
            note: "",
            badge: "",
            selected: None,
            enabled: true,
        }
    }

    /// The name for assistive technology, where it has to say more than the title.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// With `icon` above the title.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// With a quiet `note` at the bottom, such as how long something takes.
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// With `badge` in a small filled pill at the top right, such as "Recommended".
    pub fn badge(mut self, badge: &'a str) -> Self {
        self.badge = badge;
        self
    }

    /// One of several to choose from, and whether it is the one chosen: a mark at the top right
    /// says it to the eye, and assistive technology hears it too.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Whether it can be chosen now. What cannot is shown faintly; its text or its note should
    /// say why.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// What describes the tile to assistive technology.
    fn description(&self) -> String {
        [self.text, self.note, self.badge]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Shows `tiles` beside each other, as many as the room holds: all equally wide, and those of
/// one row equally high. Returns the index of the one that was chosen in this frame.
///
/// The tiles are one group named `label` for assistive technology. Tab and the arrow keys go
/// from one to the next, Enter and Space choose. A long text takes more lines; nothing runs over
/// the edge of its tile. `id_salt` tells several grids of one `Ui` apart.
pub fn tile_grid(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    label: &str,
    tiles: &[Tile<'_>],
) -> Option<usize> {
    if tiles.is_empty() {
        return None;
    }
    let kit = theme(ui);
    let group = ui.push_id(id_salt, |ui| {
        a11y::named_scope(ui, A11yRole::Group, label, None, |ui| {
            ui.vertical(|ui| rows(ui, &kit, tiles)).inner
        })
        .inner
    });
    group.inner
}

/// The rows of a grid; gives the index of the tile that was chosen.
fn rows(ui: &mut Ui, kit: &KitTheme, tiles: &[Tile<'_>]) -> Option<usize> {
    // Whole points, as the width of a tile is, so that every tile has sharp edges.
    let gap = kit.metrics().gap_m.round();
    ui.spacing_mut().item_spacing.y = gap;
    let (columns, width) = split(ui, gap, tiles.len());
    let ids = ui.scope_id();
    let mut chosen = None;
    for (row, tiles) in tiles.chunks(columns).enumerate() {
        let laid: Vec<Laid<'_>> = tiles
            .iter()
            .map(|tile| Laid::new(ui, kit, tile, width))
            .collect();
        let height = laid.iter().map(|tile| tile.height).fold(0.0, f32::max);
        let across = columns as f32 * (width + gap) - gap;
        let (_, room) = ui.allocate_space(Vec2::new(across, height));
        for (column, tile) in laid.into_iter().enumerate() {
            let index = row * columns + column;
            let left = room.left() + column as f32 * (width + gap);
            let place =
                Rect::from_min_size(Pos2::new(left, room.top()), Vec2::new(width, room.height()));
            let builder = UiBuilder::new().id_salt(index).max_rect(place);
            let mut card = ui.new_child(builder);
            if tile
                .show(&mut card, kit, place, ids.with(("tile", index)))
                .clicked()
            {
                chosen = Some(index);
            }
        }
    }
    chosen
}

/// How many tiles stand beside each other in `ui`, and how wide each of them is.
fn split(ui: &Ui, gap: f32, count: usize) -> (usize, f32) {
    let line = ui.text_style_height(&TextStyle::Body);
    let room = ui.available_width();
    let fit = (room + gap) / (line * TILE_MIN_WIDTH_LINES + gap);
    let columns = (fit.floor().max(1.0) as usize).min(count);
    let width = (room + gap) / columns as f32 - gap;
    let width = width.min(line * TILE_MAX_WIDTH_LINES).floor();
    (columns, width.max(1.0))
}

/// A tile with its texts laid out for its width.
struct Laid<'a> {
    tile: &'a Tile<'a>,
    title: Arc<Galley>,
    text: Option<Arc<Galley>>,
    note: Option<Arc<Galley>>,
    badge: Option<Pill>,
    /// The side of the ground of the icon, and of the mark that says whether it is chosen.
    icon_side: f32,
    mark_side: f32,
    /// How high what stands above the title is; the title begins at the top without it.
    head: f32,
    /// The least height of the tile.
    height: f32,
}

impl<'a> Laid<'a> {
    fn new(ui: &Ui, kit: &KitTheme, tile: &'a Tile<'a>, width: f32) -> Self {
        let metrics = kit.metrics();
        let fonts = kit.fonts();
        let inner = (width - metrics.gap_l - metrics.gap_l).max(1.0);
        let wrapped = |text: RichText, width: f32| {
            let wrap = Some(TextWrapMode::Wrap);
            WidgetText::from(text).into_galley(ui, wrap, width.max(1.0), TextStyle::Body)
        };
        let quiet = |text: &str| RichText::new(one_line(text)).color(kit.color(Role::TextMuted));

        let icon_side = match tile.icon {
            Some(_) => fonts.heading + metrics.gap_s + metrics.gap_s,
            None => 0.0,
        };
        let mark_side = match tile.selected {
            Some(_) => ui.text_style_height(&TextStyle::Body),
            None => 0.0,
        };
        // The badge and the mark share the corner at the top right.
        let beside = |width: f32| {
            if width > 0.0 {
                width + metrics.gap_s
            } else {
                0.0
            }
        };
        let badge = (!tile.badge.is_empty()).then(|| {
            let room = inner - beside(icon_side) - beside(mark_side);
            Pill::new(ui, kit, tile.badge, Role::Accent, room)
        });
        let pill = badge.as_ref().map_or(Vec2::ZERO, Pill::size);
        let corner = beside(pill.x) + beside(mark_side);
        // Without an icon the title begins beside the corner, if that leaves it half of the room.
        let title_beside = tile.icon.is_none() && corner <= f32::midpoint(0.0, inner);
        let head = if title_beside {
            0.0
        } else {
            icon_side.max(pill.y).max(mark_side) + metrics.gap_s
        };

        // Between body text and a heading: a tile is less than a section of a page.
        let title = RichText::new(one_line(tile.title))
            .family(heading_letters(ui))
            .size(f32::midpoint(fonts.body, fonts.heading))
            .color(kit.color(Role::Text));
        let title = wrapped(title, if title_beside { inner - corner } else { inner });
        let text = (!tile.text.is_empty()).then(|| wrapped(quiet(tile.text), inner));
        let note = (!tile.note.is_empty()).then(|| wrapped(quiet(tile.note).small(), inner));

        let part = |galley: &Option<Arc<Galley>>, gap: f32| {
            galley.as_ref().map_or(0.0, |galley| gap + galley.size().y)
        };
        let beside_title = if title_beside {
            pill.y.max(mark_side)
        } else {
            0.0
        };
        let content = head
            + title.size().y.max(beside_title)
            + part(&text, metrics.gap_xs)
            + part(&note, metrics.gap_m);
        Self {
            tile,
            title,
            text,
            note,
            badge,
            icon_side,
            mark_side,
            head,
            height: (content + metrics.gap_l + metrics.gap_l).ceil(),
        }
    }

    /// Draws the tile at `place` in `ui` as the button `id`.
    fn show(self, ui: &mut Ui, kit: &KitTheme, place: Rect, id: egui::Id) -> Response {
        let tile = self.tile;
        if !tile.enabled {
            ui.disable();
        }
        let response = ui.interact(place, id, Sense::click());
        let enabled = ui.is_enabled();
        let name = one_line(tile.name.unwrap_or(tile.title));
        response.widget_info(|| match tile.selected {
            Some(selected) => WidgetInfo::selected(A11yRole::Button, enabled, selected, &name),
            None => WidgetInfo::labeled(A11yRole::Button, enabled, &name),
        });
        a11y::name(ui.ctx(), id, &name, Some(&tile.description()));
        focus::round_ring(ui.ctx(), id, kit.metrics().radius_m);
        show_cursor(ui, &response);
        if ui.is_rect_visible(place) {
            self.paint(ui, kit, place, &response);
        }
        response
    }

    fn paint(self, ui: &Ui, kit: &KitTheme, place: Rect, response: &Response) {
        let metrics = kit.metrics();
        let selected = self.tile.selected == Some(true);
        card(ui, kit, place, response, selected);

        let inner = place.shrink(metrics.gap_l);
        if let Some(icon) = self.tile.icon {
            let ground = Rect::from_min_size(inner.min, Vec2::splat(self.icon_side));
            // On the tinted ground of a chosen tile the quiet accent would not be seen.
            let quiet = if selected {
                Role::RaisedBg
            } else {
                Role::AccentMuted
            };
            let corner = kit.corner(metrics.radius_s);
            ui.painter().rect_filled(ground, corner, kit.color(quiet));
            icon.paint(ui, ground.shrink(metrics.gap_s), kit.color(Role::Accent));
        }
        let mut right = inner.right();
        if self.mark_side > 0.0 {
            let corner = Pos2::new(right - self.mark_side, inner.top());
            let room = Rect::from_min_size(corner, Vec2::splat(self.mark_side));
            mark(ui, kit, room, response, selected);
            right = corner.x - metrics.gap_s;
        }
        if let Some(badge) = self.badge {
            let size = badge.size();
            let corner = Pos2::new(right - size.x, inner.top());
            badge.paint(ui, kit, Rect::from_min_size(corner, size));
        }

        // The text of each galley brings its own colour.
        let ink = kit.color(Role::Text);
        let mut at = Pos2::new(inner.left(), inner.top() + self.head);
        let title = self.title.size().y;
        ui.painter().galley(at, self.title, ink);
        if let Some(text) = self.text {
            at.y += title + metrics.gap_xs;
            ui.painter().galley(at, text, ink);
        }
        if let Some(note) = self.note {
            at.y = inner.bottom() - note.size().y;
            ui.painter().galley(at, note, ink);
        }
    }
}

/// The cursor of the theme for what can be clicked, while the pointer is on `response`.
pub(crate) fn show_cursor(ui: &Ui, response: &Response) {
    if let Some(cursor) = ui.visuals().interact_cursor
        && response.hovered()
    {
        ui.ctx().set_cursor_icon(cursor);
    }
}

/// The ground and the edge of a card that is one button: soft under the pointer, in the quiet
/// accent while it is pressed, and with an edge in the accent colour when it is `selected`.
pub(crate) fn card(ui: &Ui, kit: &KitTheme, place: Rect, response: &Response, selected: bool) {
    let metrics = kit.metrics();
    // Asked for in every frame, so that the ground also fades out again.
    let pointed = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let ground = if response.is_pointer_button_down_on() {
        kit.color(Role::AccentMuted)
    } else if selected {
        kit.chosen_ground()
    } else {
        kit.color(Role::RaisedBg)
            .lerp_to_gamma(kit.color(Role::HoverBg), pointed)
    };
    let edge = if selected {
        Stroke::new(metrics.focus_width, kit.color(Role::Accent))
    } else {
        kit.card_edge()
    };
    let corner = kit.corner(metrics.radius_m);
    ui.painter()
        .rect(place, corner, ground, edge, StrokeKind::Inside);
}

/// The mark of something to choose, whose card is `response`: a tick on a disc when it is
/// `selected`, else an empty ring.
pub(crate) fn mark(ui: &Ui, kit: &KitTheme, rect: Rect, response: &Response, selected: bool) {
    let metrics = kit.metrics();
    let radius = f32::midpoint(0.0, rect.height());
    if selected {
        ui.painter()
            .circle_filled(rect.center(), radius, kit.color(Role::Accent));
        let tick = Rect::from_center_size(rect.center(), rect.size() * TICK_SHARE);
        Icon::Check.paint(ui, tick, kit.color(Role::TextOnAccent));
    } else {
        // The ground gets darker under the pointer, and the ring stays as clear.
        let role = if response.hovered() {
            Role::TextMuted
        } else {
            Role::BorderStrong
        };
        let line = Stroke::new(metrics.stroke, kit.color(role));
        ui.painter()
            .circle_stroke(rect.center(), radius - metrics.stroke, line);
    }
}
