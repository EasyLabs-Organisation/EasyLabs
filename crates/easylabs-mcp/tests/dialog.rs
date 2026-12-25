//! A whole MCP dialog over a reader and a writer: initialize, tools/list, tools/call, ping.

mod support;

use easylabs_mcp::{PROJECT_DATA_NOTE, PROTOCOL_VERSIONS, SessionEnd};
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

#[test]
fn a_full_dialog_initializes_lists_and_calls() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("full_dialog", &reached);
    let input = [
        initialize("2025-11-25"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        request(1, "tools/list", json!({})),
        call(2, "read_graph", json!({"graph": "graphs/main.json"})),
        call(3, "list_runs", json!({})),
        call(
            4,
            "explain_block",
            json!({"block": "dense", "detailed": true, "max_lines": 3}),
        ),
        json!({"jsonrpc": "2.0", "id": "five", "method": "ping"}).to_string(),
    ]
    .join("\n");
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::InputClosed);
    assert_eq!(
        answers.len(),
        6,
        "the notification gets no answer: {answers:?}"
    );
    let ids: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
    assert_eq!(
        ids,
        [
            &json!(0),
            &json!(1),
            &json!(2),
            &json!(3),
            &json!(4),
            &json!("five")
        ]
    );
    for answer in &answers {
        assert_eq!(answer["jsonrpc"], "2.0");
    }

    let init = &answers[0]["result"];
    assert_eq!(init["protocolVersion"], "2025-11-25");
    assert_eq!(
        init["capabilities"],
        json!({"tools": {"listChanged": false}})
    );
    assert_eq!(init["serverInfo"]["name"], "easylabs-test");
    assert_eq!(init["serverInfo"]["version"], "0.0.0-test");
    assert_eq!(init["serverInfo"]["title"], "EasyLabs test");
    assert_eq!(
        init["instructions"],
        format!("{PROJECT_DATA_NOTE}\n\nRead and propose; a person accepts.")
    );
    assert_eq!(server.protocol_version(), Some("2025-11-25"));

    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "explain_block",
            "list_runs",
            "propose_rename_node",
            "read_graph"
        ]
    );
    assert!(answers[1]["result"].get("nextCursor").is_none());
    let explain = &tools[0];
    assert_eq!(explain["title"], "Explain block");
    assert_eq!(
        explain["inputSchema"],
        json!({
            "type": "object",
            "properties": {
                "block": {"type": "string", "description": "The block."},
                "detailed": {"type": "boolean", "description": "The detailed."},
                "max_lines": {"type": "integer", "minimum": 0, "description": "The max_lines."},
            },
            "required": ["block"],
            "additionalProperties": false,
        })
    );
    assert_eq!(explain["annotations"]["readOnlyHint"], true);
    let propose = &tools[2];
    assert_eq!(propose["annotations"]["readOnlyHint"], false);
    assert_eq!(propose["annotations"]["destructiveHint"], false);
    assert_eq!(
        propose["inputSchema"]["properties"]["graph"]["type"],
        "string"
    );

    let graph = project_data(&answers[2]);
    assert_eq!(graph["nodes"], 3);
    let content = &answers[2]["result"]["content"];
    assert_eq!(content[0]["type"], "text");
    let text: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&text, &answers[2]["result"]["structuredContent"]);

    assert_eq!(project_data(&answers[3])["runs"], json!(["r1", "r2"]));
    let explained = project_data(&answers[4]);
    assert_eq!(explained["detailed"], true);
    assert_eq!(explained["max_lines"], 3);

    assert_eq!(answers[5]["result"], json!({}));
}

#[test]
fn the_version_is_negotiated() {
    for (asked, answered) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2024-11-05", PROTOCOL_VERSIONS[0]),
        ("2026-07-28", PROTOCOL_VERSIONS[0]),
        ("not a version", PROTOCOL_VERSIONS[0]),
    ] {
        let reached = Arc::new(AtomicUsize::new(0));
        let (mut server, _root) = server("version", &reached);
        let answer = send(&mut server, &initialize(asked)).unwrap();
        assert_eq!(
            answer["result"]["protocolVersion"], answered,
            "asked {asked}"
        );
        assert_eq!(server.protocol_version(), Some(answered));
    }
}

#[test]
fn before_initialize_only_ping_is_answered() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("before_initialize", &reached);
    let ping = send(&mut server, &request(1, "ping", json!({}))).unwrap();
    assert_eq!(ping["result"], json!({}));
    let list = send(&mut server, &request(2, "tools/list", json!({}))).unwrap();
    assert_eq!(error_codes(&list), (-32600, "EL-MCP-108".to_owned()));
    assert_eq!(list["id"], 2);
    let called = send(
        &mut server,
        &call(3, "read_graph", json!({"graph": "graphs/main.json"})),
    );
    assert_eq!(
        error_codes(&called.unwrap()),
        (-32600, "EL-MCP-108".to_owned())
    );
    assert_eq!(server.protocol_version(), None);
    assert!(
        server.audit().is_empty(),
        "a refused message before initialize is no tool call"
    );
}

#[test]
fn initialize_is_answered_once_and_needs_a_version() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("initialize_once", &reached);
    let missing = request(1, "initialize", json!({"capabilities": {}}));
    assert_eq!(
        error_codes(&send(&mut server, &missing).unwrap()),
        (-32602, "EL-MCP-107".to_owned())
    );
    let no_params = json!({"jsonrpc": "2.0", "id": 2, "method": "initialize"}).to_string();
    assert_eq!(
        error_codes(&send(&mut server, &no_params).unwrap()),
        (-32602, "EL-MCP-107".to_owned())
    );
    let number = request(3, "initialize", json!({"protocolVersion": 2025}));
    assert_eq!(
        error_codes(&send(&mut server, &number).unwrap()),
        (-32602, "EL-MCP-107".to_owned())
    );
    start(&mut server);
    let again = send(&mut server, &initialize("2025-11-25")).unwrap();
    assert_eq!(error_codes(&again), (-32600, "EL-MCP-109".to_owned()));
    assert_eq!(server.protocol_version(), Some("2025-11-25"));
}

#[test]
fn a_closed_input_ends_the_session_and_a_last_line_without_break_counts() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("closed_input", &reached);
    let (answers, end) = session(&mut server, b"");
    assert_eq!((answers.len(), end), (0, SessionEnd::InputClosed));
    let (answers, end) = session(&mut server, request(7, "ping", json!({})).as_bytes());
    assert_eq!(end, SessionEnd::InputClosed);
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["id"], 7);
}

#[test]
fn notifications_and_client_answers_get_no_answer() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("notifications", &reached);
    start(&mut server);
    for line in [
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
        json!({"jsonrpc": "2.0", "method": "notifications/unknown"}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": [1, 2]}),
        json!({"jsonrpc": "2.0", "id": 5, "result": {}}),
        json!({"jsonrpc": "2.0", "id": 6, "error": {"code": -1, "message": "no"}}),
    ] {
        assert_eq!(send(&mut server, &line.to_string()), None, "{line}");
    }
}

#[test]
fn blank_lines_are_skipped_and_crlf_is_accepted() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("blank_lines", &reached);
    let input = format!("\n   \r\n{}\r\n\n", request(1, "ping", json!({})));
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::InputClosed);
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["result"], json!({}));
}

#[test]
fn initialize_needs_the_capabilities_and_the_client_of_the_specification() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("initialize_fields", &reached);
    let client = json!({"name": "c", "version": "1"});
    for params in [
        // Only the version.
        json!({"protocolVersion": "2025-11-25"}),
        json!({"protocolVersion": "2025-11-25", "clientInfo": client}),
        json!({"protocolVersion": "2025-11-25", "capabilities": {}}),
        json!({"protocolVersion": "2025-11-25", "capabilities": [], "clientInfo": client}),
        json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {}}),
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "c"}}),
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": 1, "version": "1"}}),
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "c", "version": 1}}),
    ] {
        let answer = send(&mut server, &request(1, "initialize", params.clone())).unwrap();
        assert_eq!(
            error_codes(&answer),
            (-32602, "EL-MCP-107".to_owned()),
            "{params}"
        );
        assert_eq!(server.protocol_version(), None);
    }
    let complete = json!({"protocolVersion": "2025-11-25", "capabilities": {},
                          "clientInfo": {"name": "c", "version": "1", "title": "C"}});
    let answer = send(&mut server, &request(2, "initialize", complete)).unwrap();
    assert_eq!(answer["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn a_client_that_asks_for_server_discover_first_can_fall_back_to_initialize() {
    // MCP 2026-07-28 asks for server/discover; this server speaks MCP 2025 only.
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("discover_first", &reached);
    let discover = send(&mut server, &request(1, "server/discover", json!({}))).unwrap();
    assert_eq!(error_codes(&discover), (-32601, "EL-MCP-106".to_owned()));
    assert_eq!(server.protocol_version(), None);
    start(&mut server);
    assert_eq!(server.protocol_version(), Some("2025-11-25"));
}
