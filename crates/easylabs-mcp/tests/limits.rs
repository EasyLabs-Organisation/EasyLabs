//! The limits of a session as the client sees them: what is answered at the message limit,
//! and that no answer is longer than the answer limit.

mod support;

use easylabs_mcp::SessionEnd;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

/// A server whose session may send `messages` messages.
fn limited(name: &str, messages: u64) -> easylabs_mcp::Server<Fixture> {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_messages = messages;
    server_with(name, registry(&reached), settings).0
}

#[test]
fn a_notification_at_the_message_limit_gets_no_answer() {
    // The smallest case: `max_messages = 1`, `initialize`, then the
    // notification `notifications/initialized`, which must never be answered.
    let mut server = limited("limit_notification", 1);
    let answer = send(&mut server, &initialize("2025-11-25")).unwrap();
    assert!(answer["result"].is_object(), "{answer}");
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(send(&mut server, &note.to_string()), None);
    assert!(server.has_ended());
    assert_eq!(send(&mut server, &request(2, "ping", json!({}))), None);
}

#[test]
fn only_a_message_with_a_readable_id_is_answered_past_the_limit() {
    let over_limit: [(&str, Option<Value>); 8] = [
        (
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            None,
        ),
        (
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":[1]}"#,
            None,
        ),
        (r#"{"jsonrpc":"2.0","id":5,"result":{}}"#, None),
        ("   ", None),
        ("not json", None),
        (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, None),
        (
            r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#,
            Some(json!(7)),
        ),
        (
            r#"{"jsonrpc":"1.0","id":"x","method":"ping"}"#,
            Some(json!("x")),
        ),
    ];
    for (index, (line, id)) in over_limit.into_iter().enumerate() {
        let mut server = limited(&format!("limit_kind_{index}"), 1);
        let ping = send(&mut server, &request(1, "ping", json!({}))).unwrap();
        assert_eq!(ping["result"], json!({}));
        let answer = send(&mut server, line);
        match id {
            None => assert_eq!(answer, None, "{line}"),
            Some(id) => {
                let answer = answer.unwrap_or_else(|| panic!("no answer to {line}"));
                assert_eq!(error_codes(&answer), (-32000, "EL-MCP-112".to_owned()));
                assert_eq!(answer["id"], id, "{line}");
            }
        }
        assert!(server.has_ended(), "{line}");
        assert_eq!(send(&mut server, &request(9, "ping", json!({}))), None);
    }
}

#[test]
fn a_long_line_past_the_limit_gets_no_answer() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_messages = 1;
    settings.limits.max_line_bytes = 200;
    let (mut server, _root) = server_with("limit_long_line", registry(&reached), settings);
    let long = request(2, "ping", json!({"_meta": {"padding": "x".repeat(500)}}));
    let input = format!(
        "{}\n{long}\n{}\n",
        request(1, "ping", json!({})),
        request(3, "ping", json!({}))
    );
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::MessageLimit);
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0]["id"], 1);
}

#[test]
fn serve_ends_at_the_limit_without_answering_a_notification() {
    let mut server = limited("limit_serve", 2);
    let input = [
        initialize("2025-11-25"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        request(1, "ping", json!({})),
    ]
    .join("\n");
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::MessageLimit);
    assert_eq!(answers.len(), 1, "only initialize is answered: {answers:?}");
    assert_eq!(answers[0]["id"], 0);
}

/// Settings whose answers may be at most `bytes` long.
fn answer_limit(bytes: usize) -> easylabs_mcp::Settings {
    let mut settings = settings();
    settings.limits.max_response_bytes = bytes;
    settings
}

#[test]
fn an_answer_limit_that_cannot_hold_initialize_is_refused() {
    // 100 bytes cannot hold the answer to `initialize`, and not even the error that would
    // replace it.
    let reached = Arc::new(AtomicUsize::new(0));
    let root = project("limit_setup");
    for settings in [answer_limit(100), {
        let mut long = answer_limit(600);
        long.instructions = Some("i".repeat(1_000));
        long
    }] {
        let error = easylabs_mcp::Server::new(
            registry(&reached),
            &root,
            settings,
            Box::new(|| TIME.to_owned()),
        );
        assert_eq!(error.err().map(|error| error.code()), Some("EL-MCP-001"));
    }
}

#[test]
fn no_written_answer_is_longer_than_the_limit() {
    let reached = Arc::new(AtomicUsize::new(0));
    // Room for the greeting, not for the list of the tools.
    let limit = 700;
    let (mut server, _root) = server_with("limit_written", registry(&reached), answer_limit(limit));
    let long_id = "i".repeat(400);
    let lines = [
        initialize("2025-11-25"),
        request(1, "tools/list", json!({})),
        json!({"jsonrpc": "2.0", "id": long_id, "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": long_id, "method": "tools/list"}).to_string(),
        json!({"jsonrpc": "2.0", "id": long_id, "method": "no/such/method"}).to_string(),
        json!({"jsonrpc": "1.0", "id": long_id, "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": long_id, "method": "tools/call",
               "params": {"name": "read_graph", "arguments": {"graph": "graphs/main.json"}}})
        .to_string(),
        initialize("2025-11-25"),
        request(2, "ping", json!({})),
    ];
    let (answers, _end) = session(&mut server, lines.join("\n").as_bytes());
    assert_eq!(answers.len(), lines.len());
    let mut output = Vec::new();
    let (mut again, _root) = server_with(
        "limit_written_bytes",
        registry(&reached),
        answer_limit(limit),
    );
    again
        .serve(lines.join("\n").as_bytes(), &mut output)
        .unwrap();
    for line in String::from_utf8(output).unwrap().lines() {
        assert!(line.len() <= limit, "{} bytes: {line}", line.len());
    }
    assert_eq!(error_codes(&answers[1]), (-32603, "EL-MCP-113".to_owned()));
    assert_eq!(answers[8]["id"], 2);
    assert_eq!(answers[8]["result"], json!({}));
}

#[test]
fn an_id_over_the_id_limit_is_refused_without_echoing_it() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("limit_id", &reached);
    let limit = server.settings().limits.max_id_bytes;
    let fits = "i".repeat(limit - 2);
    let answer = send(
        &mut server,
        &json!({"jsonrpc": "2.0", "id": fits, "method": "ping"}).to_string(),
    )
    .unwrap();
    assert_eq!(answer["id"], json!(fits));
    let long = "i".repeat(limit - 1);
    let answer = send(
        &mut server,
        &json!({"jsonrpc": "2.0", "id": long, "method": "ping"}).to_string(),
    )
    .unwrap();
    assert_eq!(error_codes(&answer), (-32600, "EL-MCP-105".to_owned()));
    assert_eq!(answer["id"], Value::Null);
}
