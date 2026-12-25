//! Colours and the WCAG contrast formula.

use crate::{PREVIEW_CHARACTERS, ThemeError};
use serde::{Deserialize, Deserializer, de};
use std::{fmt, str};

/// A colour of eight bits per channel, not premultiplied: `a` is 255 for an opaque colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Opacity, 255 for fully opaque.
    pub a: u8,
}

impl Rgba8 {
    /// An opaque colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// A colour with an opacity.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Whether the colour covers what is behind it completely.
    pub const fn is_opaque(self) -> bool {
        self.a == 255
    }

    /// The opaque colour that shows where this colour is laid over `under`: the channels
    /// mixed by the opacity of this colour. The opacity of `under` is ignored.
    pub fn over(self, under: Rgba8) -> Rgba8 {
        let alpha = f64::from(self.a) / 255.0;
        let mix = |over: u8, below: u8| {
            (f64::from(over) * alpha + f64::from(below) * (1.0 - alpha)).round() as u8
        };
        Rgba8::rgb(
            mix(self.r, under.r),
            mix(self.g, under.g),
            mix(self.b, under.b),
        )
    }

    /// Reads `#RRGGBB` or `#RRGGBBAA`, with hexadecimal digits in either case.
    ///
    /// Nothing else is accepted: no short form, no sign, no space.
    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        let refused = || ThemeError::Colour {
            text: text.chars().take(PREVIEW_CHARACTERS).collect(),
        };
        let digits = text.strip_prefix('#').ok_or_else(refused)?.as_bytes();
        if !matches!(digits.len(), 6 | 8) || !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(refused());
        }
        let mut channels = [255_u8; 4];
        let (pairs, _) = digits.as_chunks::<2>();
        for (channel, pair) in channels.iter_mut().zip(pairs) {
            let pair = str::from_utf8(pair).map_err(|_| refused())?;
            *channel = u8::from_str_radix(pair, 16).map_err(|_| refused())?;
        }
        let [r, g, b, a] = channels;
        Ok(Self { r, g, b, a })
    }
}

/// `#RRGGBB`, or `#RRGGBBAA` when the colour is not opaque.
impl fmt::Display for Rgba8 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)?;
        if self.is_opaque() {
            Ok(())
        } else {
            write!(formatter, "{:02X}", self.a)
        }
    }
}

impl<'de> Deserialize<'de> for Rgba8 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// The part of one sRGB channel value (0 to 255) that is light, on a linear scale.
fn linear(channel: f64) -> f64 {
    let unit = channel / 255.0;
    if unit <= 0.04045 {
        unit / 12.92
    } else {
        ((unit + 0.055) / 1.055).powf(2.4)
    }
}

/// The relative luminance of WCAG 2.x for channel values between 0 and 255.
fn luminance(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// The contrast ratio of `a` drawn over `b`, in double precision, so that a limit is
/// compared without a rounding error of the single-precision result.
pub(crate) fn contrast(a: Rgba8, b: Rgba8) -> f64 {
    let alpha = f64::from(a.a) / 255.0;
    let mix = |over: u8, under: u8| f64::from(over) * alpha + f64::from(under) * (1.0 - alpha);
    let shown = luminance(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b));
    let ground = luminance(f64::from(b.r), f64::from(b.g), f64::from(b.b));
    let (lighter, darker) = if shown >= ground {
        (shown, ground)
    } else {
        (ground, shown)
    };
    (lighter + 0.05) / (darker + 0.05)
}

/// The WCAG 2.x contrast ratio of two colours, from 1 (equal) to 21 (black on white).
///
/// The ratio is `(L1 + 0.05) / (L2 + 0.05)` with the relative luminance `L` of the lighter
/// and the darker colour. It is not rounded.
///
/// `a` is drawn over `b`: a translucent `a` is first mixed with `b`, and the opacity of `b`
/// is ignored. For two opaque colours the order does not matter.
pub fn contrast_ratio(a: Rgba8, b: Rgba8) -> f32 {
    contrast(a, b) as f32
}
