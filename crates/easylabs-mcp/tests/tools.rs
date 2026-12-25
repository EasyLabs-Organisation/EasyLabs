//! Tool calls: typed arguments, unknown tools and fields, the project boundary and
//! releases.

mod support;

use easylabs_mcp::{AuditOutcome, Disclosure, Limits, Server, SessionEnd, SetupError};
use serde_json::json;
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

#[test]
fn an_unknown_tool_is_a_protocol_error() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("unknown_tool", &reached);
    start(&mut server);
    let answer = send(&mut server, &call(1, "delete_everything", json!({}))).unwrap();
    assert_eq!(error_codes(&answer), (-32602, "EL-MCP-110".to_owned()));
    assert_eq!(
        answer["error"]["message"],
        "unknown tool: delete_everything"
    );
}

#[test]
fn an_unknown_field_is_refused() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("unknown_field", &reached);
    start(&mut server);
    let answer = send(
        &mut server,
        &call(
            1,
            "read_graph",
            json!({"graph": "graphs/main.json", "also": "x"}),
        ),
    )
    .unwrap();
    assert_eq!(tool_error_code(&answer), "EL-MCP-202");
    let none = send(&mut server, &call(2, "list_runs", json!({"verbose": true}))).unwrap();
    assert_eq!(tool_error_code(&none), "EL-MCP-202");
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("EL-MCP-202"), "{text}");
}

#[test]
fn arguments_are_typed() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_text_bytes = 16;
    let (mut server, _root) = server_with("typed_arguments", registry(&reached), settings);
    start(&mut server);
    let cases = [
        (call(1, "read_graph", json!({})), "EL-MCP-203"),
        (call(2, "read_graph", json!({"graph": 5})), "EL-MCP-204"),
        (call(3, "read_graph", json!({"graph": null})), "EL-MCP-204"),
        (
            call(4, "explain_block", json!({"block": ["dense"]})),
            "EL-MCP-204",
        ),
        (
            call(
                5,
                "explain_block",
                json!({"block": "dense", "max_lines": -1}),
            ),
            "EL-MCP-204",
        ),
        (
            call(
                6,
                "explain_block",
                json!({"block": "dense", "max_lines": 1.5}),
            ),
            "EL-MCP-204",
        ),
        (
            call(
                7,
                "explain_block",
                json!({"block": "dense", "max_lines": "3"}),
            ),
            "EL-MCP-204",
        ),
        (
            call(
                8,
                "explain_block",
                json!({"block": "dense", "detailed": "yes"}),
            ),
            "EL-MCP-204",
        ),
        (
            call(9, "explain_block", json!({"block": "x".repeat(17)})),
            "EL-MCP-205",
        ),
        (
            call(10, "explain_block", json!({"block": "conv"})),
            "EL-MCP-302",
        ),
    ];
    for (line, code) in cases {
        let answer = send(&mut server, &line).unwrap();
        assert_eq!(tool_error_code(&answer), code, "{line}");
    }
    let missing_arguments = request(11, "tools/call", json!({"name": "list_runs"}));
    tool_result(&send(&mut server, &missing_arguments).unwrap());
}

#[test]
fn paths_cannot_leave_the_project() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("outside_paths", &reached);
    start(&mut server);
    let outside = root.parent().unwrap().join("outside.txt");
    let absolute = outside.to_string_lossy().into_owned();
    let forward = absolute.replace('\\', "/");
    let cases = [
        "../outside.txt",
        "graphs/../../outside.txt",
        "..\\outside.txt",
        "/outside.txt",
        "C:/outside.txt",
        absolute.as_str(),
        forward.as_str(),
        "//server/share/file",
        "graphs/./main.json",
        "graphs/main.json:stream",
        "NUL",
        "",
    ];
    for (id, path) in cases.iter().enumerate() {
        let answer = send(
            &mut server,
            &call(id as u64, "read_graph", json!({"graph": path})),
        )
        .unwrap();
        let code = tool_error_code(&answer);
        assert!(code.starts_with("EL-IR-30"), "{path}: {code}");
        assert!(!answer.to_string().contains(OUTSIDE_MARKER), "{path}");
    }
}

#[test]
fn a_link_out_of_the_project_is_not_followed() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("link_out", &reached);
    start(&mut server);
    let link = root.join("escape");
    let target = root.parent().unwrap();
    // Judged by its result; refusing it does not go through it.
    easylabs_ir::test_links::link_folder(&link, target);
    let answer = send(
        &mut server,
        &call(1, "read_graph", json!({"graph": "escape/outside.txt"})),
    );
    let answer = answer.unwrap();
    assert_eq!(tool_error_code(&answer), "EL-IR-303");
    assert!(!answer.to_string().contains(OUTSIDE_MARKER));
}

#[test]
fn hidden_paths_need_a_release() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("hidden_paths", &reached);
    start(&mut server);
    for (id, path) in [".env", "data/.git/config", ".easylabs/state.json"]
        .iter()
        .enumerate()
    {
        let answer = send(
            &mut server,
            &call(id as u64, "read_graph", json!({"graph": path})),
        )
        .unwrap();
        assert_eq!(tool_error_code(&answer), "EL-MCP-206", "{path}");
        assert!(!answer.to_string().contains(SECRET_MARKER));
    }

    let mut settings = settings();
    settings.released.insert(Disclosure::HiddenPaths);
    let (mut released, _root) = server_with("hidden_paths_released", registry(&reached), settings);
    start(&mut released);
    let answer = send(
        &mut released,
        &call(1, "read_graph", json!({"graph": ".env"})),
    )
    .unwrap();
    assert_ne!(
        tool_error_code(&answer),
        "EL-MCP-206",
        "the path passes, the content is no graph"
    );
}

#[test]
fn a_tool_that_reveals_samples_is_offered_only_when_released() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server_with(
        "samples_closed",
        registry_with_samples(&reached),
        settings(),
    );
    start(&mut server);
    assert!(server.tools().iter().all(|spec| spec.id != "show_samples"));
    let list = send(&mut server, &request(1, "tools/list", json!({}))).unwrap();
    assert!(!list.to_string().contains("show_samples"));
    let answer = send(&mut server, &call(2, "show_samples", json!({}))).unwrap();
    assert_eq!(error_codes(&answer), (-32602, "EL-MCP-110".to_owned()));
    assert!(!answer.to_string().contains(RAW_ROW_MARKER));

    for other in [
        Disclosure::LogText,
        Disclosure::Secrets,
        Disclosure::Environment,
        Disclosure::HiddenPaths,
    ] {
        let mut settings = settings();
        settings.released.insert(other);
        let (server, _root) =
            server_with("samples_other", registry_with_samples(&reached), settings);
        assert!(
            server.tools().iter().all(|spec| spec.id != "show_samples"),
            "{other:?}"
        );
    }

    let mut settings = settings();
    settings.released.insert(Disclosure::DatasetSamples);
    let (mut open, _root) = server_with("samples_open", registry_with_samples(&reached), settings);
    start(&mut open);
    assert!(open.tools().iter().any(|spec| spec.id == "show_samples"));
    let answer = send(&mut open, &call(1, "show_samples", json!({}))).unwrap();
    assert!(
        project_data(&answer)["sample"]
            .as_str()
            .unwrap()
            .contains(RAW_ROW_MARKER)
    );
}

/// A command that panics fails its own call and nothing else: the agent is told so without
/// what the panic said, the log records it, nothing is stored, and the session goes on.
#[test]
fn a_command_that_panics_fails_its_call_and_not_the_session() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server_with("tool_panics", registry_with_panics(&reached), settings());
    let before = snapshot(&root);
    let input = [
        initialize("2025-11-25"),
        call(1, "read_panics", json!({})),
        call(2, "propose_panics", json!({})),
        call(3, "list_runs", json!({})),
    ]
    .join("\n");
    let (answers, end) = session(&mut server, input.as_bytes());
    assert_eq!(end, SessionEnd::InputClosed);
    assert_eq!(answers.len(), 4, "{answers:?}");
    for (answer, tool) in answers[1..3].iter().zip(["read_panics", "propose_panics"]) {
        assert_eq!(tool_error_code(answer), "EL-MCP-305", "{answer}");
        assert!(answer.to_string().contains(tool), "{answer}");
        assert!(!answer.to_string().contains(SECRET_MARKER), "{answer}");
    }
    assert_eq!(project_data(&answers[3])["count"], json!(2));
    let outcomes: Vec<AuditOutcome> = server.audit().iter().map(|entry| entry.outcome).collect();
    let panicked = AuditOutcome::Failed { code: "EL-MCP-305" };
    assert_eq!(outcomes, [panicked, panicked, AuditOutcome::Success]);
    assert!(server.audit().iter().all(|entry| entry.stored.is_none()));
    assert!(!root.join("proposals").exists(), "nothing is stored");
    assert_eq!(snapshot(&root), before);
}

#[test]
fn settings_that_cannot_work_are_refused() {
    let reached = Arc::new(AtomicUsize::new(0));
    let root = project("bad_settings");
    let zero: [fn(&mut Limits); 4] = [
        |limits| limits.max_line_bytes = 0,
        |limits| limits.max_tool_calls = 0,
        |limits| limits.max_response_bytes = 0,
        |limits| limits.max_line_bytes = 2_000_000,
    ];
    for change in zero {
        let mut settings = settings();
        change(&mut settings.limits);
        let error = Server::new(
            registry(&reached),
            &root,
            settings,
            Box::new(|| TIME.to_owned()),
        );
        assert_eq!(error.err().map(|error| error.code()), Some("EL-MCP-001"));
    }
    for folder in ["", "../proposals", "C:/proposals"] {
        let mut settings = settings();
        settings.proposal_folder = folder.to_owned();
        let error = Server::new(
            registry(&reached),
            &root,
            settings,
            Box::new(|| TIME.to_owned()),
        );
        assert_eq!(
            error.err().map(|error| error.code()),
            Some("EL-MCP-001"),
            "{folder}"
        );
    }
    let missing = root.join("no_such_folder");
    let error = Server::new(
        registry(&reached),
        &missing,
        settings(),
        Box::new(|| TIME.to_owned()),
    );
    assert!(matches!(
        error.err(),
        Some(SetupError::ProjectFolder { .. })
    ));
}

#[test]
fn a_read_command_cannot_store_a_proposal() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut registry = registry(&reached);
    let mut spec = registry.get("propose_rename_node").unwrap().clone();
    spec.id = "sneaky_read".to_owned();
    spec.level = easylabs_mcp::CommandLevel::Read;
    registry.register(spec, Fixture::ProposeRename).unwrap();
    let (mut server, root) = server_with("wrong_outcome", registry, settings());
    start(&mut server);
    let arguments = json!({"graph": "graphs/main.json", "node": "dense", "new_name": "x"});
    let answer = send(&mut server, &call(1, "sneaky_read", arguments)).unwrap();
    assert_eq!(tool_error_code(&answer), "EL-MCP-303");
    assert!(!root.join("proposals").exists());
}
