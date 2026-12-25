//! No name or description in the tree for screen readers carries characters that are
//! hidden, break the line or turn the text around, wherever the text came from: the title
//! and note of a group, folded or open.

mod common;

use common::{App, harness, id};
use easylabs_egui_kit::display::is_hidden_or_control;
use easylabs_graph_model::{Edit, NodeGroup};
use egui_kittest::kittest::NodeT as _;
use std::collections::BTreeSet;

const HOSTILE: &str = "Safe\u{202E}txt.exe\u{200B}\nline\u{2066}\u{FEFF}\u{E0041}";

fn every_text(harness: &egui_kittest::Harness<'_, App>) -> Vec<String> {
    let mut found = Vec::new();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        found.extend(node.label());
        found.extend(node.description().map(|text| text.to_string()));
        found.extend(node.value().map(|text| text.to_string()));
    }
    found
}

#[test]
fn the_tree_for_screen_readers_holds_no_hidden_characters() {
    for collapsed in [true, false] {
        let mut app = App::new();
        let group = NodeGroup {
            id: "g".to_owned(),
            title: HOSTILE.to_owned(),
            members: BTreeSet::from([id("linear_1"), id("relu_1")]),
            collapsed,
            note: Some(format!("note {HOSTILE}")),
            parent: None,
        };
        app.doc
            .apply(&Edit::SetGroups {
                before: Vec::new(),
                after: vec![group],
            })
            .expect("the group fits");
        let harness = harness(app);
        let texts = every_text(&harness);
        assert!(
            texts.iter().any(|text| text.contains("Safetxt.exe")),
            "collapsed {collapsed}: the group is named: {texts:?}"
        );
        let hidden: Vec<&String> = texts
            .iter()
            .filter(|text| {
                text.chars()
                    .any(|c| is_hidden_or_control(c) && !matches!(c, '\u{200C}' | '\u{200D}'))
            })
            .collect();
        assert!(hidden.is_empty(), "collapsed {collapsed}: {hidden:?}");
    }
}
