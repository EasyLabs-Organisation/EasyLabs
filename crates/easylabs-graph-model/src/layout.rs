//! Where the nodes of a graph stand on the canvas: the side file `graphs/<name>.layout.json`.
//!
//! The graph file is the format of the core and refuses unknown fields, so nothing of the
//! editor goes into it. Moving a node therefore does not change the fingerprint of the
//! graph. `easylabs-core` reads and writes the file beside its graph.

use crate::{FlowDirection, NodeGroup, StoredPlaces, check_groups};
use easylabs_ir::{NodeId, ReadError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The version of the layout format this build writes. Version 2 added groups and the
/// places per flow direction; files of version 1 are read and taken as version 2.
pub const LAYOUT_SCHEMA_VERSION: u32 = 2;

/// The oldest version of the layout format this build reads.
pub const OLDEST_LAYOUT_SCHEMA_VERSION: u32 = 1;

/// The fields that version 2 added; a file of version 1 must not have them.
const FIELDS_OF_VERSION_2: [&str; 3] = ["groups", "flow", "other_flows"];

/// The saved view of a graph: what was in the middle and how far it was zoomed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedView {
    /// The canvas point in the middle of the view.
    pub center: [f32; 2],
    /// The zoom factor; larger than 0.
    pub zoom: f32,
}

/// The layout of one graph.
///
/// Written with [`GraphLayout::to_json`] and
/// [`easylabs_ir::write_atomic`]; read with [`GraphLayout::from_json`]. A node without a
/// place gets one from [`auto_layout`](crate::auto_layout); places of nodes that no longer
/// exist are dropped by [`GraphDoc::new`](crate::GraphDoc::new) and reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphLayout {
    /// The version of the format, [`LAYOUT_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The top left corner of every placed node, in canvas units.
    #[serde(default)]
    pub positions: BTreeMap<NodeId, [f32; 2]>,
    /// The top left corner of the fixed node "Model output", if it was placed.
    #[serde(default)]
    pub output_anchor: Option<[f32; 2]>,
    /// The view when the graph was last saved.
    #[serde(default)]
    pub view: Option<SavedView>,
    /// The groups of nodes (version 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<NodeGroup>,
    /// The flow direction `positions` and `output_anchor` are for (version 2).
    #[serde(default, skip_serializing_if = "is_default_flow")]
    pub flow: FlowDirection,
    /// The places of the other flow directions, kept for a switch back (version 2). Never
    /// holds `flow` itself.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub other_flows: BTreeMap<FlowDirection, StoredPlaces>,
}

fn is_default_flow(flow: &FlowDirection) -> bool {
    *flow == FlowDirection::default()
}

impl Default for GraphLayout {
    fn default() -> Self {
        Self::empty()
    }
}

impl GraphLayout {
    /// A layout without any place: every node will be arranged automatically.
    pub fn empty() -> Self {
        Self {
            schema_version: LAYOUT_SCHEMA_VERSION,
            positions: BTreeMap::new(),
            output_anchor: None,
            view: None,
            groups: Vec::new(),
            flow: FlowDirection::default(),
            other_flows: BTreeMap::new(),
        }
    }

    /// Reads a layout from the bytes of a JSON file, with the strict reader of
    /// `easylabs-ir`. A file of version 1 is taken as version 2 without groups, in the flow
    /// from left to right; the result always has [`LAYOUT_SCHEMA_VERSION`].
    ///
    /// Refused are: what the strict reader refuses, a schema version outside
    /// [`OLDEST_LAYOUT_SCHEMA_VERSION`]..=[`LAYOUT_SCHEMA_VERSION`], an unknown or missing
    /// field (also a field of version 2 in a file of version 1), a structure written as a
    /// list instead of an object, a coordinate that does not fit a finite `f32`, a zoom
    /// that is not larger than 0, groups that break the rules of [`check_groups`], and
    /// stored places of the current flow direction.
    pub fn from_json(bytes: &[u8]) -> Result<Self, LayoutError> {
        let value = easylabs_ir::parse(bytes).map_err(LayoutError::Read)?;
        let stated = value.get("schema_version").and_then(Value::as_u64);
        let readable = u64::from(OLDEST_LAYOUT_SCHEMA_VERSION)..=u64::from(LAYOUT_SCHEMA_VERSION);
        if let Some(found) = stated.filter(|found| !readable.contains(found)) {
            return Err(LayoutError::UnsupportedSchemaVersion {
                found,
                supported: LAYOUT_SCHEMA_VERSION,
            });
        }
        check_written_with_names(&value)?;
        if stated == Some(1)
            && let Some(field) = FIELDS_OF_VERSION_2
                .iter()
                .find(|field| value.get(**field).is_some())
        {
            return Err(LayoutError::Format {
                detail: format!("the field \"{field}\" needs schema version 2"),
            });
        }
        let mut layout: Self =
            serde_json::from_value(value).map_err(|error| LayoutError::Format {
                detail: error.to_string(),
            })?;
        layout.schema_version = LAYOUT_SCHEMA_VERSION;
        layout.check_finite()?;
        check_groups(&layout.groups).map_err(|detail| LayoutError::InvalidGroups { detail })?;
        if layout.other_flows.contains_key(&layout.flow) {
            return Err(LayoutError::Format {
                detail: "the places of the current flow direction are stored twice".to_owned(),
            });
        }
        Ok(layout)
    }

    /// The layout as the bytes of a JSON file: indented, with a final line break.
    ///
    /// Fails with [`LayoutError::NotFinite`] if a coordinate is not finite.
    pub fn to_json(&self) -> Result<Vec<u8>, LayoutError> {
        self.check_finite()?;
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| LayoutError::Format {
            detail: error.to_string(),
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    fn check_finite(&self) -> Result<(), LayoutError> {
        let finite = |pair: &[f32; 2]| pair.iter().all(|value| value.is_finite());
        let stored = self.other_flows.values().map(|places| &places.positions);
        for positions in std::iter::once(&self.positions).chain(stored) {
            if let Some((node, _)) = positions.iter().find(|(_, place)| !finite(place)) {
                return Err(LayoutError::NotFinite {
                    what: format!("the place of node \"{node}\""),
                });
            }
        }
        let mut stored_anchors = self
            .other_flows
            .values()
            .filter_map(|places| places.output_anchor);
        if stored_anchors.any(|anchor| !finite(&anchor)) {
            return Err(LayoutError::NotFinite {
                what: "the place of the model output".to_owned(),
            });
        }
        if self
            .output_anchor
            .as_ref()
            .is_some_and(|anchor| !finite(anchor))
        {
            return Err(LayoutError::NotFinite {
                what: "the place of the model output".to_owned(),
            });
        }
        if let Some(view) = &self.view
            && (!finite(&view.center) || !view.zoom.is_finite() || view.zoom <= 0.0)
        {
            return Err(LayoutError::NotFinite {
                what: "the saved view".to_owned(),
            });
        }
        Ok(())
    }
}

/// Refuses the layout or its view written as a list of values instead of an object; the
/// derived decoding would take the fields by position.
fn check_written_with_names(layout: &Value) -> Result<(), LayoutError> {
    let list = |what: &str| LayoutError::Format {
        detail: format!("{what} is a list, expected an object with named fields"),
    };
    if layout.is_array() {
        return Err(list("the layout"));
    }
    if layout.get("view").is_some_and(Value::is_array) {
        return Err(list("the view"));
    }
    Ok(())
}

/// Why a layout file could not be read or written. Each kind has a stable code; an error of
/// the strict reader keeps its own code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    /// The strict reader refused the bytes.
    #[error(transparent)]
    Read(ReadError),
    /// The JSON is not a layout: a field is unknown, missing or of the wrong kind.
    #[error("the file is not a graph layout: {detail}")]
    Format {
        /// What did not fit.
        detail: String,
    },
    /// The file was written in a version of the format this build does not read.
    #[error("layout format version {found} is not supported; this build reads {supported}")]
    UnsupportedSchemaVersion {
        /// The version in the file.
        found: u64,
        /// The version this build reads.
        supported: u32,
    },
    /// A coordinate or the zoom is not a usable number.
    #[error("{what} is not a finite number")]
    NotFinite {
        /// What was not finite.
        what: String,
    },
    /// The groups break a rule of [`check_groups`].
    #[error("the groups of the layout do not fit together: {detail}")]
    InvalidGroups {
        /// Which rule is broken.
        detail: String,
    },
}

impl LayoutError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read(error) => error.code(),
            Self::Format { .. } => "EL-GRAPH-101",
            Self::UnsupportedSchemaVersion { .. } => "EL-GRAPH-102",
            Self::NotFinite { .. } => "EL-GRAPH-103",
            Self::InvalidGroups { .. } => "EL-GRAPH-104",
        }
    }
}
