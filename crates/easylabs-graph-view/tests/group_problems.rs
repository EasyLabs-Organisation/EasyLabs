//! A collapsed group counts each problem of its nodes once, also a problem several of its
//! nodes share (a cycle through them).

mod common;

use common::{App, EXTRA_TEXTS_EN, harness, id};
use easylabs_graph_model::{Annotations, Edit, Msg, NodeGroup, ProblemRef};
use egui::Shape;

fn texts_in(shape: &Shape, found: &mut Vec<String>) {
    match shape {
        Shape::Text(text) => found.push(text.galley.text().to_owned()),
        Shape::Vec(shapes) => {
            for inner in shapes {
                texts_in(inner, found);
            }
        }
        _ => {}
    }
}

#[test]
fn a_problem_shared_by_two_nodes_of_a_collapsed_group_counts_once() {
    assert!(EXTRA_TEXTS_EN.contains("test.what"));
    let mut app = App::new();
    let mut group = NodeGroup::new("cycle", "Cycle", [id("linear_1"), id("relu_1")]);
    group.collapsed = true;
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    app.doc.apply(&edit).expect("the group fits");
    let shared = ProblemRef {
        index: 0,
        code: "EL-IR-106".to_owned(),
        what: Msg::new("test.what"),
    };
    let mut annotations = Annotations::new(app.doc.stamp());
    for node in ["linear_1", "relu_1"] {
        annotations
            .node_problems
            .insert(id(node), vec![shared.clone()]);
    }
    app.annotations = Some(annotations);
    let harness = harness(app);
    let mut painted = Vec::new();
    for clipped in &harness.output().shapes {
        texts_in(&clipped.shape, &mut painted);
    }
    assert!(painted.iter().any(|text| text == "! 1"), "{painted:?}");
    assert!(!painted.iter().any(|text| text == "! 2"), "{painted:?}");
    assert!(
        !painted.iter().any(|text| text.contains("more problem")),
        "{painted:?}"
    );
}
