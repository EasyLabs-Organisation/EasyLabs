//! Titles and notes from a layout file are drawn without characters that are hidden, break
//! the line or turn the text around, so a title cannot pretend to be something else.

mod common;

use common::{App, harness, id};
use easylabs_graph_model::{Edit, NodeGroup};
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
fn a_group_title_is_drawn_without_hidden_characters() {
    let mut app = App::new();
    let mut group = NodeGroup::new(
        "g",
        "Safe\u{202E}txt.exe\u{200B}\nline",
        [id("linear_1"), id("relu_1")],
    );
    group.collapsed = true;
    group.note = Some("note\u{2066}\r".to_owned());
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    app.doc.apply(&edit).expect("the group fits");
    let harness = harness(app);
    let mut painted = Vec::new();
    for clipped in &harness.output().shapes {
        texts_in(&clipped.shape, &mut painted);
    }
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    assert!(
        painted
            .iter()
            .any(|text| text.starts_with("Safetxt.exe line")),
        "{painted:?}"
    );
    assert!(
        !painted.iter().any(|text| text.chars().any(hidden)),
        "{painted:?}"
    );
}
