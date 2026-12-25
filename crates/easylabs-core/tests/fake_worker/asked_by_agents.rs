//! The scenarios of agents that ask about runs: what a log says stays with the person until
//! they release it, and no answer grows without bound.

use super::{Lab, finish, read_events, write_events};
use crate::by_agent::ask;
use easylabs_core::{AgentRelease, Core, JobEnd};
use easylabs_ir::{Event, SafetyProfile};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

/// Stands in a log and nowhere else.
const SECRET: &str = "swordfish-42";

/// What an agent is answered that calls `tool` with `arguments`.
fn asked(core: &Core, lab: &Lab, tool: &str, arguments: Value) -> Value {
    ask(core, &lab.project.folder, "agent", tool, arguments)
}

/// What the answer holds of the project.
fn data(answer: &Value) -> &Value {
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    &answer["result"]["structuredContent"]["untrusted_project_data"]
}

/// The message of a call that failed.
fn refusal(answer: &Value) -> &str {
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    answer["result"]["content"][0]["text"].as_str().unwrap()
}

/// Opens the project of `lab` to agents, with `released`.
fn open(core: &Core, lab: &Lab, released: &[AgentRelease]) {
    let released: BTreeSet<AgentRelease> = released.iter().copied().collect();
    core.open_to_agents(&lab.project, &released).unwrap();
}

/// A run that was stopped after ten steps.
fn stopped(core: &Core, lab: &Lab) -> String {
    let job = lab.start(core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    job.run_id().to_owned()
}

pub fn damaged_log() {
    let lab = Lab::new("agent-damaged-log");
    let core = lab.core("good");
    let whole = stopped(&core, &lab);
    let run = stopped(&core, &lab);
    let path = lab.run_path(&run).join("events.jsonl");
    let healthy = fs::read_to_string(&path).unwrap();
    let damaged = healthy.lines().count() + 1;
    let lines = [
        // Not an event, and an event with a value that is refused: both errors quote it.
        (format!("{{\"event\":\"{SECRET}\"}}"), "EL-IR-231"),
        (
            Event::Started {
                schema_version: 1,
                run_id: SECRET.to_owned(),
                step: 10,
                device: "cpu".to_owned(),
                inputs_sha256: None,
            }
            .to_line()
            .unwrap()
            .trim_end()
            .to_owned(),
            "EL-IR-235",
        ),
    ];
    for (line, code) in lines {
        fs::write(&path, format!("{healthy}{line}\n")).unwrap();
        // The person is told what the line says.
        let error = core.run_detail(&lab.project, &run).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert!(error.to_string().contains(SECRET), "{error}");

        open(&core, &lab, &[]);
        for (tool, arguments) in [
            ("read_run", json!({"run": run})),
            ("compare_runs", json!({"run": whole, "other": run})),
            ("compare_runs", json!({"run": run, "other": whole})),
        ] {
            let answer = asked(&core, &lab, tool, arguments);
            let refused = refusal(&answer);
            assert!(refused.contains(&format!("line {damaged}")), "{refused}");
            assert!(refused.contains(code), "{refused}");
            assert!(!answer.to_string().contains(SECRET), "{tool}: {answer}");
        }
        let answer = asked(&core, &lab, "list_runs", json!({}));
        assert!(data(&answer).to_string().contains(code), "{answer}");
        assert!(!answer.to_string().contains(SECRET), "{answer}");

        // Once the logs are released, an agent is told as much as the person.
        open(&core, &lab, &[AgentRelease::RunLogs]);
        let answer = asked(&core, &lab, "read_run_log", json!({"run": run}));
        assert!(refusal(&answer).contains(SECRET), "{answer}");
    }
}

pub fn failed_run() {
    let lab = Lab::new("agent-failed-run");
    let core = lab.core("good");
    let whole = stopped(&core, &lab);
    let run = stopped(&core, &lab);
    let mut events = read_events(&lab, &run);
    *events.last_mut().unwrap() = Event::Failed {
        step: 10,
        code: "EL-TEST-001".to_owned(),
        message: format!("the row {SECRET} could not be read"),
    };
    write_events(&lab, &run, &events);
    let failure = core
        .run_detail(&lab.project, &run)
        .unwrap()
        .summary
        .last_failure
        .unwrap();
    assert!(failure.message.contains(SECRET), "{failure}");

    open(&core, &lab, &[]);
    let answer = asked(&core, &lab, "list_runs", json!({}));
    let listed = data(&answer)["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["name"] == run.as_str())
        .unwrap();
    assert_eq!(listed["failure"], "EL-TEST-001", "{answer}");
    assert!(!answer.to_string().contains(SECRET), "{answer}");

    let answer = asked(&core, &lab, "read_run", json!({"run": run}));
    assert_eq!(data(&answer)["run"]["failure"], "EL-TEST-001", "{answer}");
    assert!(data(&answer)["losses"].is_array(), "{answer}");
    assert!(!answer.to_string().contains(SECRET), "{answer}");

    for (one, other) in [(&whole, &run), (&run, &whole)] {
        let answer = asked(
            &core,
            &lab,
            "compare_runs",
            json!({"run": one, "other": other}),
        );
        assert!(data(&answer)["report"].is_string(), "{answer}");
        assert!(!answer.to_string().contains(SECRET), "{answer}");
    }

    open(&core, &lab, &[AgentRelease::RunLogs]);
    let answer = asked(&core, &lab, "read_run_log", json!({"run": run}));
    assert!(data(&answer).to_string().contains(SECRET), "{answer}");
}

pub fn many_runs() {
    let mut lab = Lab::new("agent-many-runs");
    lab.allow(SafetyProfile::Standard);
    let core = lab.core("good");
    let run = stopped(&core, &lab);
    // Copies under other names are damaged runs, and listed like every other.
    let from = lab.run_path(&run);
    let mut names = vec![run];
    for number in 0..100 {
        let name = format!("copy-{number:03}");
        let to = lab.run_path(&name);
        fs::create_dir(&to).unwrap();
        for file in ["manifest.json", "events.jsonl"] {
            fs::copy(from.join(file), to.join(file)).unwrap();
        }
        names.push(name);
    }
    names.sort();
    open(&core, &lab, &[]);
    let shown = || {
        let answer = asked(&core, &lab, "list_runs", json!({}));
        let data = data(&answer);
        let names: Vec<String> = data["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line["name"].as_str().unwrap().to_owned())
            .collect();
        (names, data["more"].as_bool().unwrap())
    };
    assert_eq!(shown(), (names[1..].to_vec(), true));
    fs::remove_dir_all(lab.run_path(&names[0])).unwrap();
    assert_eq!(shown(), (names[1..].to_vec(), false));
}

pub fn long_log() {
    let mut lab = Lab::new("agent-long-log");
    lab.recipe.steps = 600;
    lab.recipe.checkpoint_every = 600;
    let core = lab.core("good");
    let job = lab.start(&core, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let run = job.run_id().to_owned();
    let recorded = read_events(&lab, &run);
    assert!(recorded.len() > 600, "{}", recorded.len());
    open(&core, &lab, &[AgentRelease::RunLogs]);
    for (last, shown) in [(None, 50), (Some(7), 7), (Some(100_000), 500)] {
        let mut arguments = json!({"run": run});
        if let Some(last) = last {
            arguments["last"] = json!(last);
        }
        let answer = asked(&core, &lab, "read_run_log", arguments);
        let data = data(&answer);
        assert_eq!(data["recorded"], recorded.len(), "{last:?}");
        let events = data["events"].as_array().unwrap();
        assert_eq!(events.len(), shown, "{last:?}");
        // The last lines, not the first ones.
        let newest = serde_json::to_value(&recorded[recorded.len() - shown..]).unwrap();
        assert_eq!(data["events"], newest, "{last:?}");
    }
}
