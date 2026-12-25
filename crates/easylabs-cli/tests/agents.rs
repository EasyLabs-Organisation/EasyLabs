//! The commands for agents, from the outside: the program `easylabs` as an agent program
//! starts it, with a whole session over its standard input and output.

use easylabs_core::{Core, CoreConfig, WorkerProgram, WorkerTimes};
use easylabs_ir::Hardware;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The longest time one call of `easylabs`, one answer to an agent or the end of a session
/// may take.
const LIMIT: Duration = Duration::from_secs(600);

const RECIPE: &str = "recipes/default.json";

/// A folder of its own for one test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-cli-agents-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn lab(&self) -> PathBuf {
        self.path("lab")
    }

    /// Runs `easylabs` with the command `command`, for the project of the test, and expects it
    /// to succeed; gives what it wrote.
    fn ok(&self, command: &[&str]) -> String {
        let output = self.easylabs(command);
        assert!(
            output.status.success(),
            "{command:?}: {:?}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn easylabs(&self, command: &[&str]) -> Output {
        let worker = Path::new(env!("CARGO_BIN_EXE_easylabs"))
            .with_file_name(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
        let project = match command[0] {
            "new" => "--folder",
            _ => "--project",
        };
        Command::new(env!("CARGO_BIN_EXE_easylabs"))
            .env("EASYLABS_HOME", self.home())
            .env("EASYLABS_WORKER", worker)
            .arg(command[0])
            .arg(project)
            .arg(self.lab())
            .args(&command[1..])
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Makes the project of the test and lets agents in; gives what `open-to-agents` wrote.
    fn opened(&self) -> String {
        self.ok(&["new", "--name", "Lab"]);
        self.ok(&["open-to-agents"])
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// An agent program with the server it started.
struct Agent {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<Vec<u8>>,
    errors: Option<JoinHandle<Vec<u8>>>,
    asked: u64,
}

impl Agent {
    /// Starts `easylabs mcp` for the project of `scratch`. There is no worker: no request of
    /// an agent may need one.
    fn start(scratch: &Scratch) -> Self {
        let lab = scratch.lab();
        let arguments = ["mcp", "--project", lab.to_str().unwrap()];
        Self::start_as(scratch, env!("CARGO_BIN_EXE_easylabs"), &arguments)
    }

    fn start_as(scratch: &Scratch, program: &str, arguments: &[&str]) -> Self {
        let mut child = Command::new(program)
            .args(arguments)
            .env("EASYLABS_HOME", scratch.home())
            .env("EASYLABS_WORKER", scratch.path("no-worker"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.split(b'\n') {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut errors = child.stderr.take().unwrap();
        let errors = thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = errors.read_to_end(&mut bytes);
            bytes
        });
        Self {
            input: child.stdin.take(),
            child,
            lines,
            errors: Some(errors),
            asked: 0,
        }
    }

    /// Sends `line` as it is, with a line break.
    fn send(&mut self, line: &[u8]) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
    }

    /// The next line the server wrote, which has to be a message of the protocol.
    fn answer(&self) -> Value {
        let line = self.lines.recv_timeout(LIMIT).expect("no answer");
        message(&line)
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(request.to_string().as_bytes());
        let answer = self.answer();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    fn greet(&mut self, name: &str) -> Value {
        let answer = self.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": name, "version": "1.0"},
            }),
        );
        self.send(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        answer
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.ask("tools/call", json!({"name": tool, "arguments": arguments}))
    }

    /// What `tool` hands out of the project.
    fn read(&mut self, tool: &str, arguments: Value) -> Value {
        let mut answer = self.call(tool, arguments);
        assert_eq!(answer["result"]["isError"], false, "{tool}: {answer}");
        answer["result"]["structuredContent"]["untrusted_project_data"].take()
    }

    /// Proposes `steps` steps for the recipe as the agent reads it now.
    fn propose_steps(&mut self, steps: u64) {
        let mut read = self.read("read_recipe", json!({"recipe": RECIPE}));
        read["recipe"]["steps"] = json!(steps);
        let arguments = json!({
            "recipe": RECIPE,
            "content": read["recipe"].to_string(),
            "summary": format!("Train for {steps} steps."),
            "expected_sha256": read["sha256"],
        });
        let answer = self.call("propose_recipe", arguments);
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }

    /// Closes the input and gives how the server ended and what it wrote to the error output.
    /// Whatever it still wrote to the output has to be a message of the protocol.
    fn end(mut self) -> (ExitStatus, String) {
        drop(self.input.take());
        let deadline = Instant::now() + LIMIT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the session does not end");
            thread::sleep(Duration::from_millis(10));
        };
        for line in self.lines.iter() {
            message(&line);
        }
        let errors = self.errors.take().unwrap().join().unwrap();
        (status, String::from_utf8(errors).unwrap())
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `line` as a message of the protocol; nothing else may stand on the output.
fn message(line: &[u8]) -> Value {
    let text = String::from_utf8_lossy(line);
    let message: Value = serde_json::from_slice(line)
        .unwrap_or_else(|error| panic!("not a message of the protocol ({error}): {text}"));
    assert_eq!(message["jsonrpc"], "2.0", "{text}");
    message
}

/// Every file in `folder` with its content.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                found.insert(path, bytes);
            }
        }
    }
    found
}

#[test]
fn a_whole_session_reads_and_proposes_and_changes_nothing() {
    let scratch = Scratch::new("session");
    let written = scratch.opened();
    // The server is started exactly as the entry for the agent program says.
    let entry: Value = serde_json::from_str(&written[written.find('{').unwrap()..]).unwrap();
    let entry = &entry["mcpServers"]["easylabs"];
    let arguments: Vec<&str> = entry["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect();
    let before = files(&scratch.lab());
    let mut agent = Agent::start_as(&scratch, entry["command"].as_str().unwrap(), &arguments);
    let greeting = agent.greet("my-agent");
    assert_eq!(greeting["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(greeting["result"]["serverInfo"]["name"], "easylabs");
    let listed = agent.ask("tools/list", json!({}));
    let tools: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(tools.contains(&"read_recipe") && tools.contains(&"propose_recipe"));
    // Neither what executes nor what was not released.
    for tool in ["run", "new", "trust", "read_run_log", "read_samples"] {
        assert!(!tools.contains(&tool), "{tool}");
    }
    let described = agent.read("describe_project", json!({}));
    assert_eq!(described["name"], "Lab");
    agent.propose_steps(77);
    let (status, errors) = agent.end();
    assert!(status.success(), "{status}: {errors}");
    assert_eq!(errors, "");
    let mut after = files(&scratch.lab());
    after.retain(|path, _| !path.starts_with(scratch.path("lab/proposals")));
    assert_eq!(after, before);

    let text = scratch.ok(&["agents"]);
    for part in [
        "1 proposal waits for you",
        RECIPE,
        "from \"my-agent\"",
        "Train for 77 steps.",
        "lines removed: 1, lines added: 1",
        "describe_project  answered",
        "event logs of the runs: not released",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

#[test]
fn a_project_nobody_opened_or_approved_is_not_served() {
    let scratch = Scratch::new("closed");
    let refused = |code: &str| {
        let output = scratch.easylabs(&["mcp"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty(), "nothing but the protocol");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(code), "{code}: {error}");
    };
    // No project at all, then one that is not open, then one that was closed again.
    refused("error EL-CORE-002");
    scratch.ok(&["new"]);
    refused("error EL-CORE-161");
    let text = scratch.ok(&["agents"]);
    assert!(text.contains("agents see nothing of the project"), "{text}");
    scratch.ok(&["open-to-agents"]);
    scratch.ok(&["close-to-agents"]);
    refused("error EL-CORE-161");
    // A folder this person did not approve, as one from elsewhere.
    scratch.ok(&["open-to-agents"]);
    fs::remove_file(scratch.home().join("trust.json")).unwrap();
    refused("error EL-IR-321");
    let output = scratch.easylabs(&["open-to-agents"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn hostile_input_gets_errors_and_the_session_goes_on() {
    const SECRET: &str = "not-for-agents";
    let scratch = Scratch::new("hostile");
    scratch.opened();
    fs::write(scratch.path("lab/.env"), SECRET).unwrap();
    fs::write(scratch.path("lab/graphs/.hidden.json"), SECRET).unwrap();
    fs::write(scratch.path("outside.json"), SECRET).unwrap();
    let before = files(&scratch.lab());
    let mut agent = Agent::start(&scratch);
    // Before the greeting there is nothing to be had.
    let early = agent.call("describe_project", json!({}));
    assert!(early["error"].is_object(), "{early}");
    agent.greet("hostile\u{1b}[31m");

    let nested = "[".repeat(100_000);
    let long = "a".repeat(1_100_000);
    let raw: [&[u8]; 8] = [
        b"\xff\xfe\x00\x01",
        b"{\"jsonrpc\": \"2.0\", \"id\": 1",
        b"[]",
        b"null",
        nested.as_bytes(),
        long.as_bytes(),
        b"{\"jsonrpc\":\"2.0\",\"id\":{\"a\":1},\"method\":\"ping\"}",
        b"{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}",
    ];
    for line in raw {
        agent.send(line);
        let answer = agent.answer();
        let start = String::from_utf8_lossy(&line[..line.len().min(40)]).into_owned();
        assert!(answer["error"].is_object(), "{start}: {answer}");
    }
    for method in ["shell/run", "resources/list", "completion/complete"] {
        let answer = agent.ask(method, json!({"command": "calc"}));
        assert!(answer["error"].is_object(), "{method}: {answer}");
    }

    let outside = scratch.path("outside.json");
    let mut calls = vec![
        ("run", json!({"recipe": RECIPE})),
        ("trust", json!({"profile": "free"})),
        ("accept_proposal", json!({})),
        ("read_run_log", json!({"run": "x"})),
        ("read_samples", json!({"dataset": "tiny", "split": "train"})),
        ("read_graph", json!({})),
        ("read_graph", json!({"graph": ["graphs/main.json"]})),
        (
            "read_graph",
            json!({"graph": "graphs/main.json", "more": true}),
        ),
        ("read_run", json!({"run": "../../outside"})),
        ("read_block", json!({"block": "../.env"})),
        (
            "propose_recipe",
            json!({
                "recipe": "easylabs.toml", "content": "{}", "summary": "x",
            }),
        ),
        (
            "propose_graph",
            json!({
                "graph": "../graphs/new.json", "content": "{}", "summary": "x",
            }),
        ),
    ];
    for path in [
        "../outside.json",
        "graphs/../../outside.json",
        "graphs/.hidden.json",
        ".env",
        "easylabs.toml",
        "graphs/main.json\u{0}",
        "graphs/main.json:stream",
        "graphs\\main.json",
        "graphs/nul",
        "C:/Windows/win.ini",
        "//server/share/a.json",
        outside.to_str().unwrap(),
    ] {
        calls.push(("read_graph", json!({"graph": path})));
        calls.push(("read_recipe", json!({"recipe": path})));
    }
    for (tool, arguments) in calls {
        let asked = format!("{tool} {arguments}");
        let answer = agent.call(tool, arguments);
        assert!(
            answer["error"].is_object() || answer["result"]["isError"] == true,
            "{asked}: {answer}"
        );
        assert!(!answer.to_string().contains(SECRET), "{asked}: {answer}");
    }

    // After all that the session still works.
    assert_eq!(agent.read("describe_project", json!({}))["name"], "Lab");
    let (status, errors) = agent.end();
    assert!(status.success(), "{status}: {errors}");
    assert_eq!(errors, "");
    assert_eq!(files(&scratch.lab()), before);
    let text = scratch.ok(&["agents"]);
    assert!(text.contains("no proposal waits for you"), "{text}");
    assert!(!text.contains('\u{1b}'), "{text}");
}

#[test]
fn two_agents_work_in_one_project_and_see_what_the_person_accepted() {
    let scratch = Scratch::new("two");
    scratch.opened();
    let mut left = Agent::start(&scratch);
    let mut right = Agent::start(&scratch);
    left.greet("left");
    right.greet("right");
    for round in 0..3 {
        thread::scope(|scope| {
            scope.spawn(|| left.propose_steps(100 + round));
            scope.spawn(|| right.propose_steps(200 + round));
        });
    }
    let text = scratch.ok(&["agents"]);
    assert!(text.contains("6 proposals wait for you"), "{text}");
    for (sender, steps) in [("\"left\"", 100), ("\"right\"", 200)] {
        assert_eq!(text.matches(&format!("from {sender}")).count(), 3, "{text}");
        for round in 0..3 {
            let said = format!("Train for {} steps.", steps + round);
            assert!(text.contains(&said), "{said}: {text}");
        }
    }

    // The person accepts one while both sessions go on: both read the new state, and what
    // the others were made for is gone.
    let patience = Duration::from_secs(60);
    let core = Core::new(CoreConfig {
        settings: scratch.home(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(scratch.path("no-worker")),
        times: WorkerTimes {
            greeting: patience,
            answer: patience,
            silence: patience,
            cancel: patience,
            exit: patience,
        },
    });
    let project = core.open_project(&scratch.lab()).unwrap();
    let proposals = core.agent_overview(&project).unwrap().proposals;
    let accepted = proposals
        .iter()
        .find_map(|proposal| {
            let change = proposal.change.as_ref().ok()?;
            (change.summary == "Train for 201 steps.").then_some((proposal, change))
        })
        .unwrap();
    core.accept_agent_proposal(&project, &accepted.0.id, &accepted.1.sha256)
        .unwrap();
    for agent in [&mut left, &mut right] {
        let read = agent.read("read_recipe", json!({"recipe": RECIPE}));
        assert_eq!(read["recipe"]["steps"], 201);
    }
    let text = scratch.ok(&["agents"]);
    assert!(text.contains("5 proposals wait for you"), "{text}");
    let stale = "changed after the agent read it";
    assert_eq!(text.matches(stale).count(), 5, "{text}");

    // Closing the project holds in the sessions that are open.
    scratch.ok(&["close-to-agents"]);
    for mut agent in [left, right] {
        let answer = agent.call("read_recipe", json!({"recipe": RECIPE}));
        assert_eq!(answer["result"]["isError"], true, "{answer}");
        assert!(answer.to_string().contains("EL-CORE-161"), "{answer}");
        let (status, errors) = agent.end();
        assert!(status.success() && errors.is_empty(), "{errors}");
    }
}

#[test]
fn an_agent_reads_and_compares_runs_of_the_real_worker() {
    let scratch = Scratch::new("runs");
    scratch.opened();
    scratch.ok(&["run", "--stop-after", "3"]);
    let recipe = scratch.path("lab").join(RECIPE);
    let mut other: Value = serde_json::from_slice(&fs::read(&recipe).unwrap()).unwrap();
    other["seed"] = json!(4_711);
    fs::write(&recipe, other.to_string()).unwrap();
    scratch.ok(&["run", "--stop-after", "4"]);
    let before = files(&scratch.lab());

    let mut agent = Agent::start(&scratch);
    agent.greet("reader");
    let listed = agent.read("list_runs", json!({}));
    let runs = listed["runs"].as_array().unwrap().clone();
    assert_eq!(runs.len(), 2, "{listed}");
    let mut done: Vec<u64> = runs
        .iter()
        .map(|run| run["steps_done"].as_u64().unwrap())
        .collect();
    done.sort_unstable();
    assert_eq!(done, [3, 4]);
    let read = agent.read("read_run", json!({"run": runs[0]["name"]}));
    assert_eq!(read["run"]["name"], runs[0]["name"]);
    assert!(read["losses"].is_array(), "{read}");
    let arguments = json!({"run": runs[0]["name"], "other": runs[1]["name"]});
    let compared = agent.read("compare_runs", arguments);
    assert!(
        compared["differences"].to_string().contains("4711"),
        "{compared}"
    );
    let log = json!({"run": runs[0]["name"], "last": 2});
    let refused = agent.call("read_run_log", log.clone());
    assert!(refused["error"].is_object(), "{refused}");
    agent.end();

    // Released, the log is handed out to the next session.
    scratch.ok(&["open-to-agents", "--logs"]);
    let mut agent = Agent::start(&scratch);
    agent.greet("reader");
    let events = agent.read("read_run_log", log);
    assert_eq!(events["events"].as_array().unwrap().len(), 2, "{events}");
    let (status, errors) = agent.end();
    assert!(status.success() && errors.is_empty(), "{errors}");
    assert_eq!(files(&scratch.lab()), before);
}

/// A file may hold part of a change, whether agents may see the project or not, so every
/// command of a person says it. An agent program hears nothing of it.
#[test]
fn a_change_that_was_broken_off_is_said_once_by_the_commands_of_a_person() {
    const SAID: &str = "1 change of an agent was broken off";
    let scratch = Scratch::new("broken-off");
    scratch.ok(&["new", "--name", "Lab"]);
    let errors = |command: &[&str]| {
        let output = scratch.easylabs(command);
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{command:?}: {errors}");
        errors
    };
    assert_eq!(errors(&["runs"]), "");
    let folder = scratch.lab().join("proposals");
    fs::create_dir(&folder).unwrap();
    // What is left when the program ends right after an acceptance began.
    fs::write(folder.join(format!(".{}.accepting", "a".repeat(32))), "{}").unwrap();
    for command in ["runs", "models", "blocks"] {
        let said = errors(&[command]);
        assert_eq!(said.matches(SAID).count(), 1, "{command}: {said}");
        assert!(said.contains("the window \"Agents\""), "{command}: {said}");
    }
    // The list of what agents did names the change itself.
    assert_eq!(errors(&["agents"]), "");
    assert!(scratch.ok(&["agents"]).contains("was broken off"));

    scratch.ok(&["open-to-agents"]);
    let mut agent = Agent::start(&scratch);
    agent.greet("reader");
    let (status, errors) = agent.end();
    assert!(status.success(), "{status}: {errors}");
    assert_eq!(errors, "");
}
