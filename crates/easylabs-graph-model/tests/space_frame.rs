//! One frame of the view in space: the hit test agrees with a ray cast in f64, the order
//! from back to front agrees with it, and large graphs draw at most a fixed number of
//! elements and say so.

mod space_common;

use easylabs_api::Generator;
use easylabs_graph_model::space::{
    BOX_LIMIT, FaceSide, LABEL_LIMIT, OrbitCamera, SpaceFrame, SpaceItem, SpaceLayout, WIRE_LIMIT,
    ZOOM_MAX,
};
use easylabs_graph_model::testing::GraphShape;
use easylabs_graph_model::{ScreenPoint, ScreenRect};
use space_common::{Oracle, dense_doc, shaped_doc, shapes_for, viewport};

fn layout(shape: GraphShape, nodes: usize) -> SpaceLayout {
    let (doc, catalog) = shaped_doc(shape, nodes);
    let shapes = shapes_for(&doc);
    SpaceLayout::build(&doc, &catalog, Some(&shapes))
}

fn frame(layout: &SpaceLayout, camera: &OrbitCamera) -> SpaceFrame {
    SpaceFrame::build(layout, camera, viewport(), &[], None, BOX_LIMIT, WIRE_LIMIT)
}

fn distance_to_segment(point: ScreenPoint, a: ScreenPoint, b: ScreenPoint) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((point.x - a.x) * dx + (point.y - a.y) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.x + t * dx - point.x, a.y + t * dy - point.y);
    (cx * cx + cy * cy).sqrt()
}

/// Whether `point` lies within `tolerance` of an edge of a face of the drawn box of `node`.
fn near_an_edge(frame: &SpaceFrame, node: Option<usize>, point: ScreenPoint) -> bool {
    let Some(drawn) = node.and_then(|node| frame.drawn(node)) else {
        return false;
    };
    drawn.faces.iter().any(|face| {
        (0..4).any(|index| {
            distance_to_segment(point, face.corners[index], face.corners[(index + 1) % 4]) < 0.05
        })
    })
}

#[test]
fn the_hit_test_agrees_with_a_ray_cast_in_f64() {
    let mut generator = Generator::new(77);
    let layouts = [
        layout(GraphShape::Wide, 96),
        layout(GraphShape::Chain, 12),
        {
            let (doc, catalog) = dense_doc(60);
            let shapes = shapes_for(&doc);
            SpaceLayout::build(&doc, &catalog, Some(&shapes))
        },
    ];
    let mut compared = 0;
    let mut hits = 0;
    let mut near_edges = 0;
    for layout in &layouts {
        for _ in 0..60 {
            let camera = OrbitCamera::new(
                generator.unit() * 360.0 - 180.0,
                generator.unit() * 180.0 - 90.0,
                0.5 + generator.unit() * 3.0,
            );
            let frame = frame(layout, &camera);
            let oracle = Oracle::new(&camera, layout, viewport());
            for _ in 0..200 {
                let point = ScreenPoint::new(
                    10.0 + generator.unit() * 800.0,
                    20.0 + generator.unit() * 600.0,
                );
                let found = frame.hit_test(point);
                let expected = oracle.ray_hit(layout, point);
                compared += 1;
                hits += usize::from(expected.is_some());
                if found != expected {
                    // Only exactly on an edge may rounding pick the neighbour.
                    assert!(
                        near_an_edge(&frame, found, point) || near_an_edge(&frame, expected, point),
                        "camera {camera:?}, point {point:?}: hit {found:?}, ray {expected:?}"
                    );
                    near_edges += 1;
                }
            }
        }
    }
    assert!(
        hits > compared / 10,
        "the points must hit boxes often: {hits} of {compared}"
    );
    assert!(
        near_edges * 100 < compared,
        "{near_edges} of {compared} on edges"
    );
}

#[test]
fn boxes_are_drawn_from_back_to_front_as_the_ray_sees_them() {
    // For points on the screen, the box drawn last there (the painter's answer) is the box
    // a ray from the viewer meets first.
    let mut generator = Generator::new(3);
    // Layers of equal width, and layers of different widths (dense wiring).
    let (doc, catalog) = dense_doc(150);
    let shapes = shapes_for(&doc);
    let dense = SpaceLayout::build(&doc, &catalog, Some(&shapes));
    let widths: std::collections::BTreeSet<usize> = dense.nodes.iter().map(|n| n.lanes).collect();
    assert!(
        widths.len() > 2,
        "the dense graph has layers of different widths: {widths:?}"
    );
    let layouts = [layout(GraphShape::Wide, 128), dense];
    for layout in layouts
        .iter()
        .flat_map(|layout| std::iter::repeat_n(layout, 60))
    {
        let camera = OrbitCamera::new(
            generator.unit() * 360.0 - 180.0,
            generator.unit() * 180.0 - 90.0,
            1.0 + generator.unit() * 2.0,
        );
        let frame = frame(layout, &camera);
        let oracle = Oracle::new(&camera, layout, viewport());
        let depths: Vec<f32> = frame.items.iter().map(SpaceItem::depth).collect();
        assert!(
            depths.windows(2).all(|pair| pair[0] >= pair[1]),
            "items are sorted farthest first"
        );
        for _ in 0..200 {
            let point = ScreenPoint::new(
                10.0 + generator.unit() * 800.0,
                20.0 + generator.unit() * 600.0,
            );
            let painted_last = frame
                .boxes()
                .filter(|drawn| drawn.faces.iter().any(|face| face.contains(point)));
            let painted_last = painted_last.last().map(|drawn| drawn.node);
            let expected = oracle.ray_hit(layout, point);
            if painted_last != expected {
                assert!(
                    near_an_edge(&frame, painted_last, point)
                        || near_an_edge(&frame, expected, point),
                    "{camera:?} {point:?}: painted {painted_last:?}, ray {expected:?}"
                );
            }
        }
    }
}

#[test]
fn only_faces_toward_the_viewer_are_drawn() {
    let layout = layout(GraphShape::Chain, 3);
    let from_above = frame(&layout, &OrbitCamera::new(-35.0, 30.0, 1.0));
    for drawn in from_above.boxes() {
        let sides: Vec<FaceSide> = drawn.faces.iter().map(|face| face.side).collect();
        assert_eq!(drawn.faces.len(), 3, "{sides:?}");
        assert!(sides.contains(&FaceSide::Top) && !sides.contains(&FaceSide::Bottom));
    }
    let from_below = frame(&layout, &OrbitCamera::new(-35.0, -30.0, 1.0));
    for drawn in from_below.boxes() {
        let sides: Vec<FaceSide> = drawn.faces.iter().map(|face| face.side).collect();
        assert!(sides.contains(&FaceSide::Bottom) && !sides.contains(&FaceSide::Top));
    }
    let straight_down = frame(&layout, &OrbitCamera::new(0.0, 90.0, 1.0));
    for drawn in straight_down.boxes() {
        let sides: Vec<FaceSide> = drawn.faces.iter().map(|face| face.side).collect();
        assert_eq!(sides, [FaceSide::Top], "faces seen edge-on are left out");
    }
}

#[test]
fn a_large_graph_draws_at_most_the_limit_and_says_how_many_it_left_out() {
    for (shape, nodes) in [
        (GraphShape::Wide, 10_000),
        (GraphShape::Dense, 10_000),
        (GraphShape::Chain, 3_000),
    ] {
        let layout = layout(shape, nodes);
        // The focus on a node near the edge of what is in reach.
        let focus = layout.nodes.len() / 3;
        let frame = SpaceFrame::build(
            &layout,
            &OrbitCamera::default(),
            viewport(),
            &[focus],
            Some(focus),
            BOX_LIMIT,
            WIRE_LIMIT,
        );
        assert_eq!(frame.total, nodes);
        assert!(frame.shown <= BOX_LIMIT, "{} boxes", frame.shown);
        assert_eq!(frame.boxes().count(), frame.shown);
        assert!(frame.wires_shown <= WIRE_LIMIT);
        let wires = frame
            .items
            .iter()
            .filter(|item| matches!(item, SpaceItem::Wire { .. }))
            .count();
        assert_eq!(wires, frame.wires_shown);
        assert!(
            frame.boxes().filter(|drawn| drawn.labeled).count() <= LABEL_LIMIT + 1,
            "labels are limited"
        );
        assert!(frame.capped, "{shape:?}: {} in reach", frame.shown);
        assert!(
            frame.drawn(focus).is_some(),
            "the focused box is always drawn"
        );
        assert!(
            frame
                .drawn(focus)
                .is_some_and(|drawn| drawn.current && drawn.labeled)
        );
        // Zoomed far in, only what is in sight is drawn, and nothing is cut.
        let mut close = OrbitCamera::new(-35.0, 30.0, ZOOM_MAX);
        close.look_at(easylabs_graph_model::space::Vec3::new(
            layout.nodes[focus].ground.x - layout.center.x,
            0.0,
            layout.nodes[focus].ground.z - layout.center.z,
        ));
        let near = frame_with(&layout, &close, focus);
        assert!(near.shown < BOX_LIMIT);
        assert!(near.drawn(focus).is_some());
    }
    // A small limit is kept as well.
    let layout = layout(GraphShape::Wide, 500);
    let small = SpaceFrame::build(
        &layout,
        &OrbitCamera::default(),
        viewport(),
        &[],
        None,
        10,
        5,
    );
    assert_eq!((small.shown, small.capped), (10, true));
    assert!(small.wires_shown <= 5);
    let none = SpaceFrame::build(
        &layout,
        &OrbitCamera::default(),
        viewport(),
        &[],
        None,
        0,
        0,
    );
    assert_eq!((none.shown, none.wires_shown), (0, 0));
    assert!(none.capped);
}

fn frame_with(layout: &SpaceLayout, camera: &OrbitCamera, focus: usize) -> SpaceFrame {
    SpaceFrame::build(
        layout,
        camera,
        viewport(),
        &[focus],
        Some(focus),
        BOX_LIMIT,
        WIRE_LIMIT,
    )
}

#[test]
fn the_kept_boxes_are_the_ones_nearest_the_middle_of_the_view() {
    let layout = layout(GraphShape::Wide, 4_000);
    let frame = SpaceFrame::build(
        &layout,
        &OrbitCamera::default(),
        viewport(),
        &[],
        None,
        200,
        WIRE_LIMIT,
    );
    let middle = viewport().center();
    let distance = |node: usize| {
        let (at, _) = frame.projection.project(layout.nodes[node].center());
        (at.x - middle.x).hypot(at.y - middle.y)
    };
    let kept: Vec<usize> = frame.boxes().map(|drawn| drawn.node).collect();
    let farthest_kept = kept.iter().map(|node| distance(*node)).fold(0.0, f32::max);
    let reach = viewport().expand(1.0);
    let closest_left_out = (0..layout.nodes.len())
        .filter(|node| !kept.contains(node))
        .filter(|node| reach.contains(frame.projection.project(layout.nodes[*node].center()).0))
        .map(distance)
        .fold(f32::MAX, f32::min);
    assert!(
        farthest_kept <= closest_left_out,
        "{farthest_kept} > {closest_left_out}"
    );
}

#[test]
fn empty_single_and_degenerate_frames_are_finite() {
    let empty = layout(GraphShape::Chain, 0);
    let blank = frame(&empty, &OrbitCamera::default());
    assert_eq!((blank.shown, blank.total, blank.capped), (0, 0, false));
    assert!(blank.items.is_empty());
    assert_eq!(blank.hit_test(viewport().center()), None);

    let single = layout(GraphShape::Chain, 1);
    for camera in [
        OrbitCamera::default(),
        OrbitCamera::new(0.0, 90.0, ZOOM_MAX),
        OrbitCamera::new(180.0, -90.0, 0.0),
    ] {
        let frame = frame(&single, &camera);
        assert_eq!(frame.shown, 1);
        let drawn = frame.drawn(0).expect("drawn");
        assert!(
            drawn
                .faces
                .iter()
                .all(|face| face.corners.iter().all(|c| c.is_finite()))
        );
        assert_eq!(frame.hit_test(viewport().center()), Some(0), "{camera:?}");
        assert_eq!(frame.hit_test(ScreenPoint::new(f32::NAN, 0.0)), None);
    }

    let broken = ScreenRect {
        min: ScreenPoint::new(f32::NAN, f32::INFINITY),
        max: ScreenPoint::new(0.0, f32::NEG_INFINITY),
    };
    let wide = layout(GraphShape::Wide, 300);
    let frame = SpaceFrame::build(&wide, &OrbitCamera::default(), broken, &[], Some(0), 50, 50);
    for item in &frame.items {
        assert!(item.depth().is_finite());
    }
}
