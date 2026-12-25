//! The camera of the view in space and the projection it makes.
//!
//! The camera turns about the upright axis (yaw), tilts about the horizontal axis of the
//! screen (pitch) and zooms. The projection is parallel: a point moves on the screen by
//! the same amount wherever it lies in depth, and no division by depth can make a point
//! infinite.
//!
//! With `t` the point the camera looks at, `s` the scale and `c` the middle of the view, a
//! point `p` lands at
//!
//! ```text
//! q  = p - t
//! x1 =  cos(yaw) * q.x + sin(yaw) * q.z
//! z1 = -sin(yaw) * q.x + cos(yaw) * q.z
//! y2 =  cos(pitch) * q.y - sin(pitch) * z1
//! z2 =  sin(pitch) * q.y + cos(pitch) * z1
//! screen = (c.x + s * x1, c.y - s * y2)
//! depth  = -z2            (larger: farther from the viewer)
//! ```
//!
//! The viewer looks along `-w`, with `w = (-cos(pitch) sin(yaw), sin(pitch),
//! cos(pitch) cos(yaw))`; a face whose outward normal points along `w` is seen. The scale is
//! `zoom * 0.9 * min(width, height) / (2 * radius)`, so that at zoom 1 everything fits.

use super::layout::{SpaceLayout, Vec3};
use crate::{ScreenPoint, ScreenRect, ScreenVec};

/// The pitch never goes beyond this, up or down, in degrees: straight from above or below.
pub const PITCH_LIMIT_DEGREES: f32 = 90.0;
/// The smallest zoom.
pub const ZOOM_MIN: f32 = 0.1;
/// The largest zoom: high enough that single boxes of a graph of many thousand nodes can
/// fill the view.
pub const ZOOM_MAX: f32 = 500.0;
/// One step of turning with the keyboard, in degrees.
pub const YAW_STEP_DEGREES: f32 = 15.0;
/// One step of tilting with the keyboard, in degrees.
pub const PITCH_STEP_DEGREES: f32 = 10.0;
/// One step of zooming with the keyboard: the zoom is multiplied or divided by it.
pub const ZOOM_STEP: f32 = 1.25;

/// How much of the view the graph fills after [`OrbitCamera::fit`].
pub const FIT_SHARE: f32 = 0.92;

/// The yaw a camera starts with, in degrees.
const START_YAW: f32 = -35.0;
/// The pitch a camera starts with, in degrees.
const START_PITCH: f32 = 30.0;

/// How the view in space looks at the graph: turned, tilted, zoomed, and moved off the
/// middle. Every change keeps the values in their bounds and ignores values that are not
/// finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    shift: Vec3,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: START_YAW,
            pitch: START_PITCH,
            zoom: 1.0,
            shift: Vec3::default(),
        }
    }
}

impl OrbitCamera {
    /// A camera with this yaw and pitch in degrees and this zoom, looking at the middle of
    /// the graph. Values out of bounds are brought into them; values that are not finite
    /// take those of the default camera.
    pub fn new(yaw_degrees: f32, pitch_degrees: f32, zoom: f32) -> Self {
        let mut camera = Self::default();
        camera.set_yaw(yaw_degrees);
        camera.set_pitch(pitch_degrees);
        camera.set_zoom(zoom);
        camera
    }

    /// The yaw in degrees, in `[-180, 180)`.
    pub fn yaw_degrees(&self) -> f32 {
        self.yaw
    }

    /// The pitch in degrees, in `[-90, 90]`.
    pub fn pitch_degrees(&self) -> f32 {
        self.pitch
    }

    /// The zoom, in `[ZOOM_MIN, ZOOM_MAX]`.
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// How far the point looked at lies from the middle of the graph.
    pub fn shift(&self) -> Vec3 {
        self.shift
    }

    /// Sets the yaw, wrapped into `[-180, 180)`.
    pub fn set_yaw(&mut self, degrees: f32) {
        if degrees.is_finite() {
            let wrapped = (degrees + 180.0).rem_euclid(360.0) - 180.0;
            // `rem_euclid` can round up to exactly 360 for tiny negative inputs.
            self.yaw = if wrapped >= 180.0 { -180.0 } else { wrapped };
        }
    }

    /// Sets the pitch, within `[-PITCH_LIMIT_DEGREES, PITCH_LIMIT_DEGREES]`.
    pub fn set_pitch(&mut self, degrees: f32) {
        if degrees.is_finite() {
            self.pitch = degrees.clamp(-PITCH_LIMIT_DEGREES, PITCH_LIMIT_DEGREES);
        }
    }

    /// Sets the zoom, within `[ZOOM_MIN, ZOOM_MAX]`.
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        }
    }

    /// Turns by `degrees` about the upright axis.
    pub fn turn(&mut self, degrees: f32) {
        if degrees.is_finite() {
            // In f64 so that a huge step does not lose the current angle.
            let sum = f64::from(self.yaw) + f64::from(degrees);
            self.set_yaw(sum.rem_euclid(360.0) as f32);
        }
    }

    /// Tilts by `degrees`; positive looks more from above.
    pub fn tilt(&mut self, degrees: f32) {
        if degrees.is_finite() {
            self.set_pitch((f64::from(self.pitch) + f64::from(degrees)).clamp(-1e3, 1e3) as f32);
        }
    }

    /// Multiplies the zoom by `factor` (a factor that is not positive is ignored).
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.set_zoom((f64::from(self.zoom) * f64::from(factor)).min(1e6) as f32);
        }
    }

    /// Moves the point looked at so that the picture follows a pointer moved by `delta`
    /// on the screen, under `projection`.
    pub fn pan(&mut self, delta: ScreenVec, projection: &SpaceProjection) {
        if !(delta.x.is_finite() && delta.y.is_finite()) {
            return;
        }
        let (right, up) = projection.screen_axes();
        let scale = projection.scale();
        let step = |value: f32| value / scale;
        let moved = Vec3::new(
            self.shift.x - right.x * step(delta.x) + up.x * step(delta.y),
            self.shift.y - right.y * step(delta.x) + up.y * step(delta.y),
            self.shift.z - right.z * step(delta.x) + up.z * step(delta.y),
        );
        if moved.is_finite() {
            self.shift = moved;
        }
    }

    /// Looks at `point` (relative to the middle of the graph) without turning or zooming.
    pub fn look_at(&mut self, offset: Vec3) {
        if offset.is_finite() {
            self.shift = offset;
        }
    }

    /// Looks at the middle of `layout` and zooms so that the box around it, seen from the
    /// current angles, fills [`FIT_SHARE`] of `viewport` in width or height (within the
    /// bounds of the zoom). Without nodes the zoom is 1.
    pub fn fit(&mut self, layout: &SpaceLayout, viewport: ScreenRect) {
        self.shift = Vec3::default();
        self.zoom = 1.0;
        if layout.nodes.is_empty() {
            return;
        }
        let projection = SpaceProjection::new(self, layout.center, layout.radius, viewport);
        let (low, high) = (layout.low, layout.high);
        let mut left = f32::MAX;
        let mut right = f32::MIN;
        let mut up = f32::MAX;
        let mut down = f32::MIN;
        for corner in 0..8 {
            let pick = |bit: usize, a: f32, b: f32| if corner & bit == 0 { a } else { b };
            let point = Vec3::new(
                pick(1, low.x, high.x),
                pick(2, low.y, high.y),
                pick(4, low.z, high.z),
            );
            let (at, _) = projection.project(point);
            left = left.min(at.x);
            right = right.max(at.x);
            up = up.min(at.y);
            down = down.max(at.y);
        }
        let width = finite_or(viewport.width(), 1.0).max(1.0);
        let height = finite_or(viewport.height(), 1.0).max(1.0);
        // Measured at zoom 1; an extent of almost nothing (a box seen edge-on) does not
        // count.
        let across = (right - left).max(1e-3);
        let along = (down - up).max(1e-3);
        self.set_zoom((FIT_SHARE * width / across).min(FIT_SHARE * height / along));
    }

    /// Back to the start: turned, tilted and zoomed as at first, looking at the middle.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The projection of one frame: from space to the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceProjection {
    cos_yaw: f32,
    sin_yaw: f32,
    cos_pitch: f32,
    sin_pitch: f32,
    scale: f32,
    target: Vec3,
    middle: ScreenPoint,
}

impl SpaceProjection {
    /// The projection of `camera` for a graph around `center` with `radius`, shown in
    /// `viewport`. A viewport without area counts as one point wide and high; a radius
    /// below 1 (or not finite) counts as 1.
    pub fn new(camera: &OrbitCamera, center: Vec3, radius: f32, viewport: ScreenRect) -> Self {
        let width = finite_or(viewport.width(), 1.0).max(1.0);
        let height = finite_or(viewport.height(), 1.0).max(1.0);
        let radius = finite_or(radius, 1.0).max(1.0);
        let middle = viewport.center();
        let middle = if middle.is_finite() {
            middle
        } else {
            ScreenPoint::new(0.0, 0.0)
        };
        let center = if center.is_finite() {
            center
        } else {
            Vec3::default()
        };
        let target = Vec3::new(
            center.x + camera.shift.x,
            center.y + camera.shift.y,
            center.z + camera.shift.z,
        );
        let (sin_yaw, cos_yaw) = camera.yaw.to_radians().sin_cos();
        let (sin_pitch, cos_pitch) = camera.pitch.to_radians().sin_cos();
        Self {
            cos_yaw,
            sin_yaw,
            cos_pitch,
            sin_pitch,
            scale: camera.zoom * 0.9 * width.min(height) / (2.0 * radius),
            target,
            middle,
        }
    }

    /// Screen points per unit of space.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Where `point` lands on the screen, and its depth (larger: farther away).
    pub fn project(&self, point: Vec3) -> (ScreenPoint, f32) {
        let q = Vec3::new(
            point.x - self.target.x,
            point.y - self.target.y,
            point.z - self.target.z,
        );
        let x1 = self.cos_yaw * q.x + self.sin_yaw * q.z;
        let z1 = -self.sin_yaw * q.x + self.cos_yaw * q.z;
        let y2 = self.cos_pitch * q.y - self.sin_pitch * z1;
        let z2 = self.sin_pitch * q.y + self.cos_pitch * z1;
        (
            ScreenPoint::new(
                self.middle.x + self.scale * x1,
                self.middle.y - self.scale * y2,
            ),
            -z2,
        )
    }

    /// The depth of `point` alone.
    pub fn depth(&self, point: Vec3) -> f32 {
        -self.toward_viewer().dot(Vec3::new(
            point.x - self.target.x,
            point.y - self.target.y,
            point.z - self.target.z,
        ))
    }

    /// The direction from the graph toward the viewer.
    pub fn toward_viewer(&self) -> Vec3 {
        Vec3::new(
            -self.cos_pitch * self.sin_yaw,
            self.sin_pitch,
            self.cos_pitch * self.cos_yaw,
        )
    }

    /// The directions in space that point right and up on the screen.
    pub fn screen_axes(&self) -> (Vec3, Vec3) {
        (
            Vec3::new(self.cos_yaw, 0.0, self.sin_yaw),
            Vec3::new(
                self.sin_pitch * self.sin_yaw,
                self.cos_pitch,
                -self.sin_pitch * self.cos_yaw,
            ),
        )
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
