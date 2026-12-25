//! The shared drawing layer of the EasyLabs interface.
//!
//! The crate turns the design values of `easylabs-theme` into an egui theme
//! ([`apply_theme_settings`]) that changes while the program runs, and holds the building
//! blocks every area draws with. Each of them can be used with the keyboard alone, shows where
//! the focus is, and has a name for assistive technology.
//!
//! - **Actions:** [`ActionButton`], a button with a look by its weight: the one main action of a
//!   view ([`primary_button`]), the usual one ([`button()`]) and one that stays quiet
//!   ([`quiet_button`]). [`icon_button`] shows only a picture, with
//!   [`icon_button_with_tip`] also a tip of its own, [`more_menu`] with its [`menu_item`]s
//!   keeps what is rarely needed, and [`small_button`] stands in a line of text.
//! - **Choices:** [`segments`] for a few short words, [`choice_cards`] for choices that need a
//!   sentence, and [`tile_grid`] for the ways to go on from a place, each a [`Tile`].
//! - **Pictures and small marks:** [`Icon`] with [`icon()`], [`Sign`] with [`sign()`] and
//!   [`status_line`], [`badge()`] for a state in a word, and [`help()`] for a question mark that
//!   explains something in place.
//! - **Places:** [`pane()`], the parts of a page in [`page`], [`empty_state()`] for a place that
//!   holds nothing yet, [`state_view()`] for one that is empty, loading or has failed,
//!   [`message_card()`] and [`progress_row`]; [`window_head`] for a window over the areas and
//!   [`dialog_frame`] for a question.
//! - **Values:** [`param_field`], [`slider()`], and the frame of a chart in [`chart`].
//!
//! Colours and lengths live only in the [`theme`](mod@theme) module; the building blocks
//! ask the [`KitTheme`] in force for a colour role or a length.

mod badge;
mod button;
mod choice;
mod empty_state;
mod error;
mod fields;
mod follow;
mod help;
mod icon;
mod message_card;
mod pane;
mod plugin;
mod progress;
mod sign;
mod slider;
mod state_view;
mod stripe;
mod texts;
mod tile;
mod window;

pub mod a11y;
pub mod chart;
pub mod display;
pub use theme::fit;
pub mod focus;
pub mod number;
pub mod page;
pub mod theme;

#[cfg(feature = "testing")]
pub mod testing;

pub use badge::badge;
pub use button::{
    ActionButton, SmallButton, button, icon_button, icon_button_with_tip, menu_item, more_menu,
    primary_button, quiet_button, small_button,
};
pub use choice::{Choice, choice_cards, segments};
pub use empty_state::empty_state;
pub use error::KitError;
pub use fields::{FieldResponse, FieldState, FieldView, line_field, param_field};
pub use help::help;
pub use icon::{Icon, icon};
pub use message_card::{CardContent, Severity, message_card, message_card_with};
pub use pane::{PaneResponse, pane, pane_below_tab, pane_without_header};
pub use progress::{progress_bar, progress_row, track_fill};
pub use sign::{Sign, sign, status_line};
pub use slider::slider;
pub use state_view::{StateResponse, ViewState, set_loading_delay, state_view};
pub use stripe::edge_stripe;
pub use texts::{KitTexts, set_texts, texts};
pub use theme::{
    CornerRounding, Density, FontSizes, KitTheme, Metrics, TITLE_STYLE, TextSize, ThemeSettings,
    apply_theme, apply_theme_settings, install_fonts, theme, theme_of, to_color32, tokens,
};
pub use tile::{Tile, tile_grid};
pub use window::{dialog_frame, window_head, window_head_with};
