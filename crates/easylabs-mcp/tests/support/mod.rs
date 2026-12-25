//! A small stand-in for the commands of EasyLabs: three read commands, one propose command,
//! one execute command that must never be reached, and one read command that reveals
//! dataset samples. Also a project folder on disk and helpers to talk to a server.

#![allow(dead_code)]

use easylabs_api::{ArgumentKind, ArgumentSpec};
use easylabs_ir::{fingerprint, parse};
use easylabs_mcp::{
    CommandLevel, CommandRegistry, CommandSpec, Disclosure, Limits, ProposalDraft, ProposalListing,
    ProposalTarget, Server, ServerIdentity, SessionEnd, Settings, ToolError, ToolHandler,
    ToolOutcome, ToolRequest, list_proposals, recorded_proposals,
};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A gate a test opens once: whoever waits at it waits until then.
#[derive(Debug, Default)]
pub struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    /// Opens the gate for everyone who waits and will wait.
    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    /// Whether the gate is open.
    pub fn is_open(&self) -> bool {
        *self.open.lock().unwrap()
    }

    /// Waits until the gate is open.
    pub fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }
}

/// Text in the graph file; a report may carry node ids, the audit log may not.
pub const GRAPH_MARKER: &str = "node-marker-7f3a";
/// Text in a dataset row; no answer may carry it unless samples are released.
pub const RAW_ROW_MARKER: &str = "RAW-ROW-MARKER-91c2";
/// Text in `.env`; no answer may carry it.
pub const SECRET_MARKER: &str = "SECRET-TOKEN-MARKER-5d0e";
/// Text in a file outside the project; no answer may carry it.
pub const OUTSIDE_MARKER: &str = "OUTSIDE-MARKER-c7b1";

/// The time every test clock reports.
pub const TIME: &str = "2026-12-19T10:00:00Z";

/// The handlers of the stand-in commands.
pub enum Fixture {
    ReadGraph,
    ListRuns,
    ExplainBlock,
    ProposeRename,
    /// Proposes to split a graph in two: to change the graph and to make a new file.
    ProposeSplit,
    /// Counts how often it was reached; the count has to stay 0.
    RunTraining(Arc<AtomicUsize>),
    ShowSamples,
    /// A read command that does not return before the gate is open.
    WaitAtGate(Arc<Gate>),
    /// A command that panics, with [`SECRET_MARKER`] in what the panic says.
    Panics,
    /// A read command that declares no members of its report.
    Undeclared,
    /// A read command whose report holds a member it does not declare, named after the
    /// file it read.
    Leaky,
}

fn failed(message: &str) -> ToolError {
    ToolError::Failed {
        message: message.to_owned(),
    }
}

fn report(value: Value) -> Result<ToolOutcome, ToolError> {
    match value {
        Value::Object(map) => Ok(ToolOutcome::Report(map)),
        _ => Err(failed("not an object")),
    }
}

impl ToolHandler for Fixture {
    fn reveals(&self) -> &[Disclosure] {
        match self {
            Self::ShowSamples => &[Disclosure::DatasetSamples],
            _ => &[],
        }
    }

    fn report_members(&self) -> Option<&[&str]> {
        let members: &[&str] = match self {
            Self::ReadGraph => &["nodes", "node_ids", "sha256"],
            Self::ListRuns => &["count", "runs"],
            Self::ExplainBlock => &["block", "explanation", "detailed", "max_lines"],
            Self::ProposeRename | Self::ProposeSplit => &[],
            Self::RunTraining(_) => &["started"],
            Self::ShowSamples => &["sample"],
            Self::WaitAtGate(_) => &["waited"],
            Self::Panics => &[],
            Self::Undeclared => return None,
            Self::Leaky => &["count"],
        };
        Some(members)
    }

    fn call(&self, request: &ToolRequest<'_>) -> Result<ToolOutcome, ToolError> {
        let arguments = request.arguments;
        match self {
            Self::ReadGraph => {
                let path = arguments.path("graph").ok_or_else(|| failed("no graph"))?;
                let bytes = request.project.read(path.relative())?;
                let graph = parse(&bytes)?;
                let ids: Vec<Value> = graph["nodes"]
                    .as_array()
                    .map(|nodes| nodes.iter().map(|node| node["id"].clone()).collect())
                    .unwrap_or_default();
                report(json!({"nodes": ids.len(), "node_ids": ids, "sha256": fingerprint(&bytes)}))
            }
            Self::ListRuns => {
                let listing = request.project.list("runs")?;
                let runs: Vec<String> = listing
                    .entries
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect();
                report(json!({"count": runs.len(), "runs": runs}))
            }
            Self::ExplainBlock => {
                let block = arguments.text("block").ok_or_else(|| failed("no block"))?;
                if block != "dense" {
                    return Err(ToolError::NotFound {
                        what: format!("the block \"{block}\""),
                    });
                }
                let lines = arguments.count("max_lines").unwrap_or(1);
                report(json!({
                    "block": "dense",
                    "explanation": "Multiplies the input by a weight matrix and adds a bias.",
                    "detailed": arguments.switch("detailed"),
                    "max_lines": lines,
                }))
            }
            Self::ProposeRename => {
                let graph = arguments.path("graph").ok_or_else(|| failed("no graph"))?;
                let node = arguments.text("node").ok_or_else(|| failed("no node"))?;
                let new_name = arguments
                    .text("new_name")
                    .ok_or_else(|| failed("no name"))?;
                Ok(ToolOutcome::Proposal(ProposalDraft {
                    summary: format!("Rename the node {node} to {new_name}."),
                    targets: vec![ProposalTarget {
                        path: graph.relative().to_owned(),
                        expected_sha256: arguments.text("expected_sha256").map(str::to_owned),
                    }],
                    change: json!({"op": "rename_node", "node": node, "new_name": new_name}),
                }))
            }
            Self::ProposeSplit => {
                let target = |path: &str| ProposalTarget {
                    path: path.to_owned(),
                    expected_sha256: None,
                };
                Ok(ToolOutcome::Proposal(ProposalDraft {
                    summary: "Split the graph in two.".to_owned(),
                    targets: vec![target("graphs/main.json"), target("graphs/second.json")],
                    change: json!({"op": "split_graph"}),
                }))
            }
            Self::RunTraining(reached) => {
                reached.fetch_add(1, Ordering::SeqCst);
                report(json!({"started": true}))
            }
            Self::Panics => panic!("a fault of the command with {SECRET_MARKER}"),
            Self::Undeclared => report(json!({"count": 1})),
            Self::Leaky => {
                let bytes = request.project.read("graphs/main.json")?;
                let mut found = Map::new();
                found.insert("count".to_owned(), json!(1));
                found.insert(
                    format!("seen-{}", String::from_utf8_lossy(&bytes)),
                    json!(fingerprint(&bytes)),
                );
                Ok(ToolOutcome::Report(found))
            }
            Self::WaitAtGate(gate) => {
                gate.wait();
                report(json!({"waited": true}))
            }
            Self::ShowSamples => {
                let bytes = request.project.read("data/train.jsonl")?;
                let text = String::from_utf8_lossy(&bytes).into_owned();
                report(json!({"sample": text.lines().next().unwrap_or_default()}))
            }
        }
    }
}

fn argument(name: &str, kind: ArgumentKind, required: bool) -> ArgumentSpec {
    ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: format!("The {name}."),
    }
}

fn spec(id: &str, level: CommandLevel, title: &str, arguments: Vec<ArgumentSpec>) -> CommandSpec {
    CommandSpec {
        id: id.to_owned(),
        level,
        title: title.to_owned(),
        summary: format!("{title}."),
        arguments,
    }
}

/// The registry of the stand-in; `reached` counts calls of the execute command.
pub fn registry(reached: &Arc<AtomicUsize>) -> CommandRegistry<Fixture> {
    use ArgumentKind::{Count, Path, Switch, Text};
    let mut registry = CommandRegistry::new();
    let commands = [
        (
            spec(
                "read_graph",
                CommandLevel::Read,
                "Read graph",
                vec![argument("graph", Path, true)],
            ),
            Fixture::ReadGraph,
        ),
        (
            spec("list_runs", CommandLevel::Read, "List runs", Vec::new()),
            Fixture::ListRuns,
        ),
        (
            spec(
                "explain_block",
                CommandLevel::Read,
                "Explain block",
                vec![
                    argument("block", Text, true),
                    argument("detailed", Switch, false),
                    argument("max_lines", Count, false),
                ],
            ),
            Fixture::ExplainBlock,
        ),
        (
            spec(
                "propose_rename_node",
                CommandLevel::Propose,
                "Propose node rename",
                vec![
                    argument("graph", Path, true),
                    argument("node", Text, true),
                    argument("new_name", Text, true),
                    argument("expected_sha256", Text, false),
                ],
            ),
            Fixture::ProposeRename,
        ),
        (
            spec(
                "run_training",
                CommandLevel::Execute,
                "Run training",
                vec![argument("recipe", Path, true)],
            ),
            Fixture::RunTraining(Arc::clone(reached)),
        ),
    ];
    for (spec, handler) in commands {
        registry.register(spec, handler).unwrap();
    }
    registry
}

/// The registry of the stand-in plus the command that reveals dataset samples.
pub fn registry_with_samples(reached: &Arc<AtomicUsize>) -> CommandRegistry<Fixture> {
    let mut registry = registry(reached);
    registry
        .register(
            spec(
                "show_samples",
                CommandLevel::Read,
                "Show samples",
                Vec::new(),
            ),
            Fixture::ShowSamples,
        )
        .unwrap();
    registry
}

/// The registry of the stand-in plus a read command `wait_at_gate` that does not return
/// before `gate` is open.
pub fn registry_with_gate(
    reached: &Arc<AtomicUsize>,
    gate: &Arc<Gate>,
) -> CommandRegistry<Fixture> {
    let mut registry = registry(reached);
    registry
        .register(
            spec(
                "wait_at_gate",
                CommandLevel::Read,
                "Wait at gate",
                Vec::new(),
            ),
            Fixture::WaitAtGate(Arc::clone(gate)),
        )
        .unwrap();
    registry
}

/// The registry of the stand-in plus the command `propose_split`, which refers to
/// `graphs/main.json` and to `graphs/second.json`, which does not exist yet.
pub fn registry_with_split(reached: &Arc<AtomicUsize>) -> CommandRegistry<Fixture> {
    let mut registry = registry(reached);
    registry
        .register(
            spec(
                "propose_split",
                CommandLevel::Propose,
                "Propose split",
                Vec::new(),
            ),
            Fixture::ProposeSplit,
        )
        .unwrap();
    registry
}

/// The registry of the stand-in plus the commands `read_panics` and `propose_panics` of the
/// levels read and propose, which panic when they are called.
pub fn registry_with_panics(reached: &Arc<AtomicUsize>) -> CommandRegistry<Fixture> {
    let mut registry = registry(reached);
    for (id, level) in [
        ("read_panics", CommandLevel::Read),
        ("propose_panics", CommandLevel::Propose),
    ] {
        registry
            .register(spec(id, level, "Panic", Vec::new()), Fixture::Panics)
            .unwrap();
    }
    registry
}

/// The registry of the stand-in plus the read commands `count_undeclared`, which declares no
/// members of its report, and `count_leaky`, whose report holds a member it does not declare.
pub fn registry_with_undeclared(reached: &Arc<AtomicUsize>) -> CommandRegistry<Fixture> {
    let mut registry = registry(reached);
    for (id, handler) in [
        ("count_undeclared", Fixture::Undeclared),
        ("count_leaky", Fixture::Leaky),
    ] {
        registry
            .register(spec(id, CommandLevel::Read, "Count", Vec::new()), handler)
            .unwrap();
    }
    registry
}

/// Limits large enough for every test that does not test a limit.
pub fn limits() -> Limits {
    Limits {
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
    }
}

/// Settings with nothing released; the folder `data` holds dataset samples.
pub fn settings() -> Settings {
    Settings {
        identity: ServerIdentity {
            name: "easylabs-test".to_owned(),
            version: "0.0.0-test".to_owned(),
            title: Some("EasyLabs test".to_owned()),
        },
        limits: limits(),
        released: BTreeSet::new(),
        areas: BTreeMap::from([("data".to_owned(), Disclosure::DatasetSamples)]),
        proposal_folder: "proposals".to_owned(),
        instructions: Some("Read and propose; a person accepts.".to_owned()),
    }
}

/// A fresh folder for the test `name`, holding `project/` and a file outside of it.
/// Returns the project folder.
pub fn project(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("easylabs-mcp")
        .join(name);
    if base.exists() {
        fs::remove_dir_all(&base).unwrap();
    }
    let root = base.join("project");
    for folder in ["graphs", "runs/r1", "runs/r2", "data"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let graph = json!({"nodes": [{"id": "input"}, {"id": "dense"}, {"id": GRAPH_MARKER}]});
    fs::write(root.join("graphs/main.json"), graph.to_string()).unwrap();
    fs::write(root.join("runs/r1/summary.json"), r#"{"loss":0.5}"#).unwrap();
    fs::write(root.join("runs/r2/summary.json"), r#"{"loss":0.4}"#).unwrap();
    fs::write(
        root.join("data/train.jsonl"),
        format!("{{\"text\":\"{RAW_ROW_MARKER}\"}}\n"),
    )
    .unwrap();
    fs::write(root.join(".env"), format!("API_KEY={SECRET_MARKER}\n")).unwrap();
    fs::write(base.join("outside.txt"), OUTSIDE_MARKER).unwrap();
    root
}

/// A server for the stand-in over the project folder of the test `name`.
pub fn server(name: &str, reached: &Arc<AtomicUsize>) -> (Server<Fixture>, PathBuf) {
    server_with(name, registry(reached), settings())
}

/// A server with the given registry and settings over the project of the test `name`.
pub fn server_with(
    name: &str,
    registry: CommandRegistry<Fixture>,
    settings: Settings,
) -> (Server<Fixture>, PathBuf) {
    let root = project(name);
    let server = Server::new(registry, &root, settings, Box::new(|| TIME.to_owned())).unwrap();
    (server, root)
}

/// Every file below `root` with its bytes, except those in the proposal folder.
pub fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, folder: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if relative == "proposals" || relative.starts_with("proposals/") {
                continue;
            }
            if path.is_dir() {
                files.insert(format!("{relative}/"), Vec::new());
                walk(root, &path, files);
            } else {
                files.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

/// The `initialize` request with the id 0 and the given version.
pub fn initialize(version: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": version,
            "capabilities": {},
            "clientInfo": {"name": "test-client", "version": "1.0"},
        },
    })
    .to_string()
}

/// A request.
pub fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// A `tools/call` request.
pub fn call(id: u64, name: &str, arguments: Value) -> String {
    request(
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

/// Sends `line` and parses the answer, if any.
pub fn send(server: &mut Server<Fixture>, line: &str) -> Option<Value> {
    send_bytes(server, line.as_bytes())
}

/// Sends raw bytes and parses the answer, if any.
pub fn send_bytes(server: &mut Server<Fixture>, line: &[u8]) -> Option<Value> {
    server
        .handle_message(line)
        .map(|bytes| serde_json::from_slice(&bytes).expect("every answer is JSON"))
}

/// One page of the proposals in the folder of `server`, with the audit log of its session
/// as what the program knows.
pub fn listed(server: &Server<Fixture>, after: Option<&str>) -> ProposalListing {
    let recorded = recorded_proposals(server.audit());
    list_proposals(server.project(), server.settings(), &recorded, after).unwrap()
}

/// Initializes the session.
pub fn start(server: &mut Server<Fixture>) {
    let answer = send(server, &initialize("2025-11-25")).expect("initialize is answered");
    assert!(answer.get("result").is_some(), "{answer}");
    let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(send(server, &notification.to_string()), None);
}

/// Runs a whole session over `input` and returns the parsed answer lines.
pub fn session(server: &mut Server<Fixture>, input: &[u8]) -> (Vec<Value>, SessionEnd) {
    let mut output = Vec::new();
    let end = server
        .serve(input, &mut output)
        .expect("buffers do not fail");
    let text = String::from_utf8(output).expect("the output is UTF-8");
    assert!(
        text.is_empty() || text.ends_with('\n'),
        "every answer ends with a line break"
    );
    let answers = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("every answer line is JSON"))
        .collect();
    (answers, end)
}

/// The JSON-RPC error code and the crate code of an error answer.
pub fn error_codes(answer: &Value) -> (i64, String) {
    let error = &answer["error"];
    assert!(error.is_object(), "not an error: {answer}");
    (
        error["code"].as_i64().unwrap(),
        error["data"]["code"].as_str().unwrap().to_owned(),
    )
}

/// The crate code of a failed tool call (`isError`).
pub fn tool_error_code(answer: &Value) -> String {
    let result = &answer["result"];
    assert_eq!(
        result["isError"],
        json!(true),
        "not a failed tool call: {answer}"
    );
    result["structuredContent"]["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What the answer to a successful tool call holds of the project: the report of a command,
/// or what a command wrote into a proposal.
pub fn project_data(answer: &Value) -> &Map<String, Value> {
    tool_result(answer)[easylabs_mcp::PROJECT_DATA]
        .as_object()
        .unwrap()
}

/// The structured result of a successful tool call: the words of the server, and what the
/// answer holds of the project under a member of its own.
pub fn tool_result(answer: &Value) -> &Map<String, Value> {
    let result = &answer["result"];
    assert_eq!(
        result["isError"],
        json!(false),
        "the tool call failed: {answer}"
    );
    result["structuredContent"].as_object().unwrap()
}
