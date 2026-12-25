//! A command of the level read declares every member its report may hold. One that declares
//! none is not offered, and a report with a member it does not declare is not handed out:
//! neither the member nor its name reaches the agent.

mod support;

use easylabs_mcp::AuditOutcome;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

fn listed(server: &mut easylabs_mcp::Server<Fixture>) -> Vec<String> {
    let answer = send(server, &request(1, "tools/list", json!({}))).unwrap();
    answer["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_read_command_that_declares_no_members_is_not_offered() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _) = server_with(
        "fields_undeclared",
        registry_with_undeclared(&reached),
        settings(),
    );
    start(&mut server);
    let names = listed(&mut server);
    assert!(!names.contains(&"count_undeclared".to_owned()), "{names:?}");
    assert!(names.contains(&"count_leaky".to_owned()), "{names:?}");
    let unknown = send(&mut server, &call(2, "no_such_command", json!({}))).unwrap();
    let undeclared = send(&mut server, &call(3, "count_undeclared", json!({}))).unwrap();
    assert_eq!(
        error_codes(&undeclared),
        error_codes(&unknown),
        "{undeclared}"
    );
}

#[test]
fn a_report_with_a_member_it_does_not_declare_is_not_handed_out() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _) = server_with(
        "fields_leaky",
        registry_with_undeclared(&reached),
        settings(),
    );
    start(&mut server);
    let answer: Value = send(&mut server, &call(2, "count_leaky", json!({}))).unwrap();
    assert_eq!(tool_error_code(&answer), "EL-MCP-304", "{answer}");
    let text = answer.to_string();
    assert!(!text.contains(GRAPH_MARKER), "{text}");
    assert!(!text.contains("seen-"), "{text}");
    assert_eq!(
        server.audit().last().map(|entry| entry.outcome),
        Some(AuditOutcome::Failed { code: "EL-MCP-304" })
    );
    // A command that keeps to its declaration answers as before.
    let answer = send(
        &mut server,
        &call(3, "read_graph", json!({"graph": "graphs/main.json"})),
    )
    .unwrap();
    assert_eq!(project_data(&answer)["nodes"], json!(3));
}
