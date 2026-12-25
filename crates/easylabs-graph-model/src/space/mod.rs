//! The graph in space, as plain arithmetic: where every block stands as a box, how a camera
//! turns, tilts and zooms around it, what of it is drawn in which order, and which box lies
//! under a point of the screen.
//!
//! Nothing here changes a document. [`SpaceLayout::build`] reads a [`GraphDoc`] (and the
//! shapes of the last check, if they are current) and places every node:
//!
//! - **Along the flow** (`x`): the layer of the node, the length of the longest chain of
//!   wires from a node without inputs. Nodes on a cycle come after the last layer.
//! - **Across** (`z`): the place within its layer, in the order the flat canvas shows them
//!   across the flow, so the two views agree.
//! - **Up** (`y`): every box stands on the ground; its height says how many values its first
//!   output holds (see [`box_height`]). Without a current check the size is unknown and the
//!   box is flat.
//!
//! Groups of the document become hulls around their members. [`OrbitCamera`] holds the
//! view; [`SpaceProjection`] maps a point of space to the screen with a parallel
//! projection, so no point can land at infinity. [`SpaceFrame::build`] decides what is drawn
//! (at most a fixed number of boxes and wires per frame, those nearest the middle of the
//! view first) and sorts it from back to front; [`SpaceFrame::hit_test`] finds the front box
//! under a point. Every function works in loops, never in recursion that grows with the
//! graph.

mod camera;
mod frame;
mod layout;

pub use camera::{
    FIT_SHARE, OrbitCamera, PITCH_LIMIT_DEGREES, PITCH_STEP_DEGREES, SpaceProjection,
    YAW_STEP_DEGREES, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP,
};
pub use frame::{
    BOX_LIMIT, DrawnBox, DrawnFace, FaceSide, LABEL_LIMIT, SpaceFrame, SpaceItem, WIRE_LIMIT,
};
pub use layout::{
    FOOTPRINT, HEIGHT_PER_DOUBLING, LANE_PITCH, LAYER_PITCH, MAX_HEIGHT, MIN_HEIGHT, SpaceGroup,
    SpaceKey, SpaceLayout, SpaceNode, SpaceSize, SpaceWire, Vec3, box_height,
};

#[cfg(doc)]
use crate::GraphDoc;
