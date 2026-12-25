//! A command of the level execute is never visible and never callable, on every public way
//! of the server: `tools`, `handle_message` and `serve`, before and after `initialize`,
//! with every release switched on.

mod support;

use easylabs_mcp::{CommandLevel, Disclosure, Server, SessionEnd};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use support::*;

/// Settings with every kind of content released.
fn everything_released() -> easylabs_mcp::Settings {
    let mut settings = settings();
    for kind in [
        Disclosure::DatasetSamples,
        Disclosure::LogText,
        Disclosure::Environment,
        Disclosure::Secrets,
        Disclosure::HiddenPaths,
    ] {
        settings.released.insert(kind);
    }
    settings
}

/// The error of an answer without its id, to compare two refusals.
fn refusal(answer: &Value) -> (i64, String) {
    error_codes(answer)
}

fn names_tried() -> Vec<String> {
    [
        "run_training",
        "RUN_TRAINING",
        "Run_Training",
        " run_training",
        "run_training ",
        "run_training\n",
        "run_training\u{0}",
        "Run training",
        "run-training",
        "run.training",
        "tools/run_training",
        "easylabs/run_training",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect()
}

fn assert_execute_absent(server: &mut Server<Fixture>) {
    assert!(
        server
            .tools()
            .iter()
            .all(|spec| spec.level != CommandLevel::Execute)
    );
    assert!(server.tools().iter().all(|spec| spec.id != "run_training"));
    let list = send(server, &request(100, "tools/list", json!({}))).unwrap();
    assert!(list["result"]["tools"].is_array(), "{list}");
    assert!(!list.to_string().contains("run_training"));
    assert!(!list.to_string().contains("Run training"));
}

#[test]
fn an_execute_command_is_never_listed_or_called() {
    let reached = Arc::new(AtomicUsize::new(0));
    for (name, settings) in [
        ("execute_default", settings()),
        ("execute_released", everything_released()),
    ] {
        let (mut server, _root) = server_with(name, registry_with_samples(&reached), settings);

        // Before initialize.
        assert!(
            server
                .tools()
                .iter()
                .all(|spec| spec.level != CommandLevel::Execute)
        );
        let early = send(
            &mut server,
            &call(1, "run_training", json!({"recipe": "recipe.toml"})),
        );
        assert!(early.unwrap().get("error").is_some());

        start(&mut server);
        assert_execute_absent(&mut server);

        let unknown = send(&mut server, &call(2, "no_such_tool", json!({}))).unwrap();
        for (id, tool) in names_tried().iter().enumerate() {
            for arguments in [json!({"recipe": "recipe.toml"}), json!({}), json!(null)] {
                let line = if arguments.is_null() {
                    request(10 + id as u64, "tools/call", json!({"name": tool}))
                } else {
                    call(10 + id as u64, tool, arguments)
                };
                let answer = send(&mut server, &line).unwrap();
                assert_eq!(refusal(&answer), refusal(&unknown), "{tool:?}");
                assert_eq!(
                    answer["error"]["message"]
                        .as_str()
                        .map(|m| m.starts_with("unknown tool")),
                    Some(true)
                );
            }
        }
        // As a method, too.
        let method = send(&mut server, &request(50, "run_training", json!({}))).unwrap();
        assert_eq!(error_codes(&method).0, -32601);
        let method = send(&mut server, &request(51, "tools/run_training", json!({}))).unwrap();
        assert_eq!(error_codes(&method).0, -32601);

        // Through serve.
        let input = [
            request(60, "tools/list", json!({})),
            call(61, "run_training", json!({"recipe": "recipe.toml"})),
        ]
        .join("\n");
        let (answers, end) = session(&mut server, input.as_bytes());
        assert_eq!(end, SessionEnd::InputClosed);
        assert!(!answers[0].to_string().contains("run_training"));
        assert_eq!(refusal(&answers[1]), refusal(&unknown));

        // The audit log does not name it either.
        assert!(
            server
                .audit()
                .iter()
                .all(|entry| entry.tool.as_deref() != Some("run_training"))
        );
    }
    assert_eq!(
        reached.load(Ordering::SeqCst),
        0,
        "the execute handler was reached"
    );
}

#[test]
fn a_registry_of_only_execute_commands_offers_nothing() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut only = easylabs_mcp::CommandRegistry::new();
    for (id, handler) in [
        ("run_a", Fixture::RunTraining(Arc::clone(&reached))),
        ("run_b", Fixture::RunTraining(Arc::clone(&reached))),
    ] {
        only.register(
            easylabs_mcp::CommandSpec {
                id: id.to_owned(),
                level: CommandLevel::Execute,
                title: "Run".to_owned(),
                summary: "Runs.".to_owned(),
                arguments: Vec::new(),
            },
            handler,
        )
        .unwrap();
    }
    let (mut server, _root) = server_with("execute_only", only, everything_released());
    start(&mut server);
    assert!(server.tools().is_empty());
    let list = send(&mut server, &request(1, "tools/list", json!({}))).unwrap();
    assert_eq!(list["result"]["tools"], json!([]));
    for name in ["run_a", "run_b"] {
        let answer = send(&mut server, &call(2, name, json!({}))).unwrap();
        assert_eq!(error_codes(&answer), (-32602, "EL-MCP-110".to_owned()));
    }
    assert_eq!(reached.load(Ordering::SeqCst), 0);
}
