//! A proposal changes the project only through `accept_proposal`, only with the SHA-256 of
//! exactly this proposal as a person was shown it, only while every file it refers to is
//! in the state it refers to, and at most once, also when two acceptances run at the same
//! time in two threads or two processes.

mod support;

use easylabs_ir::parse;
use easylabs_mcp::{
    Acceptance, Failure, Project, Proposal, ProposalError, ProposalWrites, Server, accept_proposal,
    read_proposal,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use support::*;

/// Proposes to rename the node `dense` of `graphs/main.json` to `name` and returns the
/// proposal as a person would be shown it.
fn propose(server: &mut Server<Fixture>, number: u64, name: &str) -> Proposal {
    let answer = send(
        server,
        &call(
            number,
            "propose_rename_node",
            json!({"graph": "graphs/main.json", "node": "dense", "new_name": name}),
        ),
    )
    .unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    read_proposal(server.project(), server.settings(), &id).unwrap()
}

/// Why the change of a proposal failed in these tests: in its own words, or the code of a
/// write that was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fault(String);

impl From<ProposalError> for Fault {
    fn from(error: ProposalError) -> Self {
        Self(error.code().to_owned())
    }
}

/// The value of an acceptance that was applied.
fn applied<T: std::fmt::Debug, E: std::fmt::Debug>(acceptance: Acceptance<T, E>) -> T {
    match acceptance {
        Acceptance::Applied(value) => value,
        failed => panic!("the change was not applied: {failed:?}"),
    }
}

/// The failure of an acceptance that failed.
fn failure<T: std::fmt::Debug, E: std::fmt::Debug>(acceptance: &Acceptance<T, E>) -> &Failure<E> {
    match acceptance {
        Acceptance::Failed(failure) => failure,
        applied => panic!("the change did not fail: {applied:?}"),
    }
}

/// What the program does for a rename proposal: rename the node in the graph file, written
/// through the writes of the acceptance.
fn rename(root: &Path, proposal: &Proposal, writes: &mut ProposalWrites<'_>) -> Result<(), Fault> {
    let path = root.join("graphs/main.json");
    let mut graph: Value = parse(&fs::read(&path).map_err(|e| Fault(e.to_string()))?).unwrap();
    let change = proposal.change();
    for node in graph["nodes"].as_array_mut().unwrap() {
        if node["id"] == change["node"] {
            node["id"] = change["new_name"].clone();
        }
    }
    writes.write("graphs/main.json", graph.to_string().as_bytes())?;
    Ok(())
}

fn node_ids(root: &Path) -> Vec<String> {
    let graph: Value = parse(&fs::read(root.join("graphs/main.json")).unwrap()).unwrap();
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap().to_owned())
        .collect()
}

fn started(name: &str) -> (Server<Fixture>, PathBuf) {
    let (mut server, root) = server(name, &Arc::new(AtomicUsize::new(0)));
    start(&mut server);
    (server, root)
}

#[test]
fn a_proposal_is_applied_once_with_exactly_its_own_confirmation() {
    let (mut server, root) = started("accept_once");
    let left = propose(&mut server, 1, "left");
    let right = propose(&mut server, 2, "right");
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let before = snapshot(&root);
    let calls = AtomicUsize::new(0);
    let counted = |proposal: &Proposal, writes: &mut ProposalWrites<'_>| {
        calls.fetch_add(1, Ordering::SeqCst);
        rename(&root, proposal, writes)
    };

    // The SHA-256 of another proposal, a changed one, an empty one, the right one in
    // upper case: none of them accepts the proposal.
    let mut upper = left.sha256().to_uppercase();
    for wrong in [right.sha256(), &"0".repeat(64), "", upper.as_str()] {
        let refused = accept_proposal(&project, &settings, left.id(), wrong, counted);
        assert_eq!(refused.unwrap_err().code(), "EL-MCP-406", "{wrong}");
    }
    // Ids that are no id of a proposal, or another spelling of one.
    upper = left.id().to_uppercase();
    for id in [
        upper.as_str(),
        "../graphs/main",
        "",
        &format!("{}\u{200b}", left.id()),
        &format!("{}.json", left.id()),
    ] {
        let refused = accept_proposal(&project, &settings, id, left.sha256(), counted);
        assert_eq!(refused.unwrap_err().code(), "EL-MCP-404", "{id:?}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(snapshot(&root), before, "nothing was changed");

    // The right confirmation applies it, once; a second try finds no proposal.
    applied(accept_proposal(&project, &settings, left.id(), left.sha256(), counted).unwrap());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(node_ids(&root).contains(&"left".to_owned()));
    let again = accept_proposal(&project, &settings, left.id(), left.sha256(), counted);
    assert_eq!(again.unwrap_err().code(), "EL-MCP-404");
    // The other proposal for the same file is stale now.
    let stale = accept_proposal(&project, &settings, right.id(), right.sha256(), counted);
    assert_eq!(stale.unwrap_err().code(), "EL-MCP-402");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // It stays listed for the person to see, the accepted one does not.
    let listed: Vec<String> = listed(&server, None)
        .entries
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(listed, [right.id().to_owned()]);
}

#[test]
fn a_proposal_changed_after_it_was_shown_is_not_applied() {
    let (mut server, root) = started("accept_tampered");
    let shown = propose(&mut server, 1, "left");
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let file = root.join(format!("proposals/{}.json", shown.id()));
    let original = fs::read(&file).unwrap();
    // The same id with another change, and the same change written another way.
    for tampered in [
        String::from_utf8(original.clone())
            .unwrap()
            .replace("left", "evil"),
        String::from_utf8(original.clone())
            .unwrap()
            .replace(":", ": "),
        format!("{}\n", String::from_utf8(original.clone()).unwrap()),
    ] {
        fs::write(&file, &tampered).unwrap();
        let refused = accept_proposal(
            &project,
            &settings,
            shown.id(),
            shown.sha256(),
            |_, _| -> Result<(), Fault> { panic!("a changed proposal is never applied") },
        );
        let code = refused.unwrap_err().code();
        assert!(["EL-MCP-401", "EL-MCP-406"].contains(&code), "{code}");
    }
    fs::write(&file, &original).unwrap();
    // A target changed after the proposal was made makes it stale.
    let graph = root.join("graphs/main.json");
    let text = fs::read(&graph).unwrap();
    fs::write(&graph, [text.as_slice(), b" "].concat()).unwrap();
    let stale = accept_proposal(
        &project,
        &settings,
        shown.id(),
        shown.sha256(),
        |_, _| -> Result<(), Fault> { panic!("a stale proposal is never applied") },
    );
    assert_eq!(stale.unwrap_err().code(), "EL-MCP-402");
    assert!(file.exists(), "a refused proposal stays");
}

#[test]
fn a_change_that_fails_leaves_the_proposal_to_try_again() {
    let (mut server, root) = started("accept_fails");
    let shown = propose(&mut server, 1, "left");
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let before = snapshot(&root);
    let failed = accept_proposal(&project, &settings, shown.id(), shown.sha256(), |_, _| {
        Err::<(), _>(Fault("the disk is full".to_owned()))
    });
    assert_eq!(
        failed.unwrap(),
        Acceptance::Failed(Box::new(Failure {
            error: Fault("the disk is full".to_owned()),
            files: Ok(()),
            proposal: Ok(()),
            left_over: Vec::new(),
        }))
    );
    assert_eq!(snapshot(&root), before);
    let back = read_proposal(&project, &settings, shown.id()).unwrap();
    assert_eq!(back, shown, "the proposal is back as it was");
    applied(
        accept_proposal(
            &project,
            &settings,
            shown.id(),
            shown.sha256(),
            |proposal, writes| rename(&root, proposal, writes),
        )
        .unwrap(),
    );
    assert!(node_ids(&root).contains(&"left".to_owned()));
}

/// Two threads accept two proposals for the same file at the same moment: exactly one is
/// applied, the other is refused as stale.
#[test]
fn of_two_proposals_for_one_file_accepted_at_once_one_is_applied() {
    for round in 0..6 {
        let (mut server, root) = started(&format!("accept_race_{round}"));
        let proposals = [
            propose(&mut server, 1, "left"),
            propose(&mut server, 2, "right"),
        ];
        let start = Arc::new(Barrier::new(2));
        let applied = Arc::new(AtomicUsize::new(0));
        let results: Vec<Result<(), String>> = proposals
            .iter()
            .map(|proposal| {
                let (project, settings) = (server.project().clone(), server.settings().clone());
                let (proposal, start, applied, root) = (
                    proposal.clone(),
                    Arc::clone(&start),
                    Arc::clone(&applied),
                    root.clone(),
                );
                thread::spawn(move || {
                    start.wait();
                    accept_proposal(
                        &project,
                        &settings,
                        proposal.id(),
                        proposal.sha256(),
                        |p, writes| {
                            applied.fetch_add(1, Ordering::SeqCst);
                            // A slow change widens the moment in which the other could slip in.
                            thread::sleep(Duration::from_millis(30));
                            rename(&root, p, writes)
                        },
                    )
                    .map_err(|error| error.code().to_owned())
                    .map(self::applied)
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert_eq!(
            applied.load(Ordering::SeqCst),
            1,
            "round {round}: {results:?}"
        );
        let stale = results.iter().filter(|result| result.is_err()).count();
        assert_eq!(stale, 1, "round {round}: {results:?}");
        assert!(
            results.contains(&Err("EL-MCP-402".to_owned())),
            "{results:?}"
        );
        let ids = node_ids(&root);
        assert_eq!(
            usize::from(ids.contains(&"left".to_owned()))
                + usize::from(ids.contains(&"right".to_owned())),
            1,
            "round {round}: {ids:?}"
        );
    }
}

/// Several servers over one project store at the same time: together they never take the
/// proposal folder past its limit.
#[test]
fn servers_storing_at_once_keep_to_the_limit_of_the_folder() {
    let root = project("accept_store_race");
    let mut settings = settings();
    settings.limits.max_stored_proposals = 3;
    let gate = Arc::new(Barrier::new(6));
    let workers: Vec<_> = (0..6)
        .map(|index| {
            let (root, settings, gate) = (root.clone(), settings.clone(), Arc::clone(&gate));
            thread::spawn(move || {
                let reached = Arc::new(AtomicUsize::new(0));
                let mut server =
                    Server::new(registry(&reached), &root, settings, Box::new(|| TIME.to_owned()))
                        .unwrap();
                start(&mut server);
                gate.wait();
                let answer = send(
                    &mut server,
                    &call(
                        1,
                        "propose_rename_node",
                        json!({"graph": "graphs/main.json", "node": "dense", "new_name": format!("n{index}")}),
                    ),
                )
                .unwrap();
                let stored = answer["result"]["isError"] == json!(false);
                if !stored {
                    // Refused only because the folder is full, never for a race.
                    assert_eq!(tool_error_code(&answer), "EL-MCP-407", "{answer}");
                }
                stored
            })
        })
        .collect();
    let stored = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .filter(|stored| *stored)
        .count();
    let files = fs::read_dir(root.join("proposals")).unwrap().count();
    assert_eq!(
        stored, 3,
        "exactly as many as the folder may hold are stored"
    );
    assert_eq!(files, 3, "and only those are in the folder");
}

/// What the two processes share.
const ROOT: &str = "EASYLABS_MCP_TEST_ROOT";
const SIGNALS: &str = "EASYLABS_MCP_TEST_SIGNALS";
const ACCEPT: &str = "EASYLABS_MCP_TEST_ACCEPT";

fn wait_for(path: &Path, limit: Duration) -> bool {
    let start = Instant::now();
    while !path.exists() {
        if start.elapsed() > limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Accepts the proposal `id` with `sha256`, writing the rename and a line into
/// `applied.log` of `signals`.
fn accept_logged(root: &Path, signals: &Path, id: &str, sha256: &str, who: &str) -> String {
    let project = Project::open(root, &settings()).unwrap();
    let result = accept_proposal(&project, &settings(), id, sha256, |proposal, writes| {
        let log = signals.join(format!("applied-{who}"));
        fs::write(log, who).unwrap();
        thread::sleep(Duration::from_millis(50));
        rename(root, proposal, writes)
    });
    match result {
        Ok(Acceptance::Applied(())) => "applied".to_owned(),
        Ok(Acceptance::Failed(failure)) => format!("failed {:?}", failure.error),
        Err(error) => error.code().to_owned(),
    }
}

/// The second process: accepts the proposal it is given once the first says go.
#[test]
#[ignore = "the second process of two_processes_accepting_for_one_file_apply_one_proposal"]
fn second_process() {
    let (Ok(root), Ok(signals), Ok(accept)) = (
        std::env::var(ROOT),
        std::env::var(SIGNALS),
        std::env::var(ACCEPT),
    ) else {
        return;
    };
    let signals = PathBuf::from(signals);
    let (id, sha256) = accept.split_once(' ').unwrap();
    fs::write(signals.join("ready"), b"").unwrap();
    assert!(wait_for(&signals.join("go"), Duration::from_secs(120)));
    let outcome = accept_logged(Path::new(&root), &signals, id, sha256, "child");
    fs::write(signals.join("outcome.tmp"), outcome).unwrap();
    fs::rename(signals.join("outcome.tmp"), signals.join("outcome")).unwrap();
}

/// Two processes accept two proposals for the same file at the same moment: exactly one
/// is applied.
#[test]
fn two_processes_accepting_for_one_file_apply_one_proposal() {
    let (mut server, root) = started("accept_processes");
    let here = propose(&mut server, 1, "left");
    let there = propose(&mut server, 2, "right");
    drop(server);
    let signals = root.with_file_name("signals");
    fs::create_dir_all(&signals).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["second_process", "--exact", "--ignored", "--test-threads=1"])
        .env(ROOT, &root)
        .env(SIGNALS, &signals)
        .env(ACCEPT, format!("{} {}", there.id(), there.sha256()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    if !wait_for(&signals.join("ready"), Duration::from_secs(120)) {
        let _ = child.kill();
        panic!("the second process did not start");
    }
    fs::write(signals.join("go"), b"").unwrap();
    let mine = accept_logged(&root, &signals, here.id(), here.sha256(), "parent");
    assert!(child.wait().unwrap().success());
    let theirs = fs::read_to_string(signals.join("outcome")).unwrap();
    let mut outcomes = [mine.clone(), theirs.clone()];
    outcomes.sort();
    assert_eq!(outcomes, ["EL-MCP-402", "applied"], "{mine} / {theirs}");
    let logs = fs::read_dir(&signals)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("applied-")
        })
        .count();
    assert_eq!(logs, 1, "one change was made");
    let ids = node_ids(&root);
    assert_eq!(
        usize::from(ids.contains(&"left".to_owned()))
            + usize::from(ids.contains(&"right".to_owned())),
        1,
        "{ids:?}"
    );
}

/// No tool of the server accepts, confirms or applies a proposal: whatever name an agent
/// tries, the call is refused and nothing changes.
#[test]
fn no_tool_accepts_a_proposal() {
    let (mut server, root) = started("accept_no_tool");
    let shown = propose(&mut server, 1, "left");
    let before = snapshot(&root);
    for (number, name) in [
        "accept_proposal",
        "confirm_proposal",
        "apply_proposal",
        "accept",
        "Accept_Proposal",
        "propose_rename_node ",
        "run_training",
    ]
    .iter()
    .enumerate()
    {
        let answer = send(
            &mut server,
            &call(
                number as u64 + 10,
                name,
                json!({"id": shown.id(), "sha256": shown.sha256()}),
            ),
        )
        .unwrap();
        assert!(answer.get("error").is_some(), "{name}: {answer}");
    }
    assert_eq!(snapshot(&root), before);
    assert!(read_proposal(server.project(), server.settings(), shown.id()).is_ok());
}

/// What the change of a proposal does to the files in [`every_failure_is_reported_and_none_replaces_another`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writing {
    /// It writes nothing.
    Nothing,
    /// It writes the renamed graph.
    Renamed,
    /// It tries to write a file the proposal does not refer to, and goes on.
    NotATarget,
    /// The graph is saved by someone else first; then it tries to write it, and goes on.
    SavedMeanwhile,
}

/// What someone else saves into the graph while a change runs.
const SAVED: &[u8] = br#"{"nodes":[{"id":"saved-by-someone-else"}]}"#;

/// Every combination of a change that succeeds or fails, what it writes, a save by someone
/// else after it wrote, and a proposal that cannot be put back: the acceptance reports each
/// failure on its own, puts back what it wrote unless someone changed it since, never
/// replaces a file saved meanwhile, and the project ends as the test works out on its own.
#[test]
fn every_failure_is_reported_and_none_replaces_another() {
    let mut cases = 0;
    for succeeds in [true, false] {
        for writing in [
            Writing::Nothing,
            Writing::Renamed,
            Writing::NotATarget,
            Writing::SavedMeanwhile,
        ] {
            let after = if writing == Writing::Renamed {
                vec![false, true]
            } else {
                vec![false]
            };
            for saved_after in after {
                for blocked in [false, true] {
                    let name = format!("accept_matrix_{cases}");
                    let (mut server, root) = started(&name);
                    let shown = propose(&mut server, 1, "left");
                    let (project, settings) = (server.project().clone(), server.settings().clone());
                    let graph = root.join("graphs/main.json");
                    let before = snapshot(&root);
                    let original = fs::read(&graph).unwrap();
                    let acceptance =
                        accept_proposal(&project, &settings, shown.id(), shown.sha256(), |p, w| {
                            match writing {
                                Writing::Nothing => {}
                                Writing::Renamed => rename(&root, p, w)?,
                                Writing::NotATarget => {
                                    let refused = w.write("graphs/other.json", b"{}");
                                    assert_eq!(refused.unwrap_err().code(), "EL-MCP-408");
                                }
                                Writing::SavedMeanwhile => {
                                    fs::write(&graph, SAVED).unwrap();
                                    let refused = w.write("graphs/main.json", b"{}");
                                    assert_eq!(refused.unwrap_err().code(), "EL-MCP-402");
                                }
                            }
                            if saved_after {
                                fs::write(&graph, SAVED).unwrap();
                            }
                            if blocked {
                                let file = root.join(format!("proposals/{}.json", p.id()));
                                fs::create_dir(file).unwrap();
                            }
                            if succeeds {
                                Ok(())
                            } else {
                                Err(Fault("the change failed".to_owned()))
                            }
                        })
                        .unwrap();

                    // What the test expects, worked out from the case alone.
                    let refused = match writing {
                        Writing::NotATarget => Some("EL-MCP-408"),
                        Writing::SavedMeanwhile => Some("EL-MCP-402"),
                        Writing::Nothing | Writing::Renamed => None,
                    };
                    let applied = succeeds && refused.is_none();
                    let renamed = {
                        let mut value: Value = parse(&original).unwrap();
                        for node in value["nodes"].as_array_mut().unwrap() {
                            if node["id"] == "dense" {
                                node["id"] = json!("left");
                            }
                        }
                        value.to_string().into_bytes()
                    };
                    let graph_after = if saved_after || writing == Writing::SavedMeanwhile {
                        SAVED.to_vec()
                    } else if applied && writing == Writing::Renamed {
                        renamed
                    } else {
                        original.clone()
                    };
                    let context = format!(
                        "succeeds {succeeds}, {writing:?}, saved after {saved_after}, \
                         blocked {blocked}"
                    );
                    match &acceptance {
                        Acceptance::Applied(()) => assert!(applied, "{context}"),
                        Acceptance::Failed(failure) => {
                            let Failure {
                                error,
                                files,
                                proposal,
                                left_over,
                            } = &**failure;
                            // No write of this state space is held up: nothing stays behind.
                            assert!(left_over.is_empty(), "{context}: {left_over:?}");
                            assert!(!applied, "{context}");
                            let expected_error = match (succeeds, refused) {
                                (false, _) => "the change failed",
                                (true, Some(code)) => code,
                                (true, None) => unreachable!(),
                            };
                            assert_eq!(error, &Fault(expected_error.to_owned()), "{context}");
                            match files {
                                Ok(()) => assert!(!saved_after, "{context}"),
                                Err(error) => {
                                    assert!(saved_after, "{context}: {error}");
                                    assert_eq!(error.code(), "EL-MCP-409", "{context}");
                                    assert!(error.to_string().contains("graphs/main.json"));
                                }
                            }
                            match proposal {
                                Ok(()) => assert!(!blocked, "{context}"),
                                Err(error) => {
                                    assert!(blocked, "{context}: {error}");
                                    assert_eq!(error.code(), "EL-MCP-410", "{context}");
                                }
                            }
                            for error in [files.as_ref().err(), proposal.as_ref().err()]
                                .into_iter()
                                .flatten()
                            {
                                let root_text = root.to_string_lossy().into_owned();
                                assert!(!error.to_string().contains(&root_text), "{error}");
                            }
                        }
                    }
                    assert_eq!(fs::read(&graph).unwrap(), graph_after, "{context}");
                    assert!(!root.join("graphs/other.json").exists(), "{context}");
                    let mut expected = before.clone();
                    expected.insert("graphs/main.json".to_owned(), graph_after);
                    assert_eq!(snapshot(&root), expected, "{context}");
                    let back = read_proposal(&project, &settings, shown.id());
                    assert_eq!(back.is_ok(), !applied && !blocked, "{context}: {back:?}");
                    if let Ok(back) = back {
                        assert_eq!(back, shown, "{context}");
                    }
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 2 * (1 + 2 + 1 + 1) * 2);
}

/// A change may write only the files its proposal refers to, under exactly the path the
/// proposal names: another spelling, another way to the same file, or a file next to it is
/// refused and nothing is written. A file the proposal expects to be missing is created,
/// written twice, and removed again when the change fails.
#[test]
fn a_change_writes_only_the_files_of_its_proposal() {
    let (mut server, root) = started("accept_targets");
    let shown = propose(&mut server, 1, "left");
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let before = snapshot(&root);
    let failed = accept_proposal(&project, &settings, shown.id(), shown.sha256(), |_, w| {
        for path in [
            "graphs/other.json",
            "GRAPHS/main.json",
            "graphs/MAIN.JSON",
            "graphs/./main.json",
            "graphs/../graphs/main.json",
            "graphs//main.json",
            "graphs\\main.json",
            "./graphs/main.json",
            "graphs/main.json ",
            "graphs/main.json.",
            "graphs/main.json\u{200b}",
            "graphs/main.json/",
            "proposals/x.json",
            ".env",
            "",
        ] {
            let refused = w.write(path, b"{}");
            assert_eq!(refused.unwrap_err().code(), "EL-MCP-408", "{path:?}");
        }
        Ok::<(), Fault>(())
    })
    .unwrap();
    assert_eq!(failure(&failed).error, Fault("EL-MCP-408".to_owned()));
    assert!(
        failure(&failed).files.is_ok() && failure(&failed).proposal.is_ok(),
        "{failed:?}"
    );
    assert_eq!(snapshot(&root), before);

    // A proposal for a graph that does not exist yet.
    let answer = send(
        &mut server,
        &call(
            2,
            "propose_rename_node",
            json!({"graph": "graphs/new.json", "node": "dense", "new_name": "left"}),
        ),
    )
    .unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    let new = read_proposal(&project, &settings, &id).unwrap();
    assert_eq!(new.base()[0].sha256, None);
    let created = root.join("graphs/new.json");
    let failed = accept_proposal(&project, &settings, new.id(), new.sha256(), |_, w| {
        w.write("graphs/new.json", b"first")?;
        w.write("graphs/new.json", b"second")?;
        assert_eq!(fs::read(&created).unwrap(), b"second");
        Err::<(), _>(Fault("a later step failed".to_owned()))
    })
    .unwrap();
    assert!(
        failure(&failed).files.is_ok() && failure(&failed).proposal.is_ok(),
        "{failed:?}"
    );
    assert!(
        !created.exists(),
        "the file the change created is removed again"
    );
    // Created by someone else meanwhile, it is not replaced.
    let refused = accept_proposal(&project, &settings, new.id(), new.sha256(), |_, w| {
        fs::write(&created, "theirs").unwrap();
        w.write("graphs/new.json", b"mine").map_err(Fault::from)
    })
    .unwrap();
    assert_eq!(failure(&refused).error, Fault("EL-MCP-402".to_owned()));
    assert_eq!(fs::read(&created).unwrap(), b"theirs");
    let applied = accept_proposal(&project, &settings, new.id(), new.sha256(), |_, _| {
        Ok::<(), Fault>(())
    });
    assert_eq!(
        applied.unwrap_err().code(),
        "EL-MCP-402",
        "the proposal is stale now"
    );
}

/// A change cannot write through a folder that was swapped for a link after the proposal
/// was confirmed: the write is refused and nothing is written outside the project.
#[test]
fn a_change_does_not_write_through_a_folder_swapped_for_a_link() {
    let (mut server, root) = started("accept_swapped");
    let answer = send(
        &mut server,
        &call(
            1,
            "propose_rename_node",
            json!({"graph": "graphs/new.json", "node": "dense", "new_name": "left"}),
        ),
    )
    .unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let shown = read_proposal(&project, &settings, &id).unwrap();
    let outside = root.parent().unwrap().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    let result = accept_proposal(&project, &settings, shown.id(), shown.sha256(), |_, w| {
        fs::rename(root.join("graphs"), root.join("graphs-old")).unwrap();
        easylabs_ir::test_links::link_folder(&root.join("graphs"), &outside);
        w.write("graphs/new.json", b"mine").map_err(Fault::from)
    })
    .unwrap();
    assert_eq!(failure(&result).error, Fault("EL-IR-303".to_owned()));
    assert!(
        failure(&result).files.is_ok() && failure(&result).proposal.is_ok(),
        "{result:?}"
    );
    assert!(!outside.join("new.json").exists());
    easylabs_ir::test_links::remove_link(&root.join("graphs"));
}

/// A temporary file that a write of an acceptance cannot remove is reported, named inside
/// the project only: by the write itself, so that the program can report it when the
/// change goes on, and in the failure together with the one of putting the proposal back.
#[test]
fn every_temporary_file_an_acceptance_leaves_is_reported_inside_the_project() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let (mut server, root) = started("accept_left_over");
    let answer = send(
        &mut server,
        &call(
            1,
            "propose_rename_node",
            json!({"graph": "graphs/new.json", "node": "dense", "new_name": "left"}),
        ),
    )
    .unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let new = read_proposal(&project, &settings, &id).unwrap();
    let held = FileSystem::keeping_temporary_files("held by a scanner");
    let failed = on_this_thread(held, || {
        accept_proposal(&project, &settings, new.id(), new.sha256(), |_, w| {
            let left = w.write("graphs/new.json", b"mine").map_err(Fault::from)?;
            let left = left.expect("the write names the temporary file it leaves");
            assert!(left.shown.starts_with("graphs/"), "{left:?}");
            Err::<(), _>(Fault("a later step failed".to_owned()))
        })
    })
    .unwrap();
    let failure = failure(&failed);
    // The new file keeps its temporary file as a second name, and a file with another name
    // is read by no one: it is not taken back, and the failure says so. The proposal is
    // back.
    assert_eq!(
        failure.files,
        Err(ProposalError::NotRestored {
            paths: vec!["graphs/new.json".to_owned()]
        }),
        "{failed:?}"
    );
    assert!(failure.proposal.is_ok(), "{failed:?}");
    assert_eq!(fs::read(root.join("graphs/new.json")).unwrap(), b"mine");
    // The temporary file of the change, then the one of the proposal put back.
    assert_eq!(failure.left_over.len(), 2, "{failed:?}");
    assert!(
        failure.left_over[0].shown.starts_with("graphs/"),
        "{failed:?}"
    );
    assert!(
        failure.left_over[1]
            .shown
            .starts_with(&settings.proposal_folder),
        "{failed:?}"
    );
    let project_folder = root.to_string_lossy();
    for left in &failure.left_over {
        assert!(
            !left.shown.contains(&*project_folder) && !left.path.contains(&*project_folder),
            "{left:?}"
        );
        assert!(left.reason.contains("held by a scanner"), "{left:?}");
    }
}
