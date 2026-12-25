//! Wires that run back to a box further left: beside the boxes, never behind them.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasRect, GeometryCache, GraphDoc, GraphLayout, HitTarget, Lane, WireEnd, WireGeometry,
    WireId, WireShape, path_touches, wire_path_in,
};
use easylabs_ir::NodeId;

fn boxed(x: f32, y: f32) -> CanvasRect {
    CanvasRect::from_corners(point(x, y), point(x + 160.0, y + 50.0))
}

/// The lane between two boxes, from the only output of `source` to the first input of
/// `target`, once it is sure that it runs behind neither.
#[track_caller]
fn lane(source: CanvasRect, target: CanvasRect) -> Lane {
    let lane = Lane::between((&source, 0), (&target, 0));
    let from = point(source.max.x, source.min.y + 39.0);
    let to = point(target.min.x, target.min.y + 39.0);
    let path = wire_path_in(WireShape::Curved, from, to, Some(lane));
    assert_eq!((path[0], path[path.len() - 1]), (from, to));
    for rect in [source, target] {
        assert!(!path_touches(&path, &rect.expand(-1.0)), "{path:?}");
    }
    lane
}

#[test]
fn a_wire_that_runs_back_goes_between_the_two_boxes() {
    let (upper, lower) = (boxed(480.0, 0.0), boxed(0.0, 114.0));
    assert_eq!(lane(upper, lower).height, 114.0 - 32.0);
    // The other way round it stays as near to the box it goes to.
    assert_eq!(
        lane(boxed(480.0, 114.0), boxed(0.0, 0.0)).height,
        50.0 + 32.0
    );
}

#[test]
fn beside_each_other_a_wire_that_runs_back_goes_below_both_boxes() {
    let height = lane(boxed(480.0, 0.0), boxed(0.0, 20.0)).height;
    assert_eq!(height, 70.0 + 32.0);
    // Two boxes that lie on each other are no exception.
    let height = lane(boxed(30.0, 0.0), boxed(0.0, 0.0)).height;
    assert_eq!(height, 50.0 + 32.0);
}

#[test]
fn a_wire_that_runs_back_stays_between_boxes_that_are_near() {
    for gap in [0.0, 1.0, 10.0, 30.0, 45.0] {
        let (upper, lower) = (boxed(480.0, 0.0), boxed(0.0, 50.0 + gap));
        for (source, target) in [(upper, lower), (lower, upper)] {
            let height = Lane::between((&source, 0), (&target, 0)).height;
            assert!((50.0..=50.0 + gap).contains(&height), "{gap}: {height}");
        }
    }
}

/// Two wires between the same boxes run beside each other and do not cross: the one from the
/// lower output turns first, the one into the lower input last.
#[test]
fn wires_of_several_ports_run_beside_each_other() {
    let (upper, lower) = (boxed(480.0, 0.0), boxed(0.0, 214.0));
    let outer = Lane::between((&upper, 1), (&lower, 1));
    let inner = Lane::between((&upper, 0), (&lower, 0));
    assert_eq!(outer.height, inner.height - 8.0);
    assert_eq!(outer.leaves, inner.leaves + 8.0);
    assert_eq!(outer.enters, inner.enters + 8.0);
}

fn id(node: &str) -> NodeId {
    NodeId::new(node)
}

fn into(node: &str) -> WireId {
    WireId(WireEnd::Input {
        node: id(node),
        input: "x".to_owned(),
    })
}

/// The sample with `linear_1` below and left of `embedding_1`, from which it reads.
fn turning() -> GraphDoc {
    let mut layout: GraphLayout = layout_for(&sample_graph());
    layout.positions.insert(id("embedding_1"), [600.0, 0.0]);
    layout.positions.insert(id("linear_1"), [200.0, 300.0]);
    let (doc, _) = GraphDoc::new(sample_graph(), layout).expect("a valid document");
    doc
}

fn wire(cache: &GeometryCache, node: &str) -> WireGeometry {
    cache.wire(&into(node)).expect("the wire is there").clone()
}

#[test]
fn a_wire_answers_in_the_lane_it_is_drawn_in() {
    let doc = turning();
    let mut cache = synced_cache(&doc, &catalog());
    for shape in [WireShape::Curved, WireShape::Orthogonal] {
        cache.set_wire_shape(shape);
        assert_eq!(
            wire(&cache, "embedding_1").lane,
            None,
            "{shape:?}: it runs on"
        );
        let back = wire(&cache, "linear_1");
        let lane = back.lane.expect("it runs back");
        assert_eq!(lane.height, 300.0 - 32.0, "{shape:?}");
        let middle = point((back.from.x + back.to.x) / 2.0, lane.height);
        assert_eq!(
            cache.hit_test(middle, 1.0),
            HitTarget::Wire(into("linear_1")),
            "{shape:?}"
        );
        assert!(back.bounds.contains(middle));
        let near = CanvasRect::from_corners(middle, middle).expand(2.0);
        assert_eq!(cache.visible_wires(near), vec![into("linear_1")]);
        assert_eq!(covered_wires(&doc, &cache), Vec::<String>::new());
    }
}

/// The lane belongs to the boxes at its ends: it follows when one of them moves or grows.
#[test]
fn a_lane_follows_the_boxes_at_its_ends() {
    let mut doc = turning();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let edit = doc.plan_move(&[(id("linear_1"), point(200.0, 400.0))]);
    doc.apply(&edit.expect("it can be moved"))
        .expect("the move fits");
    cache.sync(&doc, &catalog);
    let lane = wire(&cache, "linear_1").lane.expect("it runs back");
    assert_eq!(lane.height, 400.0 - 32.0);

    // Beside each other: below the taller one.
    let edit = doc.plan_move(&[(id("linear_1"), point(200.0, 0.0))]);
    doc.apply(&edit.expect("it can be moved"))
        .expect("the move fits");
    cache.set_footer_rows(&id("embedding_1"), 2);
    cache.sync(&doc, &catalog);
    let bottom = cache.node(&id("embedding_1")).expect("placed").rect.max.y;
    let lane = wire(&cache, "linear_1").lane.expect("it runs back");
    assert_eq!(lane.height, bottom + 32.0);
    let mut fresh = synced_cache(&doc, &catalog);
    fresh.set_footer_rows(&id("embedding_1"), 2);
    fresh.sync(&doc, &catalog);
    assert_eq!(fresh.wire(&into("linear_1")), cache.wire(&into("linear_1")));
}
