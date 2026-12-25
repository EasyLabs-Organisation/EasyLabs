//! Settings of the editor: sizes from the design tokens, zoom range, history length,
//! detail levels.

use crate::NodeMetrics;

/// The smallest and largest zoom factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomRange {
    /// The smallest factor; larger than 0.
    pub min: f32,
    /// The largest factor; at least `min`.
    pub max: f32,
}

impl Default for ZoomRange {
    /// 0.25 to 2.0.
    fn default() -> Self {
        Self {
            min: 0.25,
            max: 2.0,
        }
    }
}

impl ZoomRange {
    /// The range from `min` to `max`. Both must be finite, `min` larger than 0 and not
    /// larger than `max`.
    pub fn new(min: f32, max: f32) -> Result<Self, ConfigError> {
        let range = Self { min, max };
        range.check()?;
        Ok(range)
    }

    fn check(&self) -> Result<(), ConfigError> {
        let valid =
            self.min.is_finite() && self.max.is_finite() && self.min > 0.0 && self.min <= self.max;
        if valid {
            Ok(())
        } else {
            Err(ConfigError::ZoomRange {
                min: self.min,
                max: self.max,
            })
        }
    }

    /// `zoom` moved into the range; a zoom that is not a number becomes 1 moved into the
    /// range.
    pub fn clamp(&self, zoom: f32) -> f32 {
        let zoom = if zoom.is_nan() { 1.0 } else { zoom };
        zoom.max(self.min).min(self.max)
    }
}

/// The sizes of the graph editor among the design tokens (`easylabs_theme::Sizing`), in
/// logical pixels at zoom 1.
///
/// This crate does not depend on `easylabs-theme`; whoever holds the tokens fills this
/// struct from them, field by field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorSizing {
    /// `node_min_width`.
    pub node_min_width: f32,
    /// `node_header_height`.
    pub node_header_height: f32,
    /// `node_row_height`.
    pub node_row_height: f32,
    /// `port_radius`: the drawn radius of a port.
    pub port_radius: f32,
    /// `port_hit_radius`: how far from its centre a port answers the pointer.
    pub port_hit_radius: f32,
    /// `wire_width`.
    pub wire_width: f32,
    /// `wire_hit_tolerance`: how far from a wire, on the screen, it answers the pointer.
    pub wire_hit_tolerance: f32,
    /// `grid_step`: the step of the arrow keys with Ctrl.
    pub grid_step: f32,
}

/// How much the editor draws at a zoom factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailLevel {
    /// Everything.
    Full,
    /// No names next to the ports.
    NoPortLabels,
    /// Only boxes with their titles.
    BlocksOnly,
}

/// The settings of the editor.
///
/// Nothing here is a fixed bound in code: the zoom range, the length of the history and
/// the thresholds of the detail levels are settings.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorConfig {
    /// The zoom range; default 0.25 to 2.0.
    pub zoom: ZoomRange,
    /// How many steps the history keeps; default 1000.
    pub history_limit: usize,
    /// Below this zoom the names of the ports are hidden; default 0.6.
    pub lod_hide_port_labels: f32,
    /// Below this zoom only boxes with titles are drawn; default 0.35.
    pub lod_blocks_only: f32,
    /// From this zoom on, tensor shapes stand at the wires; below only at the wire under the
    /// pointer, in focus or selected. Default 0.75.
    pub lod_shape_labels: f32,
    /// From this zoom on the texts of a node can be read with ease; a graph that is whole in
    /// the window only below it opens at its beginning instead. Default 0.7.
    pub readable_zoom: f32,
    /// The step of Ctrl+arrow, in canvas units; four times with Shift.
    pub grid_step: f32,
    /// The sizes of a node.
    pub metrics: NodeMetrics,
    /// How far from a wire, on the screen, it answers the pointer.
    pub wire_hit_tolerance: f32,
    /// The drawn width of a wire.
    pub wire_width: f32,
    /// Zoom per pixel of mouse wheel with Ctrl: the factor is `exp(pixels × speed)`;
    /// default 0.002.
    pub wheel_zoom_speed: f32,
    /// The factor of one Ctrl+`=` or Ctrl+`-`; default 1.25.
    pub key_zoom_factor: f32,
    /// How far, in screen pixels, the pointer has to move from where it took hold before nodes
    /// or a wire follow it; less is a click. Default 4, as on the desktops.
    pub drag_distance: f32,
    /// How far Alt+arrow moves the view, in screen pixels; default 64.
    pub key_pan_step: f32,
    /// The margin around the content when the view is fitted, in screen pixels; default 32.
    pub fit_margin: f32,
}

impl EditorConfig {
    /// The settings with the sizes from the design tokens and every other value at its
    /// default.
    pub fn from_sizing(sizing: &EditorSizing) -> Self {
        Self {
            zoom: ZoomRange::default(),
            history_limit: 1000,
            lod_hide_port_labels: 0.6,
            lod_blocks_only: 0.35,
            lod_shape_labels: 0.75,
            readable_zoom: 0.7,
            grid_step: sizing.grid_step,
            metrics: NodeMetrics {
                header_height: sizing.node_header_height,
                row_height: sizing.node_row_height,
                min_width: sizing.node_min_width,
                port_radius: sizing.port_radius,
                port_hit_radius: sizing.port_hit_radius,
            },
            wire_hit_tolerance: sizing.wire_hit_tolerance,
            wire_width: sizing.wire_width,
            wheel_zoom_speed: 0.002,
            key_zoom_factor: 1.25,
            drag_distance: 4.0,
            key_pan_step: 64.0,
            fit_margin: 32.0,
        }
    }

    /// Checks that the settings can be used: the zoom range is valid, every size and
    /// threshold is a finite number larger than 0, the hit radius of a port is at least its
    /// drawn radius, and blocks-only starts below hidden port names.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.zoom.check()?;
        let positive = [
            ("lod_hide_port_labels", self.lod_hide_port_labels),
            ("lod_blocks_only", self.lod_blocks_only),
            ("lod_shape_labels", self.lod_shape_labels),
            ("readable_zoom", self.readable_zoom),
            ("grid_step", self.grid_step),
            ("metrics.header_height", self.metrics.header_height),
            ("metrics.row_height", self.metrics.row_height),
            ("metrics.min_width", self.metrics.min_width),
            ("metrics.port_radius", self.metrics.port_radius),
            ("metrics.port_hit_radius", self.metrics.port_hit_radius),
            ("wire_hit_tolerance", self.wire_hit_tolerance),
            ("wire_width", self.wire_width),
            ("wheel_zoom_speed", self.wheel_zoom_speed),
            ("key_zoom_factor", self.key_zoom_factor),
            ("drag_distance", self.drag_distance),
            ("key_pan_step", self.key_pan_step),
        ];
        if let Some((name, _)) = positive
            .iter()
            .find(|(_, value)| !(value.is_finite() && *value > 0.0))
        {
            return Err(ConfigError::NotPositive { what: name });
        }
        if !(self.fit_margin.is_finite() && self.fit_margin >= 0.0) {
            return Err(ConfigError::NotPositive { what: "fit_margin" });
        }
        if self.metrics.port_hit_radius < self.metrics.port_radius {
            return Err(ConfigError::HitRadius {
                hit: self.metrics.port_hit_radius,
                drawn: self.metrics.port_radius,
            });
        }
        if self.lod_blocks_only > self.lod_hide_port_labels {
            return Err(ConfigError::DetailLevels {
                blocks_only: self.lod_blocks_only,
                hide_port_labels: self.lod_hide_port_labels,
            });
        }
        Ok(())
    }

    /// How much to draw at `zoom`.
    pub fn detail(&self, zoom: f32) -> DetailLevel {
        if zoom < self.lod_blocks_only {
            DetailLevel::BlocksOnly
        } else if zoom < self.lod_hide_port_labels {
            DetailLevel::NoPortLabels
        } else {
            DetailLevel::Full
        }
    }

    /// Whether every wire carries its tensor shape at `zoom`. Below the threshold only the
    /// wire under the pointer, in focus or selected does.
    pub fn shows_shape_labels(&self, zoom: f32) -> bool {
        zoom >= self.lod_shape_labels
    }
}

/// Why settings cannot be used. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ConfigError {
    /// The zoom range is empty, not finite or reaches 0.
    #[error("the zoom range {min} to {max} is not usable")]
    ZoomRange {
        /// The smallest factor given.
        min: f32,
        /// The largest factor given.
        max: f32,
    },
    /// A size, threshold or speed is not a finite number larger than 0.
    #[error("{what} has to be a finite number larger than 0")]
    NotPositive {
        /// The name of the setting.
        what: &'static str,
    },
    /// A port would answer the pointer only inside its drawn circle.
    #[error("the hit radius {hit} of a port is smaller than its drawn radius {drawn}")]
    HitRadius {
        /// The hit radius.
        hit: f32,
        /// The drawn radius.
        drawn: f32,
    },
    /// "Blocks only" would start above "no port names".
    #[error(
        "blocks-only ({blocks_only}) has to start at or below hidden port names ({hide_port_labels})"
    )]
    DetailLevels {
        /// `lod_blocks_only`.
        blocks_only: f32,
        /// `lod_hide_port_labels`.
        hide_port_labels: f32,
    },
}

impl ConfigError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ZoomRange { .. } => "EL-GRAPH-201",
            Self::NotPositive { .. } => "EL-GRAPH-202",
            Self::HitRadius { .. } => "EL-GRAPH-203",
            Self::DetailLevels { .. } => "EL-GRAPH-204",
        }
    }
}
