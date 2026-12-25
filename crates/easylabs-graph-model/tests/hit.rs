//! Hit testing: what lies under a point.

mod common;

use common::space::*;
use common::*;
use easylabs_api::Generator;
use easylabs_graph_model::testing::synthetic_graph;
use easylabs_graph_model::{
    CanvasPoint, CanvasVec, GeometryCache, GraphDoc, HitTarget, PortAddr, WireEnd, WireId,
    WireShape, distance_to_path, wire_path_in, wire_point,
};
use easylabs_ir::NodeId;

#[test]
fn hits_follow_the_order_port_header_body_wire() {
    let doc = sample_doc();
    let catalog = catalog();
    let cache = synced_cache(&doc, &catalog);
    let linear = NodeId::new("linear_1");
    let shape = cache.node(&linear).unwrap().clone();

    let (_, input) = &shape.inputs[0];
    assert_eq!(
        cache.hit_test(*input, 6.0),
        HitTarget::InputPort(PortAddr::Input {
            node: linear.clone(),
            input: "x".to_owned()
        })
    );
    // The port answers beyond its drawn radius, up to the hit radius, outside the node.
    let outside = *input + CanvasVec::new(-8.0, 0.0);
    assert!(matches!(
        cache.hit_test(outside, 0.0),
        HitTarget::InputPort(_)
    ));
    let beyond = *input + CanvasVec::new(-11.0, 0.0);
    assert!(!matches!(
        cache.hit_test(beyond, 0.0),
        HitTarget::InputPort(_)
    ));

    let (_, output) = &shape.outputs[0];
    assert!(matches!(
        cache.hit_test(*output, 6.0),
        HitTarget::OutputPort(_)
    ));
    let header = shape.rect.min + CanvasVec::new(80.0, 10.0);
    assert_eq!(
        cache.hit_test(header, 6.0),
        HitTarget::NodeHeader(linear.clone())
    );
    let body = shape.rect.min + CanvasVec::new(80.0, 40.0);
    assert_eq!(
        cache.hit_test(body, 6.0),
        HitTarget::NodeBody(linear.clone())
    );

    let wire = WireId(WireEnd::Input {
        node: linear.clone(),
        input: "x".to_owned(),
    });
    let geometry = cache.wire(&wire).unwrap();
    let middle = wire_point(geometry.from, geometry.to, 0.5);
    assert_eq!(cache.hit_test(middle, 6.0), HitTarget::Wire(wire));
    assert_eq!(
        cache.hit_test(CanvasPoint::new(-5000.0, -5000.0), 6.0),
        HitTarget::Empty
    );

    let slot = cache.slot_position(0).unwrap();
    assert_eq!(cache.hit_test(slot, 6.0), HitTarget::OutputSlot(0));
    let free = cache.slot_position(1).unwrap();
    assert_eq!(
        cache.hit_test(free, 6.0),
        HitTarget::OutputSlot(1),
        "a free slot to append"
    );
}

#[test]
fn the_later_node_in_the_list_is_on_top() {
    let mut doc = sample_doc();
    let catalog = catalog();
    let edit = doc
        .plan_move(&[(NodeId::new("linear_1"), point(10.0, 45.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    let cache = synced_cache(&doc, &catalog);
    // input_ids_1 stands at (0, 40); linear_1 overlaps it and comes later in the list.
    let inside_both = CanvasPoint::new(50.0, 80.0);
    assert!(matches!(
        cache.hit_test(inside_both, 0.0),
        HitTarget::NodeBody(node) if node.as_str() == "linear_1"
    ));
}

/// `hit_test` by looking at everything, following its documented rules.
fn hit_by_full_search(
    cache: &GeometryCache,
    doc: &GraphDoc,
    point: CanvasPoint,
    tolerance: f32,
) -> HitTarget {
    let radius = cache.metrics().port_hit_radius;
    let mut port: Option<(f32, usize, HitTarget)> = None;
    let mut offer = |distance: f32, order: usize, target: HitTarget| {
        let better = port
            .as_ref()
            .is_none_or(|(near, top, _)| distance < *near || (distance == *near && order > *top));
        if distance <= radius && better {
            port = Some((distance, order, target));
        }
    };
    for (order, node) in doc.graph().nodes.iter().enumerate() {
        let Some(shape) = cache.node(&node.id) else {
            continue;
        };
        for (input, at) in &shape.inputs {
            let addr = PortAddr::Input {
                node: node.id.clone(),
                input: input.clone(),
            };
            offer(at.distance(point), order, HitTarget::InputPort(addr));
        }
        for (output, at) in &shape.outputs {
            let addr = PortAddr::Output {
                node: node.id.clone(),
                port: output.clone(),
            };
            offer(at.distance(point), order, HitTarget::OutputPort(addr));
        }
    }
    let output = cache.output_node().unwrap();
    for (slot, at) in output.slots.iter().enumerate() {
        offer(at.distance(point), usize::MAX, HitTarget::OutputSlot(slot));
    }
    if let Some((_, _, target)) = port {
        return target;
    }
    if output.rect.contains(point) {
        return HitTarget::OutputNode;
    }
    let top = doc.graph().nodes.iter().rev().find_map(|node| {
        let shape = cache.node(&node.id)?;
        shape.rect.contains(point).then_some((node, shape))
    });
    if let Some((node, shape)) = top {
        return if shape.header.contains(point) {
            HitTarget::NodeHeader(node.id.clone())
        } else {
            HitTarget::NodeBody(node.id.clone())
        };
    }
    doc.wires()
        .into_iter()
        .filter_map(|wire| {
            let geometry = cache.wire(&wire.id)?;
            let (from, to) = (geometry.from, geometry.to);
            let path = wire_path_in(WireShape::Curved, from, to, geometry.lane);
            let distance = distance_to_path(point, &path);
            (distance <= tolerance).then_some((distance, wire.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map_or(HitTarget::Empty, |(_, id)| HitTarget::Wire(id))
}

#[test]
fn the_hit_test_agrees_with_a_full_search() {
    for seed in [5, 13] {
        let synthetic = synthetic_graph(200, 2, seed);
        let (doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
        let cache = synced_cache(&doc, &synthetic.catalog);
        let mut generator = Generator::new(seed);
        let mut kinds = std::collections::HashSet::new();
        for _ in 0..3000 {
            let point = CanvasPoint::new(
                generator.uniform(-300.0, 4300.0),
                generator.uniform(-300.0, 2200.0),
            );
            let tolerance = generator.uniform(0.0, 12.0);
            let found = cache.hit_test(point, tolerance);
            assert_eq!(
                found,
                hit_by_full_search(&cache, &doc, point, tolerance),
                "{point:?}"
            );
            kinds.insert(std::mem::discriminant(&found));
        }
        assert!(kinds.len() >= 4, "the points reach several kinds of target");
    }
}
