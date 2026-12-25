//! The size setting of the user.

use crate::ThemeError;

/// How large the interface is drawn, in percent of its normal size.
///
/// The user's choice, not part of the design: it multiplies the lengths and the text sizes
/// of [`DesignTokens`](crate::DesignTokens) and leaves the colours as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale(u16);

impl Scale {
    /// The smallest percentage.
    pub const MIN: u16 = 75;
    /// The largest percentage. WCAG asks that text can be enlarged to 200 %.
    pub const MAX: u16 = 200;

    /// A scale of `percent`, from [`Scale::MIN`] to [`Scale::MAX`].
    pub fn new(percent: u16) -> Result<Self, ThemeError> {
        if (Self::MIN..=Self::MAX).contains(&percent) {
            Ok(Self(percent))
        } else {
            Err(ThemeError::ScaleOutOfRange {
                percent,
                min: Self::MIN,
                max: Self::MAX,
            })
        }
    }

    /// The percentage.
    pub const fn percent(self) -> u16 {
        self.0
    }

    /// The factor to multiply a length with: 1.0 for 100 %.
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// `length` at this scale.
    pub fn apply(self, length: f32) -> f32 {
        length * self.factor()
    }
}

/// 100 %.
impl Default for Scale {
    fn default() -> Self {
        Self(100)
    }
}
