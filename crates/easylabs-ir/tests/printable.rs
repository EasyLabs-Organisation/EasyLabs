//! Text from a refused file reaches messages without the control characters that would
//! steer a terminal.

mod common;

use common::learning_limits;
use easylabs_ir::{
    BlockId, Graph, GraphError, JsonFile, Node, NodeId, ProjectFile, Recipe, SCHEMA_VERSION,
    TomlFile, order, short_message,
};
use std::collections::BTreeMap;

/// Sets the title of a terminal window and rings its bell.
const TITLE: &str = "\u{1b}]0;owned\u{7}";

fn graph(name: &str, node: &str) -> Graph {
    Graph {
        schema_version: SCHEMA_VERSION,
        name: name.into(),
        nodes: vec![Node {
            id: NodeId::new(node),
            block: BlockId::new("std.input_ids"),
            inputs: BTreeMap::new(),
            params: BTreeMap::new(),
        }],
        outputs: Vec::new(),
    }
}

#[test]
fn a_refused_name_is_shown_with_its_control_characters_made_visible() {
    let error = order(
        &graph("demo", &format!("a{TITLE}")),
        &learning_limits().graph,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-IR-105");
    let message = error.to_string();
    assert!(!message.contains(['\u{1b}', '\u{7}']), "{message:?}");
    assert!(message.contains("\\u{1b}"), "{message}");
}

#[test]
fn a_graph_name_with_a_control_character_is_refused() {
    let error = order(
        &graph(&format!("demo{TITLE}"), "ids"),
        &learning_limits().graph,
    )
    .unwrap_err();
    assert!(matches!(error, GraphError::InvalidText { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-113");
    assert!(!error.to_string().contains('\u{1b}'), "{error}");
    order(
        &graph("Demo – a name with\u{a0}spaces", "ids"),
        &learning_limits().graph,
    )
    .unwrap();
}

#[test]
fn an_unknown_field_with_a_control_character_is_named_without_it() {
    let text =
        r#"{"schema_version":1,"name":"n","nodes":[],"outputs":[],"\u001b]0;owned\u0007":1}"#;
    let error = Graph::from_json(text.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-101");
    assert!(!error.to_string().contains('\u{1b}'), "{error:?}");

    let recipe = r#"{"schema_version":1,"\u001b[2J":1}"#;
    let error = Recipe::from_json(recipe.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "EL-IR-202");
    assert!(!error.to_string().contains('\u{1b}'), "{error:?}");
}

/// Every format character of Unicode 16 (category Cf), the separators of lines and
/// paragraphs, and the characters without a glyph: none of them reaches a message as it
/// is. The list is that of the standard, written out, so that a character missing from the
/// one list of EasyLabs shows here.
#[test]
fn every_character_that_hides_text_or_turns_it_around_is_made_visible() {
    let ranges: &[(u32, u32)] = &[
        // Cf
        (0x00ad, 0x00ad),
        (0x0600, 0x0605),
        (0x061c, 0x061c),
        (0x06dd, 0x06dd),
        (0x070f, 0x070f),
        (0x0890, 0x0891),
        (0x08e2, 0x08e2),
        (0x180e, 0x180e),
        (0x200b, 0x200f),
        (0x202a, 0x202e),
        (0x2060, 0x2064),
        (0x2066, 0x206f),
        (0xfeff, 0xfeff),
        (0xfff9, 0xfffb),
        (0x110bd, 0x110bd),
        (0x110cd, 0x110cd),
        (0x13430, 0x1343f),
        (0x1bca0, 0x1bca3),
        (0x1d173, 0x1d17a),
        (0xe0001, 0xe0001),
        (0xe0020, 0xe007f),
        // Zl, Zp
        (0x2028, 0x2029),
        // Without a glyph: the combining grapheme joiner, the fillers, the variation
        // selectors.
        (0x034f, 0x034f),
        (0x115f, 0x1160),
        (0x17b4, 0x17b5),
        (0x180b, 0x180f),
        (0x3164, 0x3164),
        (0xfe00, 0xfe0f),
        (0xffa0, 0xffa0),
        (0xe0100, 0xe01ef),
    ];
    let mut checked = 0;
    for &(first, last) in ranges {
        for code in first..=last {
            let character = char::from_u32(code).unwrap();
            assert!(easylabs_ir::is_hidden(character), "U+{code:04X}");
            let shown = easylabs_ir::printable(&format!("a{character}b"));
            assert_eq!(shown, format!("a\\u{{{code:x}}}b"), "U+{code:04X}");
            checked += 1;
        }
    }
    // Every control character as well.
    for character in (0..=0x9f_u32)
        .filter_map(char::from_u32)
        .filter(|c| c.is_control())
    {
        assert!(easylabs_ir::is_hidden(character));
        checked += 1;
    }
    assert!(checked > 400, "{checked}");
    // What is shown stays as it is.
    for text in ["Demo – a name", "naïve ünïcode", "日本語", "\u{a0}"] {
        assert_eq!(easylabs_ir::printable(text), text);
    }
}

#[test]
fn a_long_message_keeps_its_start_and_its_place() {
    let long = format!("unknown field `{}` at line 3 column 7", "ä".repeat(5_000));
    let short = short_message(&long);
    assert!(short.chars().count() <= 410, "{short}");
    assert!(short.starts_with("unknown field `ää"), "{short}");
    assert!(short.ends_with("ä` at line 3 column 7"), "{short}");
    assert_eq!(
        short_message(&format!("{TITLE} at line 1\n")),
        "\\u{1b}]0;owned\\u{7} at line 1"
    );
}

#[test]
fn a_long_name_or_value_does_not_fill_the_message() {
    let long = "x".repeat(50_000);
    let field = format!(r#"{{"schema_version":1,"{long}":1}}"#);
    for message in [
        Graph::from_json(field.as_bytes()).unwrap_err().to_string(),
        Recipe::from_json(field.as_bytes()).unwrap_err().to_string(),
        ProjectFile::from_toml(&format!("schema_version = 1\n{long} = 1"))
            .unwrap_err()
            .to_string(),
        ProjectFile::from_toml(&format!("schema_version = 1\nname = \"{long}\" x"))
            .unwrap_err()
            .to_string(),
    ] {
        assert!(message.len() < 1_000, "{} bytes of message", message.len());
    }
}

#[test]
fn a_refused_project_file_is_named_with_line_and_column() {
    let message = ProjectFile::from_toml("schema_version = 1\nname = x")
        .unwrap_err()
        .to_string();
    assert!(message.contains("line 2, column 8: "), "{message}");
}
