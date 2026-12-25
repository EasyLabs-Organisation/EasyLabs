//! Windows over the areas. "Try it" is a module behind [`WindowView`]: the frame shows and
//! closes it without knowing it from the inside. Beside it stand the settings, the check for
//! updates, "About EasyLabs" and "Agents".
//!
//! The settings, the updates and "About EasyLabs" open like a question: in the middle, with
//! everything else dimmed (`dim_behind`), and a click beside them closes them. "Try it" and
//! "Agents" stand beside the work of the person, who goes on in the areas meanwhile.

pub mod about;
mod agents;
pub mod machines;
pub mod menu;
pub mod settings;
pub(crate) mod try_out;
pub mod update;

pub use about::AboutWindow;
pub(crate) use agents::{AgentsFacts, AgentsWindow, Written};
pub use settings::{
    SettingsFacts, SettingsHistory, SettingsOutcome, SettingsWindow, ViewValues, capture_key,
    settings_window,
};
pub use try_out::TryOutWindow;
pub use update::{UpdateCheck, UpdateOutcome};

use crate::{AreaContext, UiTexts, UndoTarget};
use easylabs_egui_kit::theme_of;
use easylabs_workbench::{RunId, TaskId};
use egui::{Context, Id, LayerId, Order, Popup, Rect, Sense, TextStyle, Ui, UiBuilder};

/// How many lines of text have to fit between the header and the status bar for a window
/// over the areas to leave the header free.
const LINES_BELOW_HEADER: f32 = 20.0;

/// How many lines of text high the place for a window over the areas is at least, also where
/// the status bar takes most of a small window: there it lies over the status bar.
const LEAST_LINES: f32 = 12.0;

/// How wide the areas are at least, in points, for a window over them to leave the rail
/// beside them free: a little wider than the widest of the windows opens.
const WIDTH_BESIDE_RAIL: f32 = 700.0;

/// Where a window over the areas opens and stays, and how high it opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlace {
    /// Where a window opens that was never open.
    opens_in: Rect,
    /// Where the window stays, moved and resized by the person.
    stays_in: Rect,
    /// The height the window opens with: much of it is in view without scrolling, and it ends
    /// above the status bar.
    pub(crate) height: f32,
}

impl WindowPlace {
    /// The place over `areas`, what the header, the status bar and the rail leave of the
    /// window. Either bar takes more than one row with large text or in a narrow window.
    ///
    /// The window opens beside the rail and below the header and the titles of the panes, whose
    /// names its edges would cut through; the person can move it over the rail and the titles.
    /// Where only a few lines of text fit between the two bars, it lies over the header, and in
    /// a narrow window over the rail. The status bar it leaves free with all of its rows, unless
    /// next to nothing would be left.
    pub fn over_areas(ctx: &Context, areas: Rect) -> Self {
        let metrics = *theme_of(ctx).metrics();
        let mut stays_in = window_room(ctx);
        let body = TextStyle::Body.resolve(&ctx.global_style());
        let line = ctx.fonts_mut(|fonts| fonts.row_height(&body));
        let least = stays_in.min.y + LEAST_LINES * line;
        stays_in.max.y = stays_in.max.y.min(areas.max.y.max(least));
        let below_header = areas.height() >= LINES_BELOW_HEADER * line;
        if below_header {
            stays_in.min.y = stays_in.min.y.max(areas.min.y);
        }
        // egui opens a window 16 points inside the left and the upper edge of its room. This
        // room therefore begins `gap_s` before the end of the rail and of the titles: the window
        // opens right beside them, and no strip of what it covers shows in between.
        let mut opens_in = stays_in;
        if areas.width() >= WIDTH_BESIDE_RAIL {
            opens_in.min.x = opens_in.min.x.max(areas.min.x - metrics.gap_s);
        }
        let height = if below_header {
            let titles = metrics.header_height - metrics.gap_s;
            opens_in.min.y = opens_in.min.y.max(areas.min.y + titles);
            // Below the window as much is left free as egui leaves above it.
            areas.height() - titles - 2.0 * metrics.gap_l
        } else {
            let screen = ctx.content_rect().height() - 2.0 * metrics.header_height;
            screen.min(areas.max.y - metrics.header_height)
        };
        Self {
            opens_in,
            stays_in,
            height: height.max(metrics.header_height),
        }
    }

    /// The room of the window `id`: the one it opens in until it was drawn once.
    pub(crate) fn room_of(&self, ctx: &Context, id: Id) -> Rect {
        let drawn = ctx.memory(|memory| memory.area_rect(id).is_some());
        if drawn { self.stays_in } else { self.opens_in }
    }
}

/// Dims everything behind the window `window`, which is drawn next, and keeps the pointer and the
/// keyboard in it, as a question does. `true` if the person clicked beside it.
///
/// What dims lies on the layer of the window, below the window itself, so that nothing comes
/// between the two, whatever is opened later. An open list takes the click: it closes, and the
/// window stays.
pub(crate) fn dim_behind(ctx: &Context, window: Id) -> bool {
    let layer = LayerId::new(Order::Middle, window);
    ctx.memory_mut(|memory| memory.set_modal_layer(layer));
    let in_list = Popup::is_any_open(ctx);
    let screen = ctx.content_rect();
    let place = UiBuilder::new().layer_id(layer).max_rect(screen);
    let behind = Ui::new(ctx.clone(), window.with("behind"), place);
    // As dark as behind a question.
    let dimmed = egui::Modal::new(window).backdrop_color;
    behind.painter().rect_filled(screen, 0.0, dimmed);
    let beside = behind.interact(screen, window.with("beside"), Sense::CLICK | Sense::DRAG);
    beside.clicked() && !in_list
}

/// Where a window over the areas may be: inside the main window, with a margin as wide as
/// its handles for resizing reach beyond its frame (at the corners the farthest), so that
/// they stay inside too.
pub(crate) fn window_room(ctx: &Context) -> Rect {
    let style = ctx.global_style();
    let interaction = &style.interaction;
    let reach = interaction
        .resize_grab_radius_corner
        .max(interaction.resize_grab_radius_side);
    ctx.content_rect().shrink(reach + 1.0)
}

/// A window over the areas.
pub trait WindowView {
    /// The title of the window, in the language of `texts`.
    fn title(&self, texts: &UiTexts) -> String;

    /// The width the window opens with, before the person makes it another.
    fn default_width(&self) -> f32 {
        440.0
    }

    /// The height the window opens with, if it wants another than most.
    fn default_height(&self) -> Option<f32> {
        None
    }

    /// Whether this view is the window itself, not a placeholder that says it is not built
    /// yet; see [`AreaView::built`](crate::AreaView::built). A placeholder says `false`.
    fn built(&self) -> bool {
        true
    }

    /// Called once per frame, open or not, before anything is drawn. Must return at once.
    fn update(&mut self, _ctx: &mut AreaContext<'_>) {}

    /// Draws the body of the window.
    fn ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>);

    /// Cancels the background task `task` if this window started it; `true` if it did.
    fn cancel_task(&mut self, _task: TaskId) -> bool {
        false
    }

    /// The document of the window for "Undo" and "Redo", if it has one.
    fn history(&mut self) -> Option<&mut dyn UndoTarget> {
        None
    }

    /// The runs `gone` of the open project were deleted, or none of those asked for could go: the
    /// window forgets them and reads the runs again when it is looked at next.
    fn runs_removed(&mut self, _gone: &[RunId]) {}
}

/// The windows over the areas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverWindow {
    /// The settings.
    Settings,
    /// "Try it".
    TryOut,
}

impl OverWindow {
    /// Every window over the areas.
    pub const ALL: [OverWindow; 2] = [Self::Settings, Self::TryOut];

    /// The id of the window, which is also the id of its layer.
    pub fn id(self) -> Id {
        Id::unique(match self {
            Self::Settings => "easylabs.settings",
            Self::TryOut => "easylabs.try_out",
        })
    }

    /// The window drawn on `layer`, if it is one of them.
    pub fn of_layer(layer: LayerId) -> Option<Self> {
        Self::ALL.into_iter().find(|window| window.id() == layer.id)
    }
}
