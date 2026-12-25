//! The display settings of the user: theme, size, density, corners, text size, motion.
//!
//! The design values give one look; these settings let every person adjust it. All of them
//! can change while the program runs ([`apply_theme_settings`](crate::apply_theme_settings)).

use crate::KitError;
use easylabs_theme::{MAX_TEXT_SIZE_PERCENT, MIN_TEXT_SIZE_PERCENT, Scale, ThemeKind};

/// Declares a percentage setting with a range, presets and the error for a value outside.
macro_rules! percent_setting {
    (
        $(#[$doc:meta])*
        $name:ident, $setting:literal, $min:expr, $max:expr,
        default $default:ident,
        $($(#[$preset_doc:meta])* $preset:ident = $value:literal),+ $(,)?
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(u16);

        impl $name {
            /// The smallest percentage.
            pub const MIN: u16 = $min;
            /// The largest percentage.
            pub const MAX: u16 = $max;
            $($(#[$preset_doc])* pub const $preset: Self = Self($value);)+

            /// A setting of `percent`, from [`Self::MIN`] to [`Self::MAX`].
            pub fn new(percent: u16) -> Result<Self, KitError> {
                if (Self::MIN..=Self::MAX).contains(&percent) {
                    Ok(Self(percent))
                } else {
                    Err(KitError::SettingOutOfRange {
                        setting: $setting,
                        value: percent,
                        min: Self::MIN,
                        max: Self::MAX,
                    })
                }
            }

            /// The percentage.
            pub const fn percent(self) -> u16 {
                self.0
            }

            /// The factor to multiply with: 1.0 for 100 %.
            pub fn factor(self) -> f32 {
                f32::from(self.0) / 100.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }
    };
}

percent_setting! {
    /// How much room there is between and inside things, in percent of the design values.
    ///
    /// It scales distances and the height of controls, never below the smallest size a
    /// pointer can hit ([`MIN_INTERACTIVE_PX`](easylabs_theme::MIN_INTERACTIVE_PX)).
    Density, "density", 75, 150,
    default STANDARD,
    /// Close together, for many items at a glance.
    COMPACT = 80,
    /// The design values as they are.
    STANDARD = 100,
    /// More room, calmer.
    COMFORTABLE = 125,
}

percent_setting! {
    /// How round corners are, in percent of the radii of the design values; 0 is square.
    CornerRounding, "corner rounding", 0, 200,
    default STANDARD,
    /// Square corners.
    SQUARE = 0,
    /// The radii of the design values.
    STANDARD = 100,
    /// Rounder than the design values.
    ROUND = 150,
}

percent_setting! {
    /// How large text is, in percent of the type sizes of the design values.
    ///
    /// The range is the one of the design, from [`MIN_TEXT_SIZE_PERCENT`] to
    /// [`MAX_TEXT_SIZE_PERCENT`]; below 100 % no kind of text gets smaller than the floors
    /// [`MIN_BODY_PX`](easylabs_theme::MIN_BODY_PX) and
    /// [`MIN_TEXT_PX`](easylabs_theme::MIN_TEXT_PX).
    TextSize, "text size", MIN_TEXT_SIZE_PERCENT, MAX_TEXT_SIZE_PERCENT,
    default STANDARD,
    /// The type sizes of the design values.
    STANDARD = 100,
    /// A quarter larger.
    LARGE = 125,
    /// Half again as large.
    LARGER = 150,
}

/// Everything the user chooses about the look of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThemeSettings {
    /// Dark, light or high contrast.
    pub kind: ThemeKind,
    /// The size of everything (egui's zoom factor).
    pub scale: Scale,
    /// Room between and inside things.
    pub density: Density,
    /// Roundness of corners.
    pub corners: CornerRounding,
    /// Size of text alone.
    pub text_size: TextSize,
    /// No animation, no blinking text cursor. Also used by tests.
    pub reduce_motion: bool,
}

impl ThemeSettings {
    /// `kind` at `scale`, everything else as the design values give it.
    pub fn new(kind: ThemeKind, scale: Scale) -> Self {
        Self {
            kind,
            scale,
            density: Density::default(),
            corners: CornerRounding::default(),
            text_size: TextSize::default(),
            reduce_motion: false,
        }
    }
}
