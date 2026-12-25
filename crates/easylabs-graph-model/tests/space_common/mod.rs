//! Shared helpers of the tests of the view in space: documents, an independent projection
//! in f64 and an independent hit test by casting a ray.
#![allow(dead_code)]

use easylabs_graph_model::space::{OrbitCamera, SpaceLayout, Vec3};
use easylabs_graph_model::testing::{GraphShape, shaped_graph, synthetic_graph};
use easylabs_graph_model::{Annotations, GraphDoc, PortCatalog, ScreenPoint, ScreenRect};
use easylabs_ir::{DType, Dim, PortRef, TensorType};

/// A document of `nodes` nodes wired as `shape`, with its catalog.
pub fn shaped_doc(shape: GraphShape, nodes: usize) -> (GraphDoc, PortCatalog) {
    let built = shaped_graph(shape, nodes, 7);
    let (doc, _) = GraphDoc::new(built.graph, built.layout).expect("a synthetic graph is valid");
    (doc, built.catalog)
}

/// A densely wired document of `nodes` nodes.
pub fn dense_doc(nodes: usize) -> (GraphDoc, PortCatalog) {
    let built = synthetic_graph(nodes, 2, 11);
    let (doc, _) = GraphDoc::new(built.graph, built.layout).expect("a synthetic graph is valid");
    (doc, built.catalog)
}

/// Shapes for every node of `doc`: `f32[batch, 2^(i mod 12)]`, so heights differ.
pub fn shapes_for(doc: &GraphDoc) -> Annotations {
    let mut annotations = Annotations::new(doc.stamp());
    for (index, node) in doc.graph().nodes.iter().enumerate() {
        annotations.port_types.insert(
            PortRef {
                node: node.id.clone(),
                port: "out".to_owned(),
            },
            TensorType {
                dtype: DType::F32,
                shape: vec![
                    Dim::Symbol("batch".to_owned()),
                    Dim::Fixed(1 << (index % 12)),
                ],
            },
        );
    }
    annotations
}

pub fn viewport() -> ScreenRect {
    ScreenRect::from_corners(ScreenPoint::new(10.0, 20.0), ScreenPoint::new(810.0, 620.0))
}

/// The projection of the camera as an independent computation in f64: the rotation as a
/// product of two rotation matrices, applied by matrix multiplication.
pub struct Oracle {
    rotation: [[f64; 3]; 3],
    target: [f64; 3],
    scale: f64,
    middle: [f64; 2],
}

fn multiply(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut product = [[0.0; 3]; 3];
    for (row, line) in product.iter_mut().enumerate() {
        for (column, cell) in line.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    product
}

impl Oracle {
    pub fn new(camera: &OrbitCamera, layout: &SpaceLayout, viewport: ScreenRect) -> Self {
        let yaw = f64::from(camera.yaw_degrees()).to_radians();
        let pitch = f64::from(camera.pitch_degrees()).to_radians();
        // Turning about the upright axis, then tilting about the horizontal screen axis.
        let about_up = [
            [yaw.cos(), 0.0, yaw.sin()],
            [0.0, 1.0, 0.0],
            [-yaw.sin(), 0.0, yaw.cos()],
        ];
        let about_side = [
            [1.0, 0.0, 0.0],
            [0.0, pitch.cos(), -pitch.sin()],
            [0.0, pitch.sin(), pitch.cos()],
        ];
        let shift = camera.shift();
        let width = f64::from(viewport.width()).max(1.0);
        let height = f64::from(viewport.height()).max(1.0);
        let radius = f64::from(layout.radius).max(1.0);
        Self {
            rotation: multiply(about_side, about_up),
            target: [
                f64::from(layout.center.x) + f64::from(shift.x),
                f64::from(layout.center.y) + f64::from(shift.y),
                f64::from(layout.center.z) + f64::from(shift.z),
            ],
            scale: f64::from(camera.zoom()) * 0.9 * width.min(height) / (2.0 * radius),
            middle: [
                f64::from(viewport.center().x),
                f64::from(viewport.center().y),
            ],
        }
    }

    /// Screen points per unit of space.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The distance of `point` from the point the camera looks at.
    pub fn reach(&self, point: Vec3) -> f64 {
        let q = [
            f64::from(point.x) - self.target[0],
            f64::from(point.y) - self.target[1],
            f64::from(point.z) - self.target[2],
        ];
        (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt()
    }

    /// Screen x, screen y and depth (larger: farther) of `point`.
    pub fn project(&self, point: Vec3) -> [f64; 3] {
        let q = [
            f64::from(point.x) - self.target[0],
            f64::from(point.y) - self.target[1],
            f64::from(point.z) - self.target[2],
        ];
        let r: Vec<f64> = (0..3)
            .map(|row| (0..3).map(|k| self.rotation[row][k] * q[k]).sum())
            .collect();
        [
            self.middle[0] + self.scale * r[0],
            self.middle[1] - self.scale * r[1],
            -r[2],
        ]
    }

    /// The node (index in the layout) whose box a ray through the screen point `point`
    /// meets first, coming from the viewer: the slab method on every box, in f64.
    pub fn ray_hit(&self, layout: &SpaceLayout, point: ScreenPoint) -> Option<usize> {
        let view = [
            (f64::from(point.x) - self.middle[0]) / self.scale,
            -(f64::from(point.y) - self.middle[1]) / self.scale,
        ];
        // The rotation is orthonormal: its transpose turns back. The ray starts in the
        // screen plane and runs along the direction toward the viewer.
        let back = |v: [f64; 3]| -> [f64; 3] {
            [0, 1, 2].map(|column| (0..3).map(|row| self.rotation[row][column] * v[row]).sum())
        };
        let origin_rel = back([view[0], view[1], 0.0]);
        let origin = [0, 1, 2].map(|axis| self.target[axis] + origin_rel[axis]);
        let toward = back([0.0, 0.0, 1.0]);
        let mut best: Option<(f64, usize)> = None;
        for (index, node) in layout.nodes.iter().enumerate() {
            let low = node.min();
            let high = node.max();
            let low = [low.x, low.y, low.z].map(f64::from);
            let high = [high.x, high.y, high.z].map(f64::from);
            let mut enter = f64::NEG_INFINITY;
            let mut leave = f64::INFINITY;
            let mut missed = false;
            for axis in 0..3 {
                if toward[axis].abs() < 1e-12 {
                    if origin[axis] < low[axis] || origin[axis] > high[axis] {
                        missed = true;
                    }
                    continue;
                }
                let a = (low[axis] - origin[axis]) / toward[axis];
                let b = (high[axis] - origin[axis]) / toward[axis];
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
            if missed || enter > leave {
                continue;
            }
            // The point of the box nearest the viewer is at the largest parameter.
            if best.is_none_or(|(nearest, _)| leave > nearest) {
                best = Some((leave, index));
            }
        }
        best.map(|(_, index)| index)
    }
}
