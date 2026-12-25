//! The camera and the projection of the view in space: they agree with an independent
//! computation in f64, stay finite for every input, and keep their values in bounds.

mod space_common;

use easylabs_api::Generator;
use easylabs_graph_model::space::{
    FIT_SHARE, OrbitCamera, PITCH_LIMIT_DEGREES, SpaceLayout, SpaceProjection, Vec3, ZOOM_MAX,
    ZOOM_MIN,
};
use easylabs_graph_model::testing::GraphShape;
use easylabs_graph_model::{ScreenPoint, ScreenRect, ScreenVec};
use space_common::{Oracle, shaped_doc, shapes_for, viewport};

fn unit(generator: &mut Generator) -> f32 {
    generator.unit()
}

fn layout(nodes: usize) -> SpaceLayout {
    let (doc, catalog) = shaped_doc(GraphShape::Wide, nodes);
    let shapes = shapes_for(&doc);
    SpaceLayout::build(&doc, &catalog, Some(&shapes))
}

#[test]
fn the_projection_agrees_with_an_independent_computation_in_f64() {
    let layout = layout(200);
    let mut generator = Generator::new(42);
    let mut worst = 0.0f64;
    for _ in 0..400 {
        let mut camera = OrbitCamera::new(
            unit(&mut generator) * 720.0 - 360.0,
            unit(&mut generator) * 200.0 - 100.0,
            ZOOM_MIN + unit(&mut generator) * (ZOOM_MAX - ZOOM_MIN),
        );
        camera.look_at(Vec3::new(
            unit(&mut generator) * 10.0 - 5.0,
            unit(&mut generator) * 2.0,
            unit(&mut generator) * 10.0 - 5.0,
        ));
        let projection = SpaceProjection::new(&camera, layout.center, layout.radius, viewport());
        let oracle = Oracle::new(&camera, &layout, viewport());
        for node in layout.nodes.iter().step_by(7) {
            for point in [node.min(), node.max(), node.center()] {
                let (at, depth) = projection.project(point);
                let expected = oracle.project(point);
                // f32 holds about seven digits: the error grows with the distance from the
                // point looked at, and on the screen with the scale. Relative to both it
                // must stay at the level of f32 rounding.
                let reach = 1.0 + oracle.reach(point);
                let error = (f64::from(at.x) - expected[0])
                    .abs()
                    .max((f64::from(at.y) - expected[1]).abs());
                let relative = error / (oracle.scale() * reach);
                let depth_error = (f64::from(depth) - expected[2]).abs() / reach;
                let alone = (f64::from(projection.depth(point)) - expected[2]).abs() / reach;
                assert!(
                    relative <= 1e-6 && depth_error <= 1e-6 && alone <= 1e-6,
                    "camera {camera:?}, point {point:?}: got {at:?} depth {depth}, \
                     expected {expected:?}"
                );
                worst = worst.max(relative);
            }
        }
    }
    assert!(
        worst > 0.0,
        "the comparison saw rounding, so it compared something"
    );
}

#[test]
fn the_projection_keeps_distances_as_a_rotation_does() {
    // A parallel projection with a rotation: screen offsets and depth together keep every
    // distance, times the scale.
    let layout = layout(64);
    let mut generator = Generator::new(5);
    for _ in 0..200 {
        let camera = OrbitCamera::new(
            unit(&mut generator) * 360.0 - 180.0,
            unit(&mut generator) * 180.0 - 90.0,
            1.0 + unit(&mut generator),
        );
        let projection = SpaceProjection::new(&camera, layout.center, layout.radius, viewport());
        let a = layout.nodes[0].center();
        let b = layout.nodes[layout.nodes.len() - 1].max();
        let (pa, da) = projection.project(a);
        let (pb, db) = projection.project(b);
        let s = f64::from(projection.scale());
        let on_screen = (f64::from(pb.x - pa.x) / s).hypot(f64::from(pb.y - pa.y) / s);
        let along = f64::from(db - da);
        let projected = on_screen.hypot(along);
        let real = f64::from(b.x - a.x)
            .hypot(f64::from(b.y - a.y))
            .hypot(f64::from(b.z - a.z));
        assert!(
            (projected - real).abs() <= 1e-3 * (1.0 + real),
            "{camera:?}: {projected} vs {real}"
        );
    }
}

#[test]
fn the_camera_keeps_its_values_in_bounds_and_ignores_what_is_not_a_number() {
    let extremes = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        f32::MIN,
        -1e30,
        -720.0,
        -180.0,
        -0.0,
        0.0,
        1e-30,
        179.999_99,
        180.0,
        540.0,
        1e30,
    ];
    for yaw in extremes {
        for pitch in extremes {
            for zoom in extremes {
                let camera = OrbitCamera::new(yaw, pitch, zoom);
                assert!(
                    (-180.0..180.0).contains(&camera.yaw_degrees()),
                    "{camera:?}"
                );
                assert!(
                    (-PITCH_LIMIT_DEGREES..=PITCH_LIMIT_DEGREES).contains(&camera.pitch_degrees()),
                    "{camera:?}"
                );
                assert!((ZOOM_MIN..=ZOOM_MAX).contains(&camera.zoom()), "{camera:?}");
            }
        }
    }
    let mut camera = OrbitCamera::default();
    let start = camera;
    for step in extremes {
        camera.turn(step);
        camera.tilt(step);
        camera.zoom_by(step);
        assert!(camera.yaw_degrees().is_finite() && camera.pitch_degrees().is_finite());
        assert!((ZOOM_MIN..=ZOOM_MAX).contains(&camera.zoom()));
    }
    camera.reset();
    assert_eq!(camera, start, "reset gives the start again");
    assert_eq!(OrbitCamera::new(f32::NAN, f32::NAN, f32::NAN), start);
}

#[test]
fn turning_wraps_around_and_tilting_stops_at_the_poles() {
    let mut camera = OrbitCamera::new(170.0, 80.0, 1.0);
    camera.turn(20.0);
    assert!((camera.yaw_degrees() - -170.0).abs() < 1e-3, "{camera:?}");
    camera.turn(-40.0);
    assert!((camera.yaw_degrees() - 150.0).abs() < 1e-3, "{camera:?}");
    camera.tilt(30.0);
    assert_eq!(camera.pitch_degrees(), PITCH_LIMIT_DEGREES);
    camera.tilt(-1e9);
    assert_eq!(camera.pitch_degrees(), -PITCH_LIMIT_DEGREES);
    for _ in 0..100 {
        camera.zoom_by(1.25);
    }
    assert_eq!(camera.zoom(), ZOOM_MAX);
    for _ in 0..100 {
        camera.zoom_by(0.8);
    }
    assert_eq!(camera.zoom(), ZOOM_MIN);
    camera.zoom_by(0.0);
    camera.zoom_by(-2.0);
    assert_eq!(
        camera.zoom(),
        ZOOM_MIN,
        "a factor that is not positive is ignored"
    );
}

#[test]
fn every_projected_point_is_finite_for_every_camera_viewport_and_graph() {
    let cameras = [
        OrbitCamera::new(0.0, 90.0, ZOOM_MAX),
        OrbitCamera::new(0.0, -90.0, ZOOM_MIN),
        OrbitCamera::new(-180.0, 0.0, 1.0),
        OrbitCamera::new(90.0, 89.999, ZOOM_MAX),
        OrbitCamera::new(f32::MAX, f32::MIN, f32::MAX),
    ];
    let viewports = [
        viewport(),
        ScreenRect::from_min_size(ScreenPoint::new(0.0, 0.0), ScreenVec::new(0.0, 0.0)),
        ScreenRect {
            min: ScreenPoint::new(100.0, 100.0),
            max: ScreenPoint::new(-100.0, -100.0),
        },
        ScreenRect {
            min: ScreenPoint::new(f32::NAN, 0.0),
            max: ScreenPoint::new(f32::INFINITY, 1.0),
        },
        ScreenRect::from_min_size(ScreenPoint::new(0.0, 0.0), ScreenVec::new(1e9, 1.0)),
    ];
    let layouts = [layout(0), layout(1), layout(2_000)];
    for layout in &layouts {
        for camera in &cameras {
            for viewport in viewports {
                let projection =
                    SpaceProjection::new(camera, layout.center, layout.radius, viewport);
                assert!(projection.scale().is_finite() && projection.scale() > 0.0);
                for node in &layout.nodes {
                    for point in [node.min(), node.max()] {
                        let (at, depth) = projection.project(point);
                        assert!(
                            at.is_finite() && depth.is_finite(),
                            "{camera:?} {viewport:?}: {at:?} {depth}"
                        );
                    }
                }
                let mut moved = *camera;
                moved.pan(ScreenVec::new(1e30, -1e30), &projection);
                moved.pan(ScreenVec::new(f32::NAN, 1.0), &projection);
                assert!(moved.shift().is_finite(), "{moved:?}");
            }
        }
    }
}

#[test]
fn panning_moves_the_picture_with_the_pointer() {
    let layout = layout(32);
    let mut camera = OrbitCamera::new(-35.0, 30.0, 1.0);
    let before = SpaceProjection::new(&camera, layout.center, layout.radius, viewport());
    let point = layout.nodes[3].center();
    let (start, _) = before.project(point);
    camera.pan(ScreenVec::new(40.0, -25.0), &before);
    let after = SpaceProjection::new(&camera, layout.center, layout.radius, viewport());
    let (end, _) = after.project(point);
    assert!(
        (end.x - start.x - 40.0).abs() < 1e-2 && (end.y - start.y + 25.0).abs() < 1e-2,
        "{start:?} -> {end:?}"
    );
}

#[test]
fn fitting_fills_the_view_with_the_whole_graph_from_any_angle() {
    let mut generator = Generator::new(9);
    let layouts = [layout(1), layout(2), layout(400), {
        let (doc, catalog) = shaped_doc(GraphShape::Chain, 17);
        SpaceLayout::build(&doc, &catalog, None)
    }];
    let viewports = [
        viewport(),
        ScreenRect::from_corners(ScreenPoint::new(0.0, 0.0), ScreenPoint::new(300.0, 900.0)),
    ];
    for layout in &layouts {
        for viewport in viewports {
            for _ in 0..50 {
                let mut camera = OrbitCamera::new(
                    generator.unit() * 360.0 - 180.0,
                    generator.unit() * 180.0 - 90.0,
                    3.0,
                );
                camera.look_at(Vec3::new(4.0, 1.0, -2.0));
                camera.fit(layout, viewport);
                assert_eq!(
                    camera.shift(),
                    Vec3::default(),
                    "fitting looks at the middle"
                );
                let projection =
                    SpaceProjection::new(&camera, layout.center, layout.radius, viewport);
                let (mut left, mut right, mut up, mut down) =
                    (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for corner in 0..8 {
                    let pick = |bit: usize, a: f32, b: f32| if corner & bit == 0 { a } else { b };
                    let (at, _) = projection.project(Vec3::new(
                        pick(1, layout.low.x, layout.high.x),
                        pick(2, layout.low.y, layout.high.y),
                        pick(4, layout.low.z, layout.high.z),
                    ));
                    left = left.min(at.x);
                    right = right.max(at.x);
                    up = up.min(at.y);
                    down = down.max(at.y);
                }
                let slack = 0.5;
                assert!(
                    left >= viewport.min.x - slack
                        && right <= viewport.max.x + slack
                        && up >= viewport.min.y - slack
                        && down <= viewport.max.y + slack,
                    "{camera:?}: {left}..{right} x {up}..{down} outside {viewport:?}"
                );
                let share =
                    ((right - left) / viewport.width()).max((down - up) / viewport.height());
                if camera.zoom() < ZOOM_MAX {
                    assert!(
                        (share - FIT_SHARE).abs() < 1e-3,
                        "{camera:?}: fills {share}"
                    );
                }
            }
        }
    }
    let mut camera = OrbitCamera::new(10.0, 20.0, 7.0);
    camera.fit(&layout(0), viewport());
    assert_eq!(camera.zoom(), 1.0, "nothing to fit");
}
