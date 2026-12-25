//! Design values of the EasyLabs interface as checked data.
//!
//! The code of the interface never holds a colour or a size of its own. It asks this crate
//! for a *role* (`pane_bg`, `text_muted`, `wire`, `body`, `min_interactive`) and gets the
//! value of the theme the user chose. The values live in one file,
//! `tokens/tokens.toml`, which is built into the program and can also be [loaded](DesignTokens::load)
//! from a file.
//!
//! - [`DesignTokens`] holds everything: three [palettes](Palette) (dark, light and high
//!   contrast, selected with [`ThemeKind`]), [`Spacing`], [`Radius`], [`Strokes`],
//!   [`Typography`], [`Sizing`] and [`Motion`].
//! - Reading is strict: an unknown field, a missing role or a malformed colour refuses the
//!   file. Reading also *checks*: a set of values that breaks a rule is not accepted. The
//!   rules are [`CONTRAST_RULES`] (WCAG 2.x contrast, worked out by [`contrast_ratio`]), at
//!   least eight diagram colours per palette, [`MIN_INTERACTIVE_PX`] and [`MIN_BODY_PX`],
//!   a licence for every font file, and finite lengths.
//!   [`DesignTokens::validate`] lists everything that is broken at once.
//! - [`Scale`] is the size the user chose, 75 % to 200 %.
//!
//! This crate has no dependency on a window or drawing library; `easylabs-egui-kit` turns
//! these values into what the library draws with.
//!
//! Errors carry stable codes `EL-THEME-001` to `006` ([`ThemeError::code`]) and `101` to
//! `111` for each kind of broken rule ([`TokenFault::code`]).

mod color;
mod drawn;
mod error;
mod fault;
mod metrics;
mod palette;
mod rules;
mod scale;
mod tokens;
mod typography;
mod validate;

pub use color::{Rgba8, contrast_ratio};
pub use drawn::{DrawnContrast, DrawnPair, Ink, drawn_contrasts, drawn_pairs};
pub use error::{PREVIEW_CHARACTERS, ThemeError};
pub use fault::TokenFault;
pub use metrics::{Motion, Radius, Sizing, Spacing, Strokes};
pub use palette::{Palette, Palettes, Role, ThemeKind};
pub use rules::{
    CONTRAST_RULES, ContrastRule, MAX_TEXT_SIZE_PERCENT, MIN_BODY_PX, MIN_INTERACTIVE_PX,
    MIN_PLOT_SERIES, MIN_TEXT_PX, MIN_TEXT_SIZE_PERCENT, NON_TEXT_MIN, NON_TEXT_MIN_HIGH_CONTRAST,
    PLOT_SERIES_MIN, TEXT_MIN, TEXT_MIN_HIGH_CONTRAST,
};
pub use scale::Scale;
pub use tokens::{DesignTokens, MAX_TOKEN_BYTES, TOKENS_SCHEMA_VERSION};
pub use typography::{FontFamilies, FontRole, FontSource, Typography};
