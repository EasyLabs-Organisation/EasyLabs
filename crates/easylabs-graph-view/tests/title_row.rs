//! The title row of a node and of a collapsed group: the whole title is there. Where several
//! nodes have the same title, the name of the node in the graph stands behind it. The tag and the
//! small distribution of the values are drawn only where they fit beside both.

mod common;

use common::{App, harness, id, sample_graph, sample_layout};
use easylabs_graph_model::{Edit, GraphDoc, LayoutSpacing, NodeGroup};
use easylabs_graph_view::{BlockLook, BlockTag, FlowDirection, GridStyle, NodeNames};
use easylabs_ir::BlockId;
use egui::{Color32, Rect, Shape};
use egui_kittest::Harness;
use std::collections::BTreeMap;

/// A text on the canvas.
struct Written {
    text: String,
    cut: bool,
    place: Rect,
    color: Color32,
}

/// The texts and the boxes `shape` draws.
fn collect(shape: &Shape, texts: &mut Vec<Written>, boxes: &mut Vec<Rect>) {
    match shape {
        Shape::Text(text) => texts.push(Written {
            text: text.galley.text().to_owned(),
            cut: text.galley.elided,
            place: Rect::from_min_size(text.pos, text.galley.size()),
            color: text.fallback_color,
        }),
        Shape::Rect(rect) => boxes.push(rect.rect),
        Shape::Vec(shapes) => {
            for inner in shapes {
                collect(inner, texts, boxes);
            }
        }
        _ => {}
    }
}

/// The texts and the boxes the canvas drew in the last frame.
fn drawn(harness: &Harness<'_, App>) -> (Vec<Written>, Vec<Rect>) {
    let (mut texts, mut boxes) = (Vec::new(), Vec::new());
    for clipped in &harness.output().shapes {
        collect(&clipped.shape, &mut texts, &mut boxes);
    }
    (texts, boxes)
}

/// The one text that says `words`.
fn written<'a>(texts: &'a [Written], words: &str) -> &'a Written {
    let mut found = texts.iter().filter(|written| written.text == words);
    let first = found.next().expect("the text is drawn");
    assert!(found.next().is_none(), "{words} is drawn once");
    first
}

/// Whether the tag of a formula stands in the node `id`; those beside it have their own at the
/// same height.
fn has_tag(harness: &Harness<'_, App>, texts: &[Written], id: &str) -> bool {
    let node = harness.state().node_rect(id);
    texts
        .iter()
        .any(|written| written.text == "FORMULA" && node.contains(written.place.center()))
}

/// The sample with the tag of a formula at every node.
fn tagged() -> App {
    looking_like(BlockTag::Formula)
}

/// The sample with blocks that are all of the kind `tag`.
fn looking_like(tag: BlockTag) -> App {
    let mut app = App::new();
    let look = BlockLook { tag, category: 0 };
    app.decor.looks = ["std.input_ids", "std.embedding", "std.linear", "std.relu"]
        .map(|block| (BlockId::new(block), look))
        .into();
    app
}

#[test]
fn the_tag_of_a_block_gives_way_to_the_name_of_its_node() {
    // From top to bottom every node is as wide as the smallest one.
    let mut app = tagged();
    app.settings.flow = FlowDirection::TopToBottom;
    let embedding = BlockId::new("std.embedding");
    app.catalog
        .set_title(&embedding, "Token embedding".to_owned());
    let harness = harness(app);
    let (texts, _) = drawn(&harness);
    let short = written(&texts, "Input ids");
    let long = written(&texts, "Token embedding");
    assert!(!short.cut && !long.cut, "both names are whole");
    assert!(
        has_tag(&harness, &texts, "input_ids_1"),
        "a short name leaves room for a tag"
    );
    assert!(
        !has_tag(&harness, &texts, "embedding_1"),
        "a long name does not"
    );
}

#[test]
fn a_node_from_left_to_right_has_room_for_its_name_and_its_tag() {
    let harness = harness(tagged());
    let (texts, _) = drawn(&harness);
    for (id, name) in [("input_ids_1", "Input ids"), ("embedding_1", "Embedding")] {
        assert!(!written(&texts, name).cut, "{name} is whole");
        assert!(has_tag(&harness, &texts, id), "{name} has its tag");
    }
}

/// Most blocks are built in. A tag at each of them would say nothing, so their title row holds
/// their name alone.
#[test]
fn a_built_in_block_has_no_tag() {
    let harness = harness(looking_like(BlockTag::Rust));
    let node = harness.state().node_rect("input_ids_1");
    let (texts, _) = drawn(&harness);
    let row = written(&texts, "Input ids").place.center().y;
    let beside = texts
        .iter()
        .filter(|text| node.contains(text.place.center()) && text.place.y_range().contains(row));
    assert_eq!(beside.count(), 1, "nothing stands beside the name");
}

#[test]
fn a_distribution_stands_beside_the_whole_name_and_takes_the_place_of_the_tag() {
    let mut app = tagged();
    // The dots of the grid lie under the node and are boxes too.
    app.settings.grid = GridStyle::Off;
    app.settings.node_distribution = true;
    let values = vec![0.1, 0.3, 0.7, 1.0, 0.6, 0.25, 0.1];
    app.decor.distributions = BTreeMap::from([(id("embedding_1"), values.clone())]);
    let harness = harness(app);
    let node = harness.state().node_rect("embedding_1");
    let (texts, boxes) = drawn(&harness);
    let name = written(&texts, "Embedding");
    assert!(!name.cut, "the name is whole");
    assert!(
        !has_tag(&harness, &texts, "embedding_1"),
        "the tag gives way"
    );
    let bars = boxes
        .iter()
        .filter(|bar| node.contains_rect(**bar) && bar.min.x >= name.place.max.x)
        .count();
    assert_eq!(
        bars,
        values.len(),
        "a bar for every value, right of the name"
    );
}

#[test]
fn the_tag_of_a_collapsed_group_gives_way_to_its_name() {
    let mut app = App::new();
    let mut group = NodeGroup::new("g", "Embedding and head", [id("linear_1"), id("relu_1")]);
    group.collapsed = true;
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    app.doc.apply(&edit).expect("the group fits");
    let (texts, _) = drawn(&harness(app));
    assert!(!written(&texts, "Embedding and head").cut);
    assert!(texts.iter().all(|written| written.text != "GROUP"));
}

/// The sample with a second linear layer called `second`, in the place of the activation.
fn two_linear_layers(second: &str) -> App {
    let (mut graph, mut layout) = (sample_graph(), sample_layout());
    let last = graph.nodes.last_mut().expect("the sample has nodes");
    last.id = id(second);
    last.block = BlockId::new("std.linear");
    let place = layout.positions.remove(&id("relu_1"));
    let place = place.expect("the activation has a place");
    layout.positions.insert(id(second), place);
    let (doc, _) = GraphDoc::new(graph, layout).expect("the graph is a document");
    App::with_doc(doc)
}

/// Calls the linear layers of `app` by `title`.
fn call_linear(app: &mut App, title: &str) {
    let linear = BlockId::new("std.linear");
    app.catalog.set_title(&linear, title.to_owned());
}

/// The text in the node `node` that says `words`.
fn within<'a>(
    harness: &Harness<'_, App>,
    texts: &'a [Written],
    node: &str,
    words: &str,
) -> Option<&'a Written> {
    let place = harness.state().node_rect(node);
    texts
        .iter()
        .find(|written| written.text == words && place.contains(written.place.center()))
}

/// The text in the node `node` whose middle is left out.
fn shortened<'a>(
    harness: &Harness<'_, App>,
    texts: &'a [Written],
    node: &str,
) -> Option<&'a Written> {
    let place = harness.state().node_rect(node);
    texts
        .iter()
        .find(|written| written.text.contains('…') && place.contains(written.place.center()))
}

/// Two blocks of one kind have the same title. The name each has in the graph tells them apart:
/// small and quiet behind the title, whole, and in the node.
#[test]
fn a_block_the_graph_has_twice_carries_the_name_of_its_node() {
    for title in ["Linear", "A layer of weights"] {
        let mut app = two_linear_layers("head");
        call_linear(&mut app, title);
        let harness = harness(app);
        let (texts, _) = drawn(&harness);
        for node in ["linear_1", "head"] {
            let found = within(&harness, &texts, node, title).expect("the title is drawn");
            let name = within(&harness, &texts, node, node);
            let name = name.unwrap_or_else(|| panic!("{title}: {node} has its name"));
            assert!(!found.cut && !name.cut, "{title}: {node} is whole");
            assert!(
                harness.state().node_rect(node).contains_rect(name.place),
                "{title}: {node} stays in its node"
            );
            assert!(name.place.min.x > found.place.max.x, "{title}: {node}");
            assert!(
                found.place.y_range().contains(name.place.center().y),
                "{title}: {node} stands in the row of the title"
            );
            assert!(name.place.height() < found.place.height(), "{node}: small");
            assert_ne!(name.color, found.color, "{node}: quiet");
        }
        for node in ["input_ids_1", "embedding_1"] {
            assert!(
                texts.iter().all(|written| written.text != node),
                "the title of {node} says which one it is"
            );
        }
    }
}

/// Where only the chosen node says its name, the room for it is there before: nothing in the
/// graph moves or grows because someone chooses a node.
#[test]
fn a_node_that_says_its_name_only_when_chosen_does_not_grow() {
    let mut app = two_linear_layers("head");
    call_linear(&mut app, "A layer that multiplies");
    app.settings.node_names = NodeNames::Chosen;
    let mut harness = harness(app);
    let names = |harness: &Harness<'_, App>| -> Vec<String> {
        let (texts, _) = drawn(harness);
        let texts = texts.into_iter().map(|written| written.text);
        texts
            .filter(|text| ["linear_1", "head"].contains(&text.as_str()))
            .collect()
    };
    assert!(names(&harness).is_empty(), "{:?}", names(&harness));
    let before = harness.state().node_rect("head");
    harness.state_mut().state.selection.set([id("head")]);
    harness.run();
    assert_eq!(names(&harness), ["head"]);
    assert_eq!(harness.state().node_rect("head"), before);

    // Nor because something beside the graph speaks of it.
    harness.state_mut().state.selection.clear();
    harness.run();
    assert!(names(&harness).is_empty(), "{:?}", names(&harness));
    harness.state_mut().decor.named = [id("head")].into();
    harness.run();
    assert_eq!(names(&harness), ["head"]);
    assert_eq!(harness.state().node_rect("head"), before);
}

/// A name from a file, for which no title row has room.
const LONG: &str = "the_layer_at_the_very_end_of_a_model_somebody_else_has_made";

/// The node that stands behind this one was placed before this one had to say its name. A name
/// takes at most half of the gap between them.
#[test]
fn the_name_of_a_node_does_not_make_it_reach_the_next_one() {
    let half = 0.5 * LayoutSpacing::default().column_gap;
    for title in ["Linear", "A layer that multiplies and adds something"] {
        let width = |mut app: App, node: &str| {
            call_linear(&mut app, title);
            harness(app).state().node_rect(node).width()
        };
        let alone = width(App::new(), "linear_1");
        let named = width(two_linear_layers(LONG), LONG);
        assert!(
            named > alone && named <= alone + half + 1.0,
            "{title}: {named} wide, {alone} without the name"
        );
    }
}

/// The names of two nodes often differ in nothing but the number at their end. Where there is no
/// room for all of a name, its middle is left out: it still tells the nodes apart.
#[test]
fn a_name_without_room_loses_its_middle() {
    let numbered = "A layer that multiplies";
    for (title, second, end) in [(numbered, "linear_2", "2"), ("Linear", LONG, "_made")] {
        let mut app = two_linear_layers(second);
        call_linear(&mut app, title);
        let harness = harness(app);
        let (texts, _) = drawn(&harness);
        let whole = within(&harness, &texts, second, title);
        assert!(!whole.expect("the title is drawn").cut, "{title}");
        let name = shortened(&harness, &texts, second);
        let name = name.unwrap_or_else(|| panic!("{second} has its name"));
        assert!(name.text.starts_with(&second[..1]), "{}", name.text);
        assert!(name.text.ends_with(end), "{}", name.text);
        let node = harness.state().node_rect(second);
        assert!(node.contains_rect(name.place), "{:?}", name.place);
        if title == numbered {
            let first = shortened(&harness, &texts, "linear_1").expect("so has the other");
            assert!(first.text.ends_with('1'), "{}", first.text);
        }
    }
}

/// From top to bottom every node is as wide as the smallest one: the title wins there too.
#[test]
fn the_name_of_a_node_gives_way_to_its_title() {
    let mut app = two_linear_layers("head");
    call_linear(&mut app, "A layer that multiplies");
    app.settings.flow = FlowDirection::TopToBottom;
    let harness = harness(app);
    let (texts, _) = drawn(&harness);
    let title = within(&harness, &texts, "head", "A layer that multiplies");
    assert!(!title.expect("the title is drawn").cut);
    assert!(texts.iter().all(|written| written.text != "head"));
    assert!(shortened(&harness, &texts, "head").is_none());
}

#[test]
fn the_tag_of_a_block_gives_way_to_the_name_of_its_node_in_the_graph() {
    // From top to bottom there is room for the title and one thing beside it.
    let mut app = two_linear_layers("the_head");
    let look = BlockLook {
        tag: BlockTag::Formula,
        category: 0,
    };
    app.decor.looks = [(BlockId::new("std.linear"), look)].into();
    app.settings.flow = FlowDirection::TopToBottom;
    let harness = harness(app);
    let (texts, _) = drawn(&harness);
    assert!(within(&harness, &texts, "the_head", "the_head").is_some());
    assert!(!has_tag(&harness, &texts, "the_head"));
}

/// Far away only the boxes with their titles are drawn.
#[test]
fn a_node_far_away_says_only_its_title() {
    let mut app = two_linear_layers("head");
    app.state.view.zoom = 0.3;
    let (texts, _) = drawn(&harness(app));
    assert!(texts.iter().any(|written| written.text == "Linear"));
    assert!(texts.iter().all(|written| written.text != "head"));
}

/// A graph can come to have a block twice without a node coming or going: one becomes another
/// block. Both nodes then have the room for their names.
#[test]
fn both_nodes_get_their_names_when_one_becomes_the_block_of_the_other() {
    let mut app = App::new();
    call_linear(&mut app, "A layer of weights");
    let mut harness = harness(app);
    let (texts, _) = drawn(&harness);
    assert!(texts.iter().all(|written| written.text != "linear_1"));
    let app = harness.state_mut();
    let linear = BlockId::new("std.linear");
    let edit = app
        .doc
        .plan_replace_block(&id("relu_1"), linear, BTreeMap::new(), &app.catalog);
    let edit = edit.expect("the block can be another one");
    app.doc.apply(&edit).expect("the edit fits");
    harness.run();
    let (texts, _) = drawn(&harness);
    for node in ["linear_1", "relu_1"] {
        assert!(!written(&texts, node).cut, "{node} is whole");
    }
}
