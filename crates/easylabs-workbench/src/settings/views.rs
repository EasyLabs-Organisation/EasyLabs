//! What the views of the window remember between starts: which view of a graph the area
//! Design shows, and how its view in space is turned. These are habits of the person, not
//! part of any project, so they live with the settings and never in a project file.

use super::fault::Faults;
use serde::{Deserialize, Serialize};

/// The view of a graph the area Design shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignView {
    /// The flat canvas, where the graph is edited. The default.
    #[default]
    Flat,
    /// The graph as boxes in space, to look at.
    Space,
}

/// The smallest and largest turn of the view in space, in degrees.
pub const SPACE_YAW_RANGE: (i16, i16) = (-180, 180);
/// The smallest and largest tilt of the view in space, in degrees.
pub const SPACE_PITCH_RANGE: (i16, i16) = (-90, 90);

/// What the views remember.
///
/// A field the file leaves out takes its default; a field the file has but this version
/// does not know refuses the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ViewMemory {
    /// The view of a graph the area Design shows.
    pub design_view: DesignView,
    /// How far the view in space is turned about the upright axis, in whole degrees, in
    /// [`SPACE_YAW_RANGE`].
    pub space_yaw_degrees: i16,
    /// How far it is tilted (positive: seen from above), in whole degrees, in
    /// [`SPACE_PITCH_RANGE`].
    pub space_pitch_degrees: i16,
}

impl Default for ViewMemory {
    fn default() -> Self {
        Self {
            design_view: DesignView::Flat,
            space_yaw_degrees: -35,
            space_pitch_degrees: 30,
        }
    }
}

impl ViewMemory {
    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        faults.range(
            "space_yaw_degrees",
            self.space_yaw_degrees,
            SPACE_YAW_RANGE.0,
            SPACE_YAW_RANGE.1,
        );
        faults.range(
            "space_pitch_degrees",
            self.space_pitch_degrees,
            SPACE_PITCH_RANGE.0,
            SPACE_PITCH_RANGE.1,
        );
    }
}
