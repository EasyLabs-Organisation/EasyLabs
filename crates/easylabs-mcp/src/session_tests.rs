//! Tests that force a failure inside the server (see [`crate::fault`]) and check that what
//! the server reports as failed leaves no trace, on disk or in the session, and that what
//! it reports as done is there in full.

use crate::{
    Acceptance, AuditOutcome, CommandLevel, CommandRegistry, CommandSpec, InterruptedState, Limits,
    ProposalDraft, ProposalError, ProposalTarget, Server, ServerIdentity, Settings, ToolError,
    ToolHandler, ToolOutcome, ToolRequest, accept_proposal,
    fault::{self, Step},
    interrupted_acceptances, read_proposal, undo_interrupted,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// The commands of these tests.
pub(crate) enum Command {
    /// Reports nothing.
    Quiet,
    /// Proposes to change `target.json`.
    Propose,
}

impl ToolHandler for Command {
    fn report_members(&self) -> Option<&[&str]> {
        Some(&[])
    }

    fn call(&self, _request: &ToolRequest<'_>) -> Result<ToolOutcome, ToolError> {
        Ok(match self {
            Self::Quiet => ToolOutcome::Report(serde_json::Map::new()),
            Self::Propose => ToolOutcome::Proposal(ProposalDraft {
                summary: "Set the value to 1.".to_owned(),
                targets: vec![ProposalTarget {
                    path: "target.json".to_owned(),
                    expected_sha256: None,
                }],
                change: json!({"op": "set", "value": 1}),
            }),
        })
    }
}

/// Settings with room for every answer of these tests.
pub(crate) fn settings() -> Settings {
    Settings {
        identity: ServerIdentity {
            name: "easylabs-test".to_owned(),
            version: "0.0.0".to_owned(),
            title: None,
        },
        limits: Limits {
            max_line_bytes: 64 * 1024,
            max_depth: 16,
            max_id_bytes: 32,
            max_messages: 1_000,
            max_tool_calls: 100,
            max_response_bytes: 64 * 1024,
            max_path_bytes: 256,
            max_text_bytes: 1_024,
            max_file_bytes: 64 * 1024,
            max_proposal_bytes: 16 * 1024,
            max_proposal_targets: 4,
            max_proposals_listed: 100,
            max_stored_proposals: 1_000,
            max_stored_proposal_bytes: 16 * 1024 * 1024,
            max_audit_entries: 1_000,
            max_folder_entries: 100,
        },
        released: BTreeSet::new(),
        areas: BTreeMap::new(),
        proposal_folder: "proposals".to_owned(),
        instructions: None,
    }
}

/// A fresh, empty folder for one test, removed again with the value, also when the test
/// fails. Bind it before anything that holds files in it, so that it goes last.
pub(crate) struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fresh, empty folder for the test `name`.
pub(crate) fn folder(name: &str) -> Scratch {
    // Directly in the temporary folder: a shared parent folder would stay behind.
    let root =
        std::env::temp_dir().join(format!("easylabs-mcp-unit-{name}-{}", std::process::id()));
    if root.exists() {
        let _ = fs::remove_dir_all(&root);
    }
    let created = fs::create_dir_all(&root);
    assert!(created.is_ok(), "{created:?}");
    Scratch(root)
}

/// A server with a read and a propose command over a fresh project folder, and that folder.
fn server(name: &str) -> (Scratch, Server<Command>) {
    server_with(name, settings())
}

fn server_with(name: &str, settings: Settings) -> (Scratch, Server<Command>) {
    let mut registry = CommandRegistry::new();
    for (id, level, command) in [
        ("quiet", CommandLevel::Read, Command::Quiet),
        ("propose", CommandLevel::Propose, Command::Propose),
    ] {
        let spec = CommandSpec {
            id: id.to_owned(),
            level,
            title: id.to_owned(),
            summary: format!("The command {id}."),
            arguments: Vec::new(),
        };
        assert!(registry.register(spec, command).is_ok());
    }
    let root = folder(name);
    assert!(fs::write(root.join("target.json"), "{}").is_ok());
    match Server::new(registry, &root, settings, Box::new(|| "t".to_owned())) {
        Ok(server) => (root, server),
        Err(error) => panic!("{error}"),
    }
}

fn parse(bytes: Option<Vec<u8>>) -> Value {
    let bytes = bytes.unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn initialize() -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"}}})
    .to_string()
}

fn propose(id: u64) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
           "params": {"name": "propose", "arguments": {}}})
    .to_string()
}

/// Whether `answer` tells the client that the call failed.
fn failed(answer: &Value) -> bool {
    answer.get("error").is_some() || answer["result"]["isError"] == json!(true)
}

/// Every file and folder below `root`, with the bytes of the files.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(folder: &Path, found: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.insert(path.clone(), None);
                walk(&path, found);
            } else {
                found.insert(path.clone(), fs::read(&path).ok());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, &mut found);
    found
}

#[test]
fn an_initialize_whose_answer_is_replaced_does_not_begin_the_session() {
    let (_folder, mut server) = server("replaced_initialize");
    fault::fail_at(Step::Answer);
    let answer = parse(server.handle_message(initialize().as_bytes()));
    fault::clear();
    assert_eq!(answer["error"]["data"]["code"], "EL-MCP-113", "{answer}");
    assert_eq!(answer["id"], 1);
    assert_eq!(server.protocol_version(), None);

    // The client may try again, and then the session begins.
    let again = parse(server.handle_message(initialize().as_bytes()));
    assert_eq!(again["result"]["protocolVersion"], "2025-11-25", "{again}");
    assert_eq!(server.protocol_version(), Some("2025-11-25"));
}

#[test]
fn a_failure_at_any_step_of_storing_a_proposal_leaves_no_trace() {
    let steps = [
        (None, true),
        (Some(Step::Answer), false),
        (Some(Step::Fingerprint), false),
        (Some(Step::Budget), false),
        (Some(Step::Folder), false),
        (Some(Step::Write), false),
        // The file got its name before the error: the proposal is stored.
        (Some(Step::AfterWrite), true),
    ];
    for proposal_folder in ["proposals", "deep/er/proposals"] {
        for (index, (step, stored)) in steps.iter().enumerate() {
            let mut settings = settings();
            settings.proposal_folder = proposal_folder.to_owned();
            let name = format!("store_step_{index}_{}", proposal_folder.len());
            let (_folder, mut server) = server_with(&name, settings);
            let root = server.project().root().to_owned();
            assert!(!failed(&parse(
                server.handle_message(initialize().as_bytes())
            )));
            let before = snapshot(&root);

            if let Some(step) = step {
                fault::fail_at(*step);
            }
            let answer = parse(server.handle_message(propose(7).as_bytes()));
            fault::clear();
            let shown = format!("{proposal_folder} {step:?}: {answer}");
            assert_eq!(answer["id"], 7, "{shown}");
            let Some(entry) = server.audit().last() else {
                panic!("no audit entry: {shown}");
            };

            if *stored {
                assert!(!failed(&answer), "{shown}");
                let id = answer["result"]["structuredContent"]["proposal"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                assert_eq!(entry.outcome, AuditOutcome::Success, "{shown}");
                assert_eq!(entry.stored.as_deref(), Some(id.as_str()), "{shown}");
                let proposal = read_proposal(server.project(), server.settings(), &id);
                assert!(proposal.is_ok(), "{shown}: {proposal:?}");
                // Exactly the file and the folders it needed are new; nothing else changed.
                let after = snapshot(&root);
                let added: Vec<&PathBuf> = after
                    .keys()
                    .filter(|path| !before.contains_key(*path))
                    .collect();
                let file = root.join(proposal_folder).join(format!("{id}.json"));
                assert!(added.contains(&&file), "{shown}: {added:?}");
                assert_eq!(
                    added.len(),
                    1 + proposal_folder.split('/').count(),
                    "{shown}"
                );
                assert!(
                    before
                        .iter()
                        .all(|(path, bytes)| after.get(path) == Some(bytes))
                );
            } else {
                assert!(failed(&answer), "{shown}");
                assert!(
                    matches!(entry.outcome, AuditOutcome::Failed { .. }),
                    "{shown}"
                );
                assert_eq!(entry.stored, None, "{shown}");
                assert_eq!(snapshot(&root), before, "{shown}");
            }
        }
    }
}

#[test]
fn the_same_proposal_twice_is_stored_once() {
    let (_folder, mut server) = server("store_twice");
    let root = server.project().root().to_owned();
    assert!(!failed(&parse(
        server.handle_message(initialize().as_bytes())
    )));
    let first = parse(server.handle_message(propose(1).as_bytes()));
    let after_first = snapshot(&root);
    let second = parse(server.handle_message(propose(2).as_bytes()));
    assert!(!failed(&first) && !failed(&second), "{first} {second}");
    assert_eq!(
        first["result"]["structuredContent"],
        second["result"]["structuredContent"]
    );
    assert_eq!(snapshot(&root), after_first);
    assert!(server.audit().iter().all(|entry| entry.stored.is_some()));
}

/// A failure at any step of an acceptance leaves either the whole change or nothing of it:
/// the project is as it was, the proposal is in its place, and nothing that was kept on the
/// way stays in the proposal folder. Where the proposal itself cannot go back, it is found
/// as an interrupted acceptance and goes back later.
#[test]
fn a_failure_at_any_step_of_an_acceptance_leaves_no_half_change() {
    let steps = [
        (None, None),
        (Some(Step::Take), Some("EL-MCP-405")),
        (Some(Step::Keep), Some("EL-IR-305")),
        (Some(Step::Conclude), Some("EL-MCP-405")),
        (Some(Step::PutBack), Some("the change failed")),
    ];
    for (index, (step, expected)) in steps.into_iter().enumerate() {
        let (_folder, mut server) = server(&format!("accept_step_{index}"));
        let root = server.project().root().to_owned();
        assert!(!failed(&parse(
            server.handle_message(initialize().as_bytes())
        )));
        let answer = parse(server.handle_message(propose(1).as_bytes()));
        let id = answer["result"]["structuredContent"]["proposal"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (project, settings) = (server.project(), server.settings());
        let shown = match read_proposal(project, settings, &id) {
            Ok(shown) => shown,
            Err(error) => panic!("{error}"),
        };
        let before = snapshot(&root);

        if let Some(step) = step {
            fault::fail_at(step);
        }
        let accepted = accept_proposal(project, settings, &id, shown.sha256(), |_, writes| {
            writes.write("target.json", b"changed")?;
            if step == Some(Step::PutBack) {
                return Err(Told("the change failed".to_owned()));
            }
            Ok(())
        });
        fault::clear();
        let shown_step = format!("{step:?}: {accepted:?}");
        let told = match &accepted {
            Ok(Acceptance::Applied(())) => None,
            Ok(Acceptance::Failed(failure)) => {
                assert_eq!(failure.files, Ok(()), "{shown_step}");
                let back = failure.proposal.is_ok();
                assert_eq!(back, step != Some(Step::PutBack), "{shown_step}");
                Some(failure.error.0.as_str())
            }
            Err(error) => Some(error.code()),
        };
        assert_eq!(told, expected, "{shown_step}");

        if step.is_none() {
            assert_eq!(
                fs::read(root.join("target.json")).ok(),
                Some(b"changed".to_vec())
            );
            let left = fs::read_dir(root.join("proposals")).map(Iterator::count);
            assert_eq!(left.ok(), Some(0), "nothing that was kept stays");
        } else if step == Some(Step::PutBack) {
            assert_eq!(
                fs::read(root.join("target.json")).ok(),
                Some(b"{}".to_vec())
            );
            let found = interrupted_acceptances(project, settings);
            let Ok([found]) = found.as_deref() else {
                panic!("{found:?}");
            };
            assert_eq!(found.id, id);
            assert_eq!(found.proposal.as_ref(), Ok(&shown));
            assert!(
                found
                    .files
                    .iter()
                    .all(|file| file.state == Ok(InterruptedState::AsBefore)),
                "{found:?}"
            );
            let undone = undo_interrupted(project, settings, &id, shown.sha256());
            assert!(
                undone
                    .as_ref()
                    .is_ok_and(|undone| undone.files.is_ok() && undone.proposal.is_ok()),
                "{undone:?}"
            );
            assert_eq!(snapshot(&root), before);
        } else {
            assert_eq!(snapshot(&root), before, "{shown_step}");
        }
        assert_eq!(interrupted_acceptances(project, settings), Ok(Vec::new()));
    }
}

/// Why the change of a proposal failed in these tests: in its own words or by a code.
#[derive(Debug, PartialEq)]
struct Told(String);

impl From<ProposalError> for Told {
    fn from(error: ProposalError) -> Self {
        Self(error.code().to_owned())
    }
}
