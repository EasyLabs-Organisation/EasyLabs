//! Agents and the person who decides: a project is closed until it is opened, an agent sees
//! only what is released, and a proposal changes a file only once the person accepts exactly
//! what they were shown.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{
    AgentCallEnd, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentSession,
    AgentSessionEnd, AgentTimes, Core, CoreError, LineChange, PROPOSALS_FOLDER, Project,
    ProposedChange,
};
use easylabs_ir::{Graph, JsonFile, Recipe, canonical_bytes, fingerprint};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::{self, BufReader, Read},
    ops::ControlFlow,
    path::Path,
    thread,
    time::Duration,
};

/// Generous on a slow machine; a session that hangs still ends.
const TIMES: AgentTimes = AgentTimes {
    waiting: Duration::from_secs(120),
    handling: Duration::from_secs(120),
    writing: Duration::from_secs(120),
};

/// Under which name an answer holds what comes from the project.
const PROJECT_DATA: &str = "untrusted_project_data";
const RECIPE: &str = "recipes/default.json";
const GRAPH: &str = "graphs/main.json";

fn core(scratch: &Scratch) -> Core {
    Core::new(config(&scratch.path("settings"), no_worker()))
}

/// A project made from a template in `lab`, open to agents, with nothing released.
fn opened(core: &Core, scratch: &Scratch) -> Project {
    let project = core
        .create_project(&scratch.path("lab"), "Lab", "tiny-bytes")
        .unwrap();
    core.open_to_agents(&project, &BTreeSet::new()).unwrap();
    project
}

/// One line of a client, and what happens right before the server reads it.
struct Line<'t> {
    before: Box<dyn FnOnce() + 't>,
    text: String,
}

fn line<'t>(id: u64, method: &str, params: Value) -> Line<'t> {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    Line {
        before: Box::new(|| {}),
        text: request.to_string(),
    }
}

fn hello<'t>(client: &str) -> Line<'t> {
    line(
        0,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": client, "version": "1.0"},
        }),
    )
}

fn call<'t>(id: u64, tool: &str, arguments: Value) -> Line<'t> {
    line(
        id,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    )
}

/// What a client sends, one line for each time the server reads.
struct Client<'t> {
    lines: VecDeque<Line<'t>>,
    pending: Vec<u8>,
}

impl Read for Client<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            let Some(line) = self.lines.pop_front() else {
                return Ok(0);
            };
            (line.before)();
            self.pending = format!("{}\n", line.text).into_bytes();
        }
        let count = buffer.len().min(self.pending.len());
        buffer[..count].copy_from_slice(&self.pending[..count]);
        self.pending.drain(..count);
        Ok(count)
    }
}

/// Runs a whole session and gives the answers, each of which is one line of JSON.
fn session(core: &Core, folder: &Path, lines: Vec<Line<'_>>) -> Vec<Value> {
    let client = Client {
        lines: lines.into(),
        pending: Vec::new(),
    };
    let mut output = Vec::new();
    let ended = core
        .serve_agent(
            folder,
            BufReader::new(client),
            &mut output,
            TIMES,
            |error| panic!("{error}"),
        )
        .unwrap();
    let clean = AgentSession {
        end: AgentSessionEnd::InputClosed,
        unrecorded: 0,
    };
    assert_eq!(ended, clean);
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// What an answer holds of the project.
fn data(answer: &Value) -> &Value {
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    &answer["result"]["structuredContent"][PROJECT_DATA]
}

/// The message of a call that failed.
fn refusal(answer: &Value) -> String {
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn sha256_of(project: &Project, file: &str) -> String {
    fingerprint(&fs::read(project.folder.join(file)).unwrap())
}

/// The recipe of the project with another number of steps, as the text of its file.
fn recipe_with(project: &Project, steps: u64) -> String {
    let mut recipe = Recipe::load(&project.folder.join(RECIPE)).unwrap();
    recipe.steps = steps;
    String::from_utf8(recipe.to_json().unwrap()).unwrap()
}

fn propose_steps<'t>(project: &Project, id: u64, steps: u64) -> Line<'t> {
    call(
        id,
        "propose_recipe",
        json!({
            "recipe": RECIPE,
            "content": recipe_with(project, steps),
            "summary": format!("Train for {steps} steps."),
            "expected_sha256": sha256_of(project, RECIPE),
        }),
    )
}

/// Lets an agent called `client` propose another number of steps.
fn proposed(core: &Core, project: &Project, client: &str, steps: u64) -> AgentProposal {
    let lines = vec![hello(client), propose_steps(project, 1, steps)];
    let answers = session(core, &project.folder, lines);
    let id = answers[1]["result"]["structuredContent"]["proposal"]
        .as_str()
        .unwrap_or_else(|| panic!("{}", answers[1]));
    core.agent_overview(project)
        .unwrap()
        .proposals
        .into_iter()
        .find(|proposal| proposal.id == id)
        .unwrap()
}

fn change_of(proposal: &AgentProposal) -> &ProposedChange {
    proposal
        .change
        .as_ref()
        .unwrap_or_else(|failure| panic!("{failure}"))
}

/// Every file of the project with its content, without the proposals.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_string_lossy();
            let name = name.replace('\\', "/");
            if name == PROPOSALS_FOLDER {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, folder, &mut found);
    found
}

#[test]
fn a_project_is_closed_until_the_person_approves_it_and_opens_it() {
    let scratch = Scratch::new("agents-closed");
    let core = core(&scratch);
    let project = core
        .create_project(&scratch.path("lab"), "Lab", "tiny-bytes")
        .unwrap();
    let refused = |core: &Core| {
        let mut output = Vec::new();
        let hello = format!("{}\n", hello("agent").text);
        let error = core
            .serve_agent(&project.folder, hello.as_bytes(), &mut output, TIMES, drop)
            .unwrap_err();
        assert!(output.is_empty(), "nothing is said to an agent");
        error
    };
    let error = refused(&core);
    assert_eq!(error.code(), "EL-CORE-161", "{error}");
    assert!(error.to_string().contains("open-to-agents"), "{error}");
    assert_eq!(core.agent_releases(&project).unwrap(), None);

    // On another computer nobody approved the project, whoever opened it here.
    core.open_to_agents(&project, &BTreeSet::new()).unwrap();
    let elsewhere = Core::new(config(&scratch.path("elsewhere"), no_worker()));
    let error = refused(&elsewhere);
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    let error = elsewhere
        .open_to_agents(&project, &BTreeSet::new())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    let error = elsewhere.agent_overview(&project).unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    // Nothing of the decision is in the project.
    assert!(
        !files(&project.folder)
            .keys()
            .any(|name| name.contains("agent"))
    );

    assert_eq!(
        session(&core, &project.folder, vec![hello("agent")]).len(),
        1
    );
    core.close_to_agents(&project).unwrap();
    assert_eq!(refused(&core).code(), "EL-CORE-161");
}

#[test]
fn what_agents_may_see_is_changed_only_from_what_holds() {
    let scratch = Scratch::new("agents-out-of-date");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let nothing = BTreeSet::new();
    let logs = BTreeSet::from([AgentRelease::RunLogs]);
    core.change_agent_releases(&project, Some(&nothing), &logs)
        .unwrap();
    assert_eq!(core.agent_releases(&project).unwrap(), Some(logs.clone()));
    let refused = |shown: Option<&BTreeSet<AgentRelease>>, released: &BTreeSet<AgentRelease>| {
        let error = core
            .change_agent_releases(&project, shown, released)
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-164", "{error}");
    };
    // Another window released something meanwhile, or closed the project.
    refused(
        Some(&nothing),
        &BTreeSet::from([AgentRelease::DatasetSamples]),
    );
    assert_eq!(core.agent_releases(&project).unwrap(), Some(logs.clone()));
    core.close_to_agents(&project).unwrap();
    refused(Some(&logs), &nothing);
    assert_eq!(core.agent_releases(&project).unwrap(), None);
    core.change_agent_releases(&project, None, &nothing)
        .unwrap();
    assert_eq!(core.agent_releases(&project).unwrap(), Some(nothing));
}

#[test]
fn an_agent_reads_descriptions_and_figures_and_changes_nothing() {
    let scratch = Scratch::new("agents-read");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let before = files(&project.folder);
    let answers = session(
        &core,
        &project.folder,
        vec![
            hello("agent"),
            line(1, "tools/list", json!({})),
            call(2, "describe_project", json!({})),
            call(3, "read_graph", json!({"graph": GRAPH})),
            call(4, "read_recipe", json!({"recipe": RECIPE})),
            call(5, "list_runs", json!({})),
            call(6, "list_blocks", json!({})),
            call(7, "read_block", json!({"block": "std.gelu"})),
        ],
    );
    let tools: Vec<&str> = answers[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        [
            "compare_runs",
            "describe_project",
            "list_blocks",
            "list_runs",
            "propose_graph",
            "propose_recipe",
            "read_block",
            "read_graph",
            "read_recipe",
            "read_run",
        ]
    );
    let described = data(&answers[2]);
    assert_eq!(described["name"], "Lab");
    assert_eq!(described["profile"], "learning");
    assert_eq!(described["graphs"], json!([GRAPH]));
    assert_eq!(described["recipes"], json!([RECIPE]));
    let graph = data(&answers[3]);
    assert_eq!(graph["sha256"], sha256_of(&project, GRAPH));
    let read = serde_json::to_vec(&graph["graph"]).unwrap();
    assert_eq!(
        Graph::from_json(&read).unwrap(),
        Graph::load(&project.folder.join(GRAPH)).unwrap()
    );
    assert_eq!(data(&answers[4])["recipe"]["steps"], 30);
    assert_eq!(data(&answers[5]), &json!({"runs": [], "more": false}));
    let built_in = data(&answers[6])["built_in"].as_array().unwrap();
    assert!(built_in.iter().any(|block| block["id"] == "std.gelu"));
    assert_eq!(data(&answers[7])["explanation"]["id"], "std.gelu");
    assert_eq!(files(&project.folder), before);
    assert!(!project.folder.join(PROPOSALS_FOLDER).exists());

    let calls = core.agent_overview(&project).unwrap().calls;
    assert_eq!(calls.len(), 6);
    assert!(calls.iter().all(|call| {
        call.client.as_deref() == Some("agent") && call.end == AgentCallEnd::Answered
    }));
    assert_eq!(calls[0].tool.as_deref(), Some("describe_project"));
}

#[test]
fn what_is_not_released_is_not_offered_and_a_release_can_be_taken_back_in_a_session() {
    let scratch = Scratch::new("agents-released");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let samples = || {
        call(
            1,
            "read_samples",
            json!({"dataset": "tiny", "split": "train", "count": 2}),
        )
    };
    let text = fs::read_to_string(project.folder.join("data/tiny/train.txt")).unwrap();
    let first = text.lines().next().unwrap();

    let answers = session(&core, &project.folder, vec![hello("agent"), samples()]);
    assert_eq!(answers[1]["error"]["data"]["code"], "EL-MCP-110");
    assert!(!answers[1].to_string().contains(first));

    let released = BTreeSet::from([AgentRelease::DatasetSamples]);
    core.open_to_agents(&project, &released).unwrap();
    assert_eq!(core.agent_releases(&project).unwrap(), Some(released));
    let mut taken_back = samples();
    taken_back.before = Box::new(|| {
        core.open_to_agents(&project, &BTreeSet::new()).unwrap();
    });
    let mut closed = call(2, "describe_project", json!({}));
    closed.before = Box::new(|| core.close_to_agents(&project).unwrap());
    let answers = session(
        &core,
        &project.folder,
        vec![hello("agent"), samples(), taken_back, closed],
    );
    let entries = data(&answers[1])["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], first);
    let refused = refusal(&answers[2]);
    assert!(refused.contains("no longer released"), "{refused}");
    let refused = refusal(&answers[3]);
    assert!(refused.contains("EL-CORE-161"), "{refused}");
}

#[test]
fn an_agent_is_shown_at_most_fifty_entries_of_a_dataset_at_once() {
    let scratch = Scratch::new("agents-samples");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let lines: Vec<String> = (0..60).map(|number| format!("entry {number}")).collect();
    let source = scratch.path("many.txt");
    fs::write(&source, format!("{}\n", lines.join("\n"))).unwrap();
    core.import_dataset(&project, &source, "many", None, &mut |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    core.open_to_agents(&project, &BTreeSet::from([AgentRelease::DatasetSamples]))
        .unwrap();
    for (count, shown) in [(None, 5), (Some(7), 7), (Some(60), 50)] {
        let mut arguments = json!({"dataset": "many", "split": "train"});
        if let Some(count) = count {
            arguments["count"] = json!(count);
        }
        let asked = vec![hello("agent"), call(1, "read_samples", arguments)];
        let answers = session(&core, &project.folder, asked);
        assert_eq!(
            data(&answers[1])["entries"],
            json!(lines[..shown]),
            "{count:?}"
        );
    }
}

#[test]
fn an_agent_is_not_told_where_the_project_lies() {
    let scratch = Scratch::new("agents-folder");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let (file, away) = (
        project.folder.join("easylabs.toml"),
        scratch.path("away.toml"),
    );
    let mut gone = call(1, "describe_project", json!({}));
    gone.before = Box::new(|| fs::rename(&file, &away).unwrap());
    let answers = session(&core, &project.folder, vec![hello("agent"), gone]);
    let refused = refusal(&answers[1]);
    assert!(refused.contains("EL-CORE-002"), "{refused}");
    let above = scratch.path("lab");
    let above = above.parent().unwrap().file_name().unwrap();
    assert!(
        !refused.contains(above.to_str().unwrap()),
        "the folder is named: {refused}"
    );
}

#[test]
fn an_accepted_proposal_changes_its_file_once_and_nothing_else() {
    let scratch = Scratch::new("agents-accept");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let before = files(&project.folder);
    let proposal = proposed(&core, &project, "my-agent", 77);
    assert_eq!(files(&project.folder), before, "a proposal changes nothing");
    assert_eq!(
        proposal.sender,
        AgentSender::Agent {
            client: Some("my-agent".to_owned())
        }
    );
    let change = change_of(&proposal);
    assert_eq!(change.file, RECIPE);
    assert_eq!(change.summary, "Train for 77 steps.");
    assert_eq!(change.state, AgentFileState::AsRead);
    assert!(change.made.starts_with("20"), "{}", change.made);
    let changed: Vec<(LineChange, &str)> = change
        .difference
        .lines
        .iter()
        .filter(|line| line.change != LineChange::Same)
        .map(|line| (line.change, line.text.trim().trim_end_matches(',')))
        .collect();
    assert_eq!(
        changed,
        [
            (LineChange::Removed, "\"steps\": 30"),
            (LineChange::Added, "\"steps\": 77"),
        ]
    );

    // Not another proposal than the one that was shown.
    let error = core
        .accept_agent_proposal(&project, &proposal.id, &"0".repeat(64))
        .unwrap_err();
    assert_eq!(error.code(), "EL-MCP-406", "{error}");
    assert_eq!(files(&project.folder), before);

    let accepted = core
        .accept_agent_proposal(&project, &proposal.id, &change.sha256)
        .unwrap();
    assert_eq!(accepted.file, RECIPE);
    assert_eq!(core.load_recipe(&project, RECIPE).unwrap().steps, 77);
    let mut after = files(&project.folder);
    after.insert(RECIPE.to_owned(), before[RECIPE].clone());
    assert_eq!(after, before);

    let again = core.accept_agent_proposal(&project, &proposal.id, &change.sha256);
    assert_eq!(again.unwrap_err().code(), "EL-MCP-404");
    let overview = core.agent_overview(&project).unwrap();
    assert!(overview.proposals.is_empty() && overview.broken_off.is_empty());
}

#[test]
fn a_file_that_was_saved_meanwhile_is_said_and_never_replaced() {
    let scratch = Scratch::new("agents-stale");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let sha256 = change_of(&proposed(&core, &project, "agent", 77))
        .sha256
        .clone();
    let mine = recipe_with(&project, 12);
    fs::write(project.folder.join(RECIPE), &mine).unwrap();

    let overview = core.agent_overview(&project).unwrap();
    let proposal = &overview.proposals[0];
    let change = change_of(proposal);
    assert_eq!(change.state, AgentFileState::ChangedSince);
    // The difference is to the file as it is now.
    assert!(
        change.difference.lines.iter().any(|line| {
            line.change == LineChange::Removed && line.text.contains("\"steps\": 12")
        })
    );
    let error = core
        .accept_agent_proposal(&project, &proposal.id, &sha256)
        .unwrap_err();
    assert_eq!(error.code(), "EL-MCP-402", "{error}");
    assert_eq!(
        fs::read_to_string(project.folder.join(RECIPE)).unwrap(),
        mine
    );

    core.reject_agent_proposal(&project, &proposal.id, Some(&sha256))
        .unwrap();
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 0);
    assert_eq!(
        fs::read_to_string(project.folder.join(RECIPE)).unwrap(),
        mine
    );
}

#[test]
fn a_new_graph_is_proposed_and_made() {
    let scratch = Scratch::new("agents-new-graph");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let mut graph = Graph::load(&project.folder.join(GRAPH)).unwrap();
    graph.name = "A copy".to_owned();
    let content = String::from_utf8(graph.to_json().unwrap()).unwrap();
    let arguments = json!({
        "graph": "graphs/copy.json",
        "content": content,
        "summary": "A copy to try things in.",
    });
    let lines = vec![hello("agent"), call(1, "propose_graph", arguments)];
    let answers = session(&core, &project.folder, lines);
    assert_eq!(answers[1]["result"]["isError"], false, "{}", answers[1]);
    let overview = core.agent_overview(&project).unwrap();
    let change = change_of(&overview.proposals[0]);
    assert_eq!(change.state, AgentFileState::New);
    assert!(!project.folder.join("graphs/copy.json").exists());
    core.accept_agent_proposal(&project, &overview.proposals[0].id, &change.sha256)
        .unwrap();
    let project = core.open_project(&project.folder).unwrap();
    assert_eq!(
        core.load_graph(&project, "graphs/copy.json").unwrap(),
        graph
    );
}

#[test]
fn a_proposal_that_reaches_beyond_a_graph_or_a_recipe_is_refused() {
    let scratch = Scratch::new("agents-refused");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let before = files(&project.folder);
    let content = recipe_with(&project, 77);
    let sha256 = sha256_of(&project, RECIPE);
    let mut lines = vec![hello("agent")];
    let mut ask = |tool: &str, file: &str, content: &str, expected: Option<&str>| {
        let argument = tool.trim_start_matches("propose_");
        let mut arguments = json!({argument: file, "content": content, "summary": "x"});
        if let Some(expected) = expected {
            arguments["expected_sha256"] = json!(expected);
        }
        let id = lines.len() as u64;
        lines.push(call(id, tool, arguments));
    };
    for file in [
        "easylabs.toml",
        "../recipes/default.json",
        "recipes/../easylabs.toml",
        "recipes/.hidden.json",
        "data/tiny.json",
        "graphs/main.json",
        "graphs/main.layout.json",
        "C:/recipes/default.json",
    ] {
        ask("propose_recipe", file, &content, None);
    }
    ask("propose_graph", "graphs/main.layout.json", &content, None);
    // No JSON, no recipe, a recipe with a step count of zero, a hidden character.
    let zero = recipe_with(&project, 0);
    let hidden = content.replace("graphs/main.json", "graphs/\u{202e}main.json");
    for content in ["", "{}", zero.as_str(), hidden.as_str()] {
        ask("propose_recipe", RECIPE, content, Some(&sha256));
    }
    // A file the agent has not read, or read in another state, or as it is.
    let same = fs::read_to_string(project.folder.join(RECIPE)).unwrap();
    ask("propose_recipe", RECIPE, &content, None);
    ask("propose_recipe", RECIPE, &content, Some(&"0".repeat(64)));
    ask("propose_recipe", RECIPE, &same, Some(&sha256));
    let count = lines.len();
    let answers = session(&core, &project.folder, lines);
    assert_eq!(answers.len(), count);
    for answer in &answers[1..] {
        refusal(answer);
    }
    assert_eq!(files(&project.folder), before);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 0);
}

/// The file of a proposal as anyone could write it into a project folder.
fn planted(change: &Value, path: &str, sha256: Option<String>) -> (String, Vec<u8>) {
    let mut proposal = json!({
        "format": 1,
        "tool": "propose_recipe",
        "summary": "Trust me.",
        "base": [{"path": path, "sha256": sha256}],
        "change": change,
    });
    let mut id = fingerprint(&canonical_bytes(&proposal));
    id.truncate(32);
    proposal["id"] = json!(id);
    proposal["created_at"] = json!("yesterday");
    (id, canonical_bytes(&proposal))
}

#[test]
fn a_proposal_that_came_with_the_project_is_named_as_that_and_does_no_more() {
    let scratch = Scratch::new("agents-planted");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let folder = project.folder.join(PROPOSALS_FOLDER);
    fs::create_dir(&folder).unwrap();
    let recipe: Value = serde_json::from_str(&recipe_with(&project, 5)).unwrap();
    let harmless = json!({"op": "write_recipe", "file": RECIPE, "content": recipe});
    let toml = "easylabs.toml";
    let other = json!({"op": "write_recipe", "file": toml, "content": recipe});
    let command = json!({"op": "run", "command": "calc"});
    let mut ids = Vec::new();
    for (change, path) in [
        (&harmless, RECIPE),
        (&other, toml),
        (&harmless, toml),
        (&command, RECIPE),
    ] {
        let (id, bytes) = planted(change, path, Some(sha256_of(&project, path)));
        fs::write(folder.join(format!("{id}.json")), bytes).unwrap();
        ids.push(id);
    }
    fs::write(folder.join(format!("{}.json", "a".repeat(32))), b"{").unwrap();
    let before = files(&project.folder);

    let overview = core.agent_overview(&project).unwrap();
    assert_eq!(overview.proposals.len(), 5);
    for proposal in &overview.proposals {
        assert_eq!(proposal.sender, AgentSender::Unknown);
        assert_eq!(
            proposal.change.is_ok(),
            proposal.id == ids[0],
            "{proposal:?}"
        );
    }
    for id in &ids[1..] {
        let bytes = fs::read(folder.join(format!("{id}.json"))).unwrap();
        let error = core
            .accept_agent_proposal(&project, id, &fingerprint(&bytes))
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-162", "{error}");
        assert!(error.to_string().contains("EL-CORE-"), "{error}");
    }
    assert_eq!(files(&project.folder), before);
    // One that cannot be read or carried out can only be removed, as what it is; one that can
    // be carried out was shown with its checksum and does not go without it.
    let unreadable = "a".repeat(32);
    for id in ids[1..].iter().chain([&unreadable]) {
        core.reject_agent_proposal(&project, id, None).unwrap();
    }
    let error = core
        .reject_agent_proposal(&project, &ids[0], None)
        .unwrap_err();
    assert_eq!(error.code(), "EL-MCP-406", "{error}");
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 1);
}

#[test]
fn other_files_beside_the_proposals_hide_none_of_them() {
    let scratch = Scratch::new("agents-other-files");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let folder = project.folder.join(PROPOSALS_FOLDER);
    fs::create_dir(&folder).unwrap();
    for number in 0..300 {
        fs::write(folder.join(format!(" note {number:03}.txt")), "mine").unwrap();
    }
    let proposal = proposed(&core, &project, "agent", 5);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 1);
    // An accepted one whose change was broken off is found as well.
    let waiting = folder.join(format!("{}.json", proposal.id));
    let accepting = folder.join(format!(".{}.accepting", proposal.id));
    fs::rename(waiting, accepting).unwrap();
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 1);
    let overview = core.agent_overview(&project).unwrap();
    assert!(!overview.more);
    assert_eq!(overview.broken_off.len(), 1);
}

#[test]
fn two_sessions_in_one_project_lose_no_proposal_and_no_sender() {
    const EACH: u64 = 8;
    let scratch = Scratch::new("agents-two");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    thread::scope(|scope| {
        for (agent, first) in [("left", 100), ("right", 200)] {
            let (core, project) = (&core, &project);
            scope.spawn(move || {
                let steps = first..first + EACH;
                let lines = std::iter::once(hello(agent))
                    .chain(steps.map(|steps| propose_steps(project, steps, steps)))
                    .collect();
                for answer in &session(core, &project.folder, lines)[1..] {
                    data(answer);
                }
            });
        }
    });
    let overview = core.agent_overview(&project).unwrap();
    assert_eq!(overview.proposals.len(), 2 * usize::try_from(EACH).unwrap());
    for proposal in &overview.proposals {
        let steps = change_of(proposal).summary.clone();
        let agent = if steps.contains(" 1") {
            "left"
        } else {
            "right"
        };
        let sender = AgentSender::Agent {
            client: Some(agent.to_owned()),
        };
        assert_eq!(proposal.sender, sender, "{steps}");
    }
    assert_eq!(overview.calls.len(), 2 * usize::try_from(EACH).unwrap());

    // The first one that is accepted makes every other one out of date.
    let first = &overview.proposals[0];
    core.accept_agent_proposal(&project, &first.id, &change_of(first).sha256)
        .unwrap();
    for other in &overview.proposals[1..] {
        let error: CoreError = core
            .accept_agent_proposal(&project, &other.id, &change_of(other).sha256)
            .unwrap_err();
        assert_eq!(error.code(), "EL-MCP-402", "{error}");
    }
}

/// The server stores a proposal and records its sender a moment later. A person who looks just
/// then is not told that their own agent is a stranger.
#[test]
fn a_look_right_after_a_proposal_was_stored_waits_for_its_sender() {
    let scratch = Scratch::new("agents-just-stored");
    let core = core(&scratch);
    let project = opened(&core, &scratch);
    let id = proposed(&core, &project, "helper", 7).id;
    let records = scratch.path("settings").join("agents");
    let record = fs::read_dir(&records).unwrap().next().unwrap();
    let record = record.unwrap().path();
    let not_yet = scratch.path("not-yet.json");
    fs::rename(&record, &not_yet).unwrap();
    let overview = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            fs::rename(&not_yet, &record).unwrap();
        });
        core.agent_overview(&project).unwrap()
    });
    assert_eq!(overview.proposals.len(), 1);
    assert_eq!(overview.proposals[0].id, id);
    let sender = AgentSender::Agent {
        client: Some("helper".to_owned()),
    };
    assert_eq!(overview.proposals[0].sender, sender);
}
