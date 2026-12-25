//! An agent that proposes a change over the server of the core, for the tests of every crate
//! that decides on one.

#![allow(dead_code)]

use easylabs_core::{AgentTimes, Core};
use easylabs_ir::fingerprint;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

/// Lets an agent that calls itself `client` propose `content` for the graph file or the recipe
/// file `file` of the project in `folder`, which has to be open to agents. The agent has read
/// the file as it is now. Returns the id of the proposal.
pub fn propose(core: &Core, folder: &Path, client: &str, file: &str, content: &str) -> String {
    let kind = if file.starts_with("graphs/") {
        "graph"
    } else {
        "recipe"
    };
    let mut arguments = json!({
        kind: file,
        "content": content,
        "summary": format!("{client} wants another {kind}."),
    });
    if let Ok(bytes) = fs::read(folder.join(file)) {
        arguments["expected_sha256"] = json!(fingerprint(&bytes));
    }
    let answer = ask(core, folder, client, &format!("propose_{kind}"), arguments);
    answer["result"]["structuredContent"]["proposal"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"))
        .to_owned()
}

/// Lets an agent that calls itself `client` use `tool` once on the project in `folder`, which
/// has to be open to agents. Returns the whole answer.
pub fn ask(core: &Core, folder: &Path, client: &str, tool: &str, arguments: Value) -> Value {
    let greeting = json!({
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": client, "version": "1.0"},
    });
    let call = json!({"name": tool, "arguments": arguments});
    let mut input = String::new();
    for (id, method, params) in [(1, "initialize", greeting), (2, "tools/call", call)] {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        input.push_str(&format!("{request}\n"));
    }
    let patience = Duration::from_secs(120);
    let times = AgentTimes {
        waiting: patience,
        handling: patience,
        writing: patience,
    };
    let mut output = Vec::new();
    core.serve_agent(folder, input.as_bytes(), &mut output, times, |error| {
        panic!("{error}")
    })
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    serde_json::from_str(output.lines().nth(1).unwrap()).unwrap()
}
