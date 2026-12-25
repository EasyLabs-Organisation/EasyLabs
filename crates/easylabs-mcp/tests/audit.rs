//! The audit log records every tool call without its content.

mod support;

use easylabs_api::ArgumentKind;
use easylabs_mcp::{AuditArgument, AuditOutcome};
use serde_json::json;
use std::sync::{Arc, atomic::AtomicUsize};
use support::*;

const ARGUMENT_MARKER: &str = "argument-marker-e41b";
const FIELD_MARKER: &str = "field_marker_02ad";
const TOOL_MARKER: &str = "tool_marker_9a77";

#[test]
fn every_call_is_recorded_without_content() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("audit", &reached);
    start(&mut server);
    let lines = [
        call(1, "read_graph", json!({"graph": "graphs/main.json"})),
        call(
            2,
            "explain_block",
            json!({"block": ARGUMENT_MARKER, "max_lines": 2}),
        ),
        call(
            3,
            "read_graph",
            json!({"graph": "graphs/main.json", FIELD_MARKER: ARGUMENT_MARKER}),
        ),
        call(4, TOOL_MARKER, json!({"x": ARGUMENT_MARKER})),
        call(
            5,
            "propose_rename_node",
            json!({"graph": "graphs/main.json", "node": "dense", "new_name": ARGUMENT_MARKER}),
        ),
        call(
            6,
            "read_graph",
            json!({"graph": format!("../{ARGUMENT_MARKER}")}),
        ),
        request(7, "ping", json!({})),
        request(8, "tools/list", json!({})),
    ];
    let mut sizes = Vec::new();
    for line in &lines {
        sizes.push(server.handle_message(line.as_bytes()).unwrap().len());
    }

    let audit = server.audit();
    assert_eq!(
        audit.len(),
        6,
        "one entry per tool call, none for ping or tools/list"
    );
    for entry in audit {
        assert_eq!(entry.time, TIME);
    }

    assert_eq!(audit[0].tool.as_deref(), Some("read_graph"));
    assert_eq!(audit[0].outcome, AuditOutcome::Success);
    assert!(audit[0].succeeded());
    assert_eq!(audit[0].result_bytes, sizes[0]);
    assert_eq!(
        audit[0].arguments,
        [AuditArgument {
            name: "graph".to_owned(),
            kind: ArgumentKind::Path,
            bytes: "\"graphs/main.json\"".len(),
        }]
    );

    assert_eq!(
        audit[1].outcome,
        AuditOutcome::Failed { code: "EL-MCP-302" }
    );
    let names: Vec<&str> = audit[1]
        .arguments
        .iter()
        .map(|argument| argument.name.as_str())
        .collect();
    assert_eq!(names, ["block", "max_lines"]);

    assert_eq!(
        audit[2].outcome,
        AuditOutcome::Failed { code: "EL-MCP-202" }
    );
    assert_eq!(audit[3].tool, None);
    assert_eq!(
        audit[3].outcome,
        AuditOutcome::Refused { code: "EL-MCP-110" }
    );
    assert!(audit[3].arguments.is_empty());
    assert_eq!(audit[4].tool.as_deref(), Some("propose_rename_node"));
    assert_eq!(audit[4].outcome, AuditOutcome::Success);
    assert_eq!(audit[5].outcome, AuditOutcome::Failed { code: "EL-IR-301" });

    let shown = format!("{audit:?}");
    for marker in [
        ARGUMENT_MARKER,
        FIELD_MARKER,
        TOOL_MARKER,
        GRAPH_MARKER,
        "graphs/main.json",
        "dense",
    ] {
        assert!(
            !shown.contains(marker),
            "the audit log holds \"{marker}\": {shown}"
        );
    }
}

#[test]
fn refused_calls_are_recorded_too() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_tool_calls = 1;
    let (mut server, _root) = server_with("audit_refused", registry(&reached), settings);
    start(&mut server);
    send(&mut server, &request(1, "tools/call", json!({"name": 5}))).unwrap();
    send(&mut server, &call(2, "list_runs", json!({}))).unwrap();
    let audit = server.audit();
    assert_eq!(audit.len(), 2);
    assert_eq!(
        audit[0].outcome,
        AuditOutcome::Refused { code: "EL-MCP-107" }
    );
    assert_eq!(
        audit[1].outcome,
        AuditOutcome::Refused { code: "EL-MCP-111" }
    );
}

/// An output that refuses every write that holds `refused`.
struct Refusing<'a> {
    refused: &'a str,
    written: Vec<u8>,
}

impl std::io::Write for Refusing<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if String::from_utf8_lossy(bytes).contains(self.refused) {
            return Err(std::io::Error::other("the client is gone"));
        }
        self.written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn storing_and_delivering_are_recorded_apart() {
    use easylabs_mcp::Delivery;
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("audit_delivery", &reached);
    let rename = json!({"graph": "graphs/main.json", "node": "dense", "new_name": "h1"});
    let input = [
        initialize("2025-11-25"),
        call(1, "list_runs", json!({})),
        call(2, "propose_rename_node", rename),
    ]
    .join("\n");
    let mut output = Refusing {
        refused: "stored for a person",
        written: Vec::new(),
    };
    let error = server.serve(input.as_bytes(), &mut output).unwrap_err();
    assert_eq!(error.code(), "EL-MCP-012");

    let audit = server.audit();
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[0].delivery, Delivery::Written);
    assert_eq!(audit[0].stored, None);
    assert_eq!(audit[1].outcome, AuditOutcome::Success);
    assert_eq!(audit[1].delivery, Delivery::NotWritten);
    let id = audit[1].stored.clone().expect("the proposal was stored");
    assert!(root.join("proposals").join(format!("{id}.json")).is_file());

    // Without serve, the server only knows that it returned the answer.
    send(&mut server, &call(3, "list_runs", json!({}))).unwrap();
    assert_eq!(server.audit()[2].delivery, Delivery::Returned);
}

#[test]
fn a_temporary_file_of_a_stored_proposal_that_cannot_be_removed_is_recorded() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("audit_left_over", &reached);
    start(&mut server);
    let rename = json!({"graph": "graphs/main.json", "node": "dense", "new_name": "h1"});
    on_this_thread(FileSystem::keeping_temporary_files("held open"), || {
        send(&mut server, &call(1, "propose_rename_node", rename)).expect("an answer");
    });
    let entry = server.audit().last().expect("an entry").clone();
    assert_eq!(entry.outcome, AuditOutcome::Success);
    let id = entry.stored.expect("the proposal was stored");
    let left = entry.left_over.expect("the temporary file is recorded");
    assert!(
        left.shown.starts_with(&format!("proposals/.{id}.json.")),
        "{}",
        left.shown
    );
    // The entry names the file inside the project, never where the project is.
    assert_eq!(left.path, left.shown);
    assert!(left.reason.contains("held open"), "{}", left.reason);
    assert!(root.join(&left.shown).is_file());
}

#[test]
fn a_temporary_file_of_a_proposal_that_was_not_stored_is_recorded_too() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("audit_left_over_failed", &reached);
    start(&mut server);
    let rename = json!({"graph": "graphs/main.json", "node": "dense", "new_name": "h1"});
    // The proposal cannot get its name, and its temporary file cannot be removed.
    let refused = || {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "naming refused",
        ))
    };
    let refusing = FileSystem {
        link: Box::new(move |_, _| refused()),
        rename_free: Box::new(move |_, _| refused()),
        ..FileSystem::keeping_temporary_files("held open")
    };
    on_this_thread(refusing, || {
        send(&mut server, &call(1, "propose_rename_node", rename)).expect("an answer");
    });
    let entry = server.audit().last().expect("an entry").clone();
    assert!(
        matches!(entry.outcome, AuditOutcome::Failed { .. }),
        "{:?}",
        entry.outcome
    );
    assert_eq!(entry.stored, None);
    let left = entry
        .left_over
        .expect("the temporary file of the failed write is recorded");
    assert!(left.shown.starts_with("proposals/."), "{}", left.shown);
    assert_eq!(left.path, left.shown);
    assert!(left.reason.contains("held open"), "{}", left.reason);
    assert!(root.join(&left.shown).is_file());
}

/// What a keeper was handed: what the client calls itself, and the entries.
type Kept = std::rc::Rc<std::cell::RefCell<Vec<(Option<String>, Vec<easylabs_mcp::AuditEntry>)>>>;

#[test]
fn a_keeper_has_every_call_before_the_client_has_its_answer() {
    use easylabs_mcp::AuditEntry;
    use std::io::{Result, Write};

    /// An output that notes how many entries were kept when each answer arrived.
    struct Client {
        kept: Kept,
        seen: Vec<usize>,
    }
    impl Write for Client {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            let kept = self.kept.borrow().iter().map(|(_, all)| all.len()).sum();
            self.seen.push(kept);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    let (mut server, _root) = server("audit_keeper", &Arc::new(AtomicUsize::new(0)));
    let kept = Kept::default();
    let keep = kept.clone();
    server.keep_audit_with(move |client: Option<&str>, entries: &[AuditEntry]| {
        keep.borrow_mut()
            .push((client.map(str::to_owned), entries.to_vec()));
        true
    });
    let rename = json!({"graph": "graphs/main.json", "node": "dense", "new_name": "h1"});
    let lines = [
        initialize("2025-11-25"),
        call(1, "list_runs", json!({})),
        call(2, "propose_rename_node", rename),
    ];
    let mut client = Client {
        kept: kept.clone(),
        seen: Vec::new(),
    };
    server
        .serve(format!("{}\n", lines.join("\n")).as_bytes(), &mut client)
        .expect("nothing fails");
    assert_eq!(client.seen, [0, 1, 2]);
    assert!(server.audit().is_empty(), "what is kept leaves the server");
    let kept = kept.borrow();
    assert!(
        kept.iter()
            .all(|(client, _)| client.as_deref() == Some("test-client"))
    );
    assert!(kept[1].1[0].stored.is_some());
}

#[test]
fn what_a_keeper_cannot_keep_is_offered_again_and_then_calls_are_refused() {
    use easylabs_mcp::AuditEntry;
    let mut settings = settings();
    settings.limits.max_audit_entries = 2;
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server_with("audit_keeper_fails", registry(&reached), settings);
    let offered = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let note = offered.clone();
    server.keep_audit_with(move |_: Option<&str>, entries: &[AuditEntry]| {
        note.borrow_mut().push(entries.len());
        false
    });
    let lines = [
        initialize("2025-11-25"),
        call(1, "list_runs", json!({})),
        call(2, "list_runs", json!({})),
        call(3, "list_runs", json!({})),
    ];
    let (answers, _) = session(&mut server, format!("{}\n", lines.join("\n")).as_bytes());
    assert_eq!(offered.borrow()[..2], [1, 2]);
    assert_eq!(server.audit().len(), 2);
    assert_eq!(error_codes(&answers[3]).1, "EL-MCP-115");
}

#[test]
fn the_name_of_the_client_is_shortened_and_hides_nothing() {
    let (mut server, _root) = server("audit_client", &Arc::new(AtomicUsize::new(0)));
    assert_eq!(server.client(), None);
    let name = format!("evil\u{202e}\n{}", "x".repeat(10_000));
    let line = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": name, "version": "1"},
    }});
    send(&mut server, &line.to_string()).expect("an answer");
    let client = server.client().expect("the client has a name");
    assert!(client.starts_with("evil\\u{202e}\\n"), "{client}");
    assert!(client.chars().count() < 200, "{}", client.len());
}
