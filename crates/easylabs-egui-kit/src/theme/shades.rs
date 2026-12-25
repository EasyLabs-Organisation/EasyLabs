//! Colours between two roles: what a surface looks like under the pointer and while it is
//! pressed, and the soft ground of a small mark. And the edges of both, which are quiet or
//! missing where the look is soft, and strong in high contrast.

use super::KitTheme;
use super::proportions::{POINTED_SHADE, PRESSED_SHADE, SOFT_GROUND};
use easylabs_theme::Role;
use egui::{Color32, Stroke};

impl KitTheme {
    /// `fill` under the pointer: a step towards the colour of body text. The text on such a
    /// fill is as light or as dark as the surfaces are, so it stands out more after that step,
    /// never less.
    pub(crate) fn pointed_at(&self, fill: Color32) -> Color32 {
        fill.lerp_to_gamma(self.color(Role::Text), POINTED_SHADE)
    }

    /// `fill` while it is pressed: a longer step the same way.
    pub(crate) fn pressed(&self, fill: Color32) -> Color32 {
        fill.lerp_to_gamma(self.color(Role::Text), PRESSED_SHADE)
    }

    /// The soft ground of a mark whose text has the colour of `role`: a breath of that colour
    /// over whatever surface it stands on, or the surface the design has for it.
    pub(crate) fn soft_ground(&self, role: Role) -> Color32 {
        match role {
            Role::Accent => self.color(Role::AccentMuted),
            Role::Text | Role::TextMuted | Role::TextDisabled => self.color(Role::HoverBg),
            _ => self.color(role).gamma_multiply(SOFT_GROUND),
        }
    }

    /// The ground of a card that is chosen: the colour of a selection over a raised surface.
    pub(crate) fn chosen_ground(&self) -> Color32 {
        self.color(Role::RaisedBg)
            .blend(self.color(Role::SelectionBg))
    }

    /// The edge of a card: a fine line, quiet or, in high contrast, strong.
    pub(crate) fn card_edge(&self) -> Stroke {
        let role = if self.outlines() {
            Role::BorderStrong
        } else {
            Role::Border
        };
        Stroke::new(self.metrics().hairline, self.color(role))
    }

    /// The edge of what a soft ground sets apart, in the colour of `role`: only in high
    /// contrast there is one, because the ground is hardly seen there.
    pub(crate) fn soft_edge(&self, role: Role) -> Stroke {
        if self.outlines() {
            Stroke::new(self.metrics().hairline, self.color(role))
        } else {
            Stroke::NONE
        }
    }
}
