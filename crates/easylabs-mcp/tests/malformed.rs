//! Every message is untrusted: bad messages get JSON-RPC errors, limits hold, and the
//! server keeps serving.

mod support;

use easylabs_mcp::SessionEnd;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

/// After a bad message, the server still answers a ping.
fn still_serving(server: &mut easylabs_mcp::Server<Fixture>) {
    let ping = send(server, &request(999, "ping", json!({}))).expect("ping is answered");
    assert_eq!(ping["result"], json!({}), "{ping}");
}

#[test]
fn every_kind_of_bad_message_gets_its_error() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("bad_messages", &reached);
    start(&mut server);
    let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
    let cases: Vec<(String, i64, &str, Value)> = vec![
        ("not json".into(), -32700, "EL-IR-003", Value::Null),
        (
            "{\"jsonrpc\":\"2.0\",".into(),
            -32700,
            "EL-IR-003",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"} x"#.into(),
            -32700,
            "EL-IR-003",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","id":2}"#.into(),
            -32700,
            "EL-IR-002",
            Value::Null,
        ),
        (deep, -32700, "EL-MCP-103", Value::Null),
        (
            format!("[{}]", request(1, "ping", json!({}))),
            -32600,
            "EL-MCP-104",
            Value::Null,
        ),
        ("[]".into(), -32600, "EL-MCP-104", Value::Null),
        ("42".into(), -32600, "EL-MCP-105", Value::Null),
        ("\"ping\"".into(), -32600, "EL-MCP-105", Value::Null),
        ("null".into(), -32600, "EL-MCP-105", Value::Null),
        (
            r#"{"id":1,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":2.0,"id":1,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":[1],"method":"ping"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"2.0"}"#.into(),
            -32600,
            "EL-MCP-105",
            Value::Null,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":7}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","extra":1}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","result":{}}"#.into(),
            -32600,
            "EL-MCP-105",
            json!(1),
        ),
        (
            r#"{"jsonrpc":"2.0","id":"a","method":"ping","params":[]}"#.into(),
            -32602,
            "EL-MCP-107",
            json!("a"),
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":"x"}"#.into(),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(1, "resources/list", json!({})),
            -32601,
            "EL-MCP-106",
            json!(1),
        ),
        (
            request(1, "Tools/List", json!({})),
            -32601,
            "EL-MCP-106",
            json!(1),
        ),
        (
            request(1, "tools/list", json!({"cursor": "abc"})),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(1, "tools/call", json!({})),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(1, "tools/call", json!({"name": 5})),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(
                1,
                "tools/call",
                json!({"name": "list_runs", "arguments": [1]}),
            ),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(
                1,
                "tools/call",
                json!({"name": "list_runs", "arguments": "x"}),
            ),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
        (
            request(1, "tools/call", json!({"name": "list_runs", "extra": 1})),
            -32602,
            "EL-MCP-107",
            json!(1),
        ),
    ];
    for (line, rpc, code, id) in cases {
        let answer = send(&mut server, &line).unwrap_or_else(|| panic!("no answer to {line}"));
        assert_eq!(error_codes(&answer), (rpc, code.to_owned()), "{line}");
        assert_eq!(answer["id"], id, "{line}");
        assert!(answer.get("result").is_none(), "{line}");
        still_serving(&mut server);
    }
}

#[test]
fn bytes_that_are_not_utf8_are_a_parse_error() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("not_utf8", &reached);
    let answer = send_bytes(
        &mut server,
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}",
    )
    .unwrap();
    assert_eq!(error_codes(&answer), (-32700, "EL-MCP-102".to_owned()));
    still_serving(&mut server);
}

#[test]
fn a_line_over_the_limit_is_refused_and_skipped() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_line_bytes = 200;
    let (mut server, _root) = server_with("long_line", registry(&reached), settings);
    let long = request(1, "ping", json!({"_meta": {"padding": "x".repeat(500)}}));
    let input = format!("{long}\n{}\n", request(2, "ping", json!({})));
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::InputClosed);
    assert_eq!(answers.len(), 2);
    assert_eq!(error_codes(&answers[0]), (-32700, "EL-MCP-101".to_owned()));
    assert_eq!(answers[0]["id"], Value::Null);
    assert_eq!(answers[1]["id"], 2);
    assert_eq!(answers[1]["result"], json!({}));
    let direct = send(&mut server, &long).unwrap();
    assert_eq!(error_codes(&direct), (-32700, "EL-MCP-101".to_owned()));
}

#[test]
fn too_many_tool_calls_are_refused_and_the_rest_keeps_working() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_tool_calls = 2;
    let (mut server, _root) = server_with("call_limit", registry(&reached), settings);
    start(&mut server);
    for id in 1..=2 {
        let answer = send(&mut server, &call(id, "list_runs", json!({}))).unwrap();
        tool_result(&answer);
    }
    let third = send(&mut server, &call(3, "list_runs", json!({}))).unwrap();
    assert_eq!(error_codes(&third), (-32000, "EL-MCP-111".to_owned()));
    let unknown = send(&mut server, &call(4, "no_such_tool", json!({}))).unwrap();
    assert_eq!(error_codes(&unknown), (-32000, "EL-MCP-111".to_owned()));
    still_serving(&mut server);
    let list = send(&mut server, &request(5, "tools/list", json!({}))).unwrap();
    assert!(list["result"]["tools"].is_array());
}

#[test]
fn too_many_messages_end_the_session() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_messages = 3;
    let (mut server, _root) = server_with("message_limit", registry(&reached), settings);
    let input: Vec<String> = (1..=6).map(|id| request(id, "ping", json!({}))).collect();
    let (answers, end) = session(&mut server, input.join("\n").as_bytes());
    assert_eq!(end, SessionEnd::MessageLimit);
    assert_eq!(answers.len(), 4, "three pings and one refusal: {answers:?}");
    assert_eq!(error_codes(&answers[3]), (-32000, "EL-MCP-112".to_owned()));
    assert_eq!(
        answers[3]["id"], 4,
        "the refusal keeps the id of the request"
    );
    assert_eq!(
        server.handle_message(request(9, "ping", json!({})).as_bytes()),
        None
    );
    let (answers, end) = session(&mut server, request(10, "ping", json!({})).as_bytes());
    assert_eq!((answers.len(), end), (0, SessionEnd::MessageLimit));
}

#[test]
fn an_answer_over_the_limit_is_replaced_by_an_error() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    // Room for the greeting, not for the list of the tools or the names of this graph.
    settings.limits.max_response_bytes = 700;
    let (mut server, root) = server_with("response_limit", registry(&reached), settings);
    let nodes: Vec<Value> = (0..40)
        .map(|index| json!({"id": format!("{GRAPH_MARKER}-{index}")}))
        .collect();
    let graph = json!({"nodes": nodes}).to_string();
    std::fs::write(root.join("graphs/main.json"), graph).unwrap();
    start(&mut server);
    let list = send(&mut server, &request(1, "tools/list", json!({}))).unwrap();
    assert_eq!(error_codes(&list), (-32603, "EL-MCP-113".to_owned()));
    assert_eq!(list["id"], 1);
    let graph = send(
        &mut server,
        &call(2, "read_graph", json!({"graph": "graphs/main.json"})),
    );
    let graph = graph.unwrap();
    assert_eq!(error_codes(&graph), (-32603, "EL-MCP-113".to_owned()));
    assert!(!graph.to_string().contains(GRAPH_MARKER));
    still_serving(&mut server);
}

#[test]
fn random_bytes_never_stop_the_server() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("random_bytes", &reached);
    start(&mut server);
    let limit = server.settings().limits.max_response_bytes;
    let alphabet =
        b"{}[]\":,0123456789.-eE truefalsnul\\/\x00\x7f\xc3\xa9\xffabcjsonrpcidmethodparams";
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..500 {
        let mut line = Vec::new();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let length = (state % 120) as usize;
        for _ in 0..length {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            line.push(alphabet[(state % alphabet.len() as u64) as usize]);
        }
        line.retain(|byte| *byte != b'\n');
        let Some(bytes) = server.handle_message(&line) else {
            continue;
        };
        assert!(bytes.len() <= limit, "{} bytes", bytes.len());
        let answer: Value = serde_json::from_slice(&bytes).expect("every answer is JSON");
        assert_eq!(answer["jsonrpc"], "2.0");
        assert!(answer.get("id").is_some(), "{answer}");
        match answer.get("error") {
            Some(error) => {
                let code = error["code"].as_i64().unwrap_or_default();
                let known = [-32700, -32600, -32601, -32602, -32603, -32000];
                assert!(known.contains(&code), "{answer}");
                let own = error["data"]["code"].as_str().unwrap_or_default();
                assert!(
                    own.starts_with("EL-IR-") || own.starts_with("EL-MCP-"),
                    "{answer}"
                );
            }
            None => assert!(answer.get("result").is_some(), "{answer}"),
        }
    }
    still_serving(&mut server);
}
