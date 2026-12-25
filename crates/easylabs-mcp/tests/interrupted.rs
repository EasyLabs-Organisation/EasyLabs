//! A change that is broken off half way, by a panic or by the end of the program, does not
//! stay half made: a panic is undone at once, and after the end of the program the person
//! is shown what happened and has it undone.

mod support;

use easylabs_ir::fingerprint;
use easylabs_mcp::{
    Acceptance, Disclosure, InterruptedAcceptance, InterruptedState, Project, Proposal,
    ProposalError, ProposalWrites, Server, Settings, accept_proposal, interrupted_acceptances,
    read_proposal, undo_interrupted,
};
use serde_json::json;
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicUsize},
    thread,
    time::Duration,
};
use support::*;

const MAIN: &str = "graphs/main.json";
const SECOND: &str = "graphs/second.json";

/// Why the change of a proposal failed in these tests: the code of a write that was
/// refused.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fault(&'static str);

impl From<ProposalError> for Fault {
    fn from(error: ProposalError) -> Self {
        Self(error.code())
    }
}

/// A project, and a proposal to change `graphs/main.json` and to make
/// `graphs/second.json`, as the person was shown it.
struct Case {
    server: Server<Fixture>,
    root: PathBuf,
    shown: Proposal,
}

impl Case {
    fn new(name: &str) -> Self {
        let registry = registry_with_split(&Arc::new(AtomicUsize::new(0)));
        let (mut server, root) = server_with(name, registry, settings());
        start(&mut server);
        let answer = send(&mut server, &call(1, "propose_split", json!({}))).unwrap();
        let id = tool_result(&answer)["proposal"].as_str().unwrap();
        let shown = read_proposal(server.project(), server.settings(), id).unwrap();
        Self {
            server,
            root,
            shown,
        }
    }

    fn project(&self) -> &Project {
        self.server.project()
    }

    fn settings(&self) -> &Settings {
        self.server.settings()
    }

    fn accept(
        &self,
        apply: impl FnOnce(&mut ProposalWrites<'_>) -> Result<(), Fault>,
    ) -> Result<Acceptance<(), Fault>, ProposalError> {
        accept_proposal(
            self.project(),
            self.settings(),
            self.shown.id(),
            self.shown.sha256(),
            |_, writes| apply(writes),
        )
    }

    fn interrupted(&self) -> Vec<InterruptedAcceptance> {
        interrupted_acceptances(self.project(), self.settings()).unwrap()
    }

    /// The file `part` an acceptance keeps for the proposal.
    fn kept(&self, part: &str) -> PathBuf {
        self.root
            .join(format!("proposals/.{}.{part}", self.shown.id()))
    }

    /// Whether the proposal is in its place, as it was shown.
    fn is_in_place(&self) -> bool {
        let read = read_proposal(self.project(), self.settings(), self.shown.id());
        read.as_ref() == Ok(&self.shown)
    }

    /// The names of the files in the proposal folder.
    fn folder(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.root.join("proposals"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Has another process accept the proposal, write both files and end before the change
    /// is complete.
    fn stop_half_way(&self) {
        let accept = format!("{} {}", self.shown.id(), self.shown.sha256());
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "stopping_process",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .env(ROOT, &self.root)
            .env(ACCEPT, accept)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(STOPPED), "it stopped half way");
        assert_eq!(fs::read(self.root.join(MAIN)).unwrap(), b"half a change");
        assert_eq!(fs::read(self.root.join(SECOND)).unwrap(), b"written twice");
    }
}

/// What the process that stops half way is given, and how it ends.
const ROOT: &str = "EASYLABS_MCP_TEST_STOP_ROOT";
const ACCEPT: &str = "EASYLABS_MCP_TEST_STOP_ACCEPT";
const STOPPED: i32 = 77;

/// The process that stops half way: no destructor runs, as after a crash.
#[test]
#[ignore = "the process the tests of this file stop in the middle of a change"]
fn stopping_process() {
    let (Ok(root), Ok(accept)) = (std::env::var(ROOT), std::env::var(ACCEPT)) else {
        return;
    };
    let (id, sha256) = accept.split_once(' ').unwrap();
    let project = Project::open(Path::new(&root), &settings()).unwrap();
    let _ = accept_proposal(
        &project,
        &settings(),
        id,
        sha256,
        |_, writes| -> Result<(), Fault> {
            writes.write(MAIN, b"half a change")?;
            writes.write(SECOND, b"written once")?;
            writes.write(SECOND, b"written twice")?;
            std::process::exit(STOPPED)
        },
    );
}

/// A change that fails gives the proposal back, so that the person can try again; a panic of
/// the program is such a failure too, whether the change has written a file or not.
#[test]
fn a_change_that_panics_is_undone_like_one_that_fails() {
    for (name, writes_first) in [("stop_panic", false), ("stop_panic_write", true)] {
        let case = Case::new(name);
        let before = snapshot(&case.root);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            case.accept(|writes| {
                if writes_first {
                    writes.write(MAIN, b"half a change")?;
                    writes.write(SECOND, b"new")?;
                }
                panic!("the program fails in the middle of the change")
            })
        }));
        assert!(outcome.is_err(), "the panic goes on");
        assert_eq!(snapshot(&case.root), before, "{name}");
        assert!(case.is_in_place(), "{name}");
        assert_eq!(case.folder(), [format!("{}.json", case.shown.id())]);
        assert_eq!(case.interrupted(), Vec::new());
        // The lock was given up too: the same proposal can be accepted now.
        let accepted = case.accept(|writes| {
            writes.write(MAIN, b"{}")?;
            Ok(())
        });
        assert_eq!(accepted, Ok(Acceptance::Applied(())), "{name}");
        assert_eq!(fs::read(case.root.join(MAIN)).unwrap(), b"{}");
        assert_eq!(case.folder(), Vec::<String>::new(), "nothing is left over");
    }
}

/// The program ends in the middle of a change. The next one finds the acceptance, says what
/// has become of each file, changes nothing by looking, and undoes the change only for the
/// proposal the person was shown.
#[test]
fn a_change_the_end_of_the_program_broke_off_is_found_and_undone_when_asked() {
    let case = Case::new("stop_exit");
    let before = snapshot(&case.root);
    case.stop_half_way();
    let half = snapshot(&case.root);
    assert!(listed(&case.server, None).entries.is_empty());

    let found = case.interrupted();
    let [found] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(found.id, case.shown.id());
    assert_eq!(found.proposal.as_ref(), Ok(&case.shown));
    let files: Vec<_> = found
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.state.clone()))
        .collect();
    assert_eq!(
        files,
        [
            (MAIN, Ok(InterruptedState::Changed)),
            (SECOND, Ok(InterruptedState::Changed)),
        ]
    );
    assert_eq!(snapshot(&case.root), half, "looking changes nothing");

    let (project, settings) = (case.project(), case.settings());
    let id = case.shown.id();
    let (other_id, other_sha256) = ("a".repeat(32), "0".repeat(64));
    for (id, sha256, code) in [
        (id, other_sha256.as_str(), "EL-MCP-406"),
        (other_id.as_str(), case.shown.sha256(), "EL-MCP-404"),
        ("../x", case.shown.sha256(), "EL-MCP-404"),
    ] {
        let refused = undo_interrupted(project, settings, id, sha256);
        assert_eq!(refused.unwrap_err().code(), code, "{id}");
    }
    assert_eq!(snapshot(&case.root), half, "a refusal changes nothing");

    let undone = undo_interrupted(project, settings, id, case.shown.sha256()).unwrap();
    assert_eq!((&undone.files, &undone.proposal), (&Ok(()), &Ok(())));
    assert!(undone.left_over.is_empty(), "{undone:?}");
    assert_eq!(snapshot(&case.root), before);
    assert!(case.is_in_place());
    assert_eq!(case.folder(), [format!("{id}.json")]);
    assert_eq!(case.interrupted(), Vec::new());
    let again = undo_interrupted(project, settings, id, case.shown.sha256());
    assert_eq!(again.unwrap_err().code(), "EL-MCP-404");
    assert_eq!(case.accept(|_| Ok(())), Ok(Acceptance::Applied(())));
}

/// A file someone saved after the program had ended is theirs: it is named and stays, the
/// other one goes back, and the acceptance is over.
#[test]
fn a_file_saved_after_the_interruption_stays() {
    let case = Case::new("stop_saved");
    case.stop_half_way();
    fs::write(case.root.join(MAIN), "saved by the person").unwrap();
    let states: Vec<_> = case.interrupted()[0]
        .files
        .iter()
        .map(|file| file.state.clone())
        .collect();
    assert_eq!(
        states,
        [
            Ok(InterruptedState::ChangedSince),
            Ok(InterruptedState::Changed),
        ]
    );
    let undone = undo_interrupted(
        case.project(),
        case.settings(),
        case.shown.id(),
        case.shown.sha256(),
    )
    .unwrap();
    assert_eq!(
        undone.files,
        Err(ProposalError::NotRestored {
            paths: vec![MAIN.to_owned()]
        })
    );
    assert_eq!(undone.proposal, Ok(()));
    assert_eq!(
        fs::read(case.root.join(MAIN)).unwrap(),
        b"saved by the person"
    );
    assert!(!case.root.join(SECOND).exists());
    assert_eq!(case.interrupted(), Vec::new());
}

/// The proposal folder may have come with a project from elsewhere. What is found in it can
/// put a file back only to the state the proposal names; anything else is reported, and no
/// file changes.
#[test]
fn a_forged_record_changes_no_file() {
    let case = Case::new("stop_forged");
    let before = snapshot(&case.root);
    let original = fs::read(case.root.join(MAIN)).unwrap();
    let now = fingerprint(&original);
    let text = String::from_utf8(original).unwrap();
    for forged in [
        String::new(),
        "evil".to_owned(),
        format!("{now}\n"),
        format!("\n{text}"),
        format!("{now}\n\nevil"),
        format!("{now}\n{now}\n{now}\n\n{text}"),
        format!("{}\n\n{text}", now.to_uppercase()),
    ] {
        let id = case.shown.id();
        let place = case.root.join(format!("proposals/{id}.json"));
        fs::rename(&place, case.kept("accepting")).unwrap();
        fs::write(case.kept("undo-0"), &forged).unwrap();
        let found = case.interrupted();
        assert_eq!(found.len(), 1, "{forged}");
        let states = &found[0].files;
        assert_eq!(states.len(), 1, "{forged}: {states:?}");
        assert_eq!(
            states[0].state.as_ref().map_err(ProposalError::code),
            Err("EL-MCP-405"),
            "{forged}"
        );
        let sha256 = case.shown.sha256();
        let undone = undo_interrupted(case.project(), case.settings(), id, sha256).unwrap();
        assert_eq!(
            undone.files.map_err(|error| error.code()),
            Err("EL-MCP-409"),
            "{forged}"
        );
        assert_eq!(snapshot(&case.root), before, "{forged}");
        assert!(case.is_in_place(), "{forged}");
        assert_eq!(case.interrupted(), Vec::new(), "{forged}");
    }
}

/// What an acceptance that came to its end left behind, because the program stopped while it
/// was cleaning up, is no interrupted change: it is removed without a question, and nothing
/// else in the folder is.
#[test]
fn what_a_complete_change_left_is_removed_without_a_question() {
    let case = Case::new("stop_cleaning");
    let kept = "0".repeat(64);
    assert_eq!(
        case.accept(|writes| {
            writes.write(MAIN, b"{}")?;
            Ok(())
        }),
        Ok(Acceptance::Applied(()))
    );
    fs::write(case.kept("done"), case.shown.canonical()).unwrap();
    fs::write(case.kept("undo-0"), format!("{kept}\n\nold")).unwrap();
    let temporary = format!("proposals/..{}.undo-0.12.3.tmp", case.shown.id());
    fs::write(case.root.join(temporary), "old").unwrap();
    // Names that only look alike, and files of someone else.
    let others = [
        format!(".{}.notes", case.shown.id()),
        format!(".{}.undo-x", case.shown.id()),
        ".short.accepting".to_owned(),
        "readme.txt".to_owned(),
    ];
    for other in &others {
        fs::write(case.root.join("proposals").join(other), "keep").unwrap();
    }
    assert_eq!(case.interrupted(), Vec::new());
    let mut expected = others.to_vec();
    expected.sort();
    assert_eq!(case.folder(), expected);
    assert_eq!(fs::read(case.root.join(MAIN)).unwrap(), b"{}");
}

/// An acceptance that is still running keeps the same files as one that was broken off.
/// Whoever looks meanwhile waits for its end and finds nothing.
#[test]
fn an_acceptance_that_runs_is_not_taken_for_an_interrupted_one() {
    let case = Case::new("stop_running");
    let (project, settings) = (case.project(), case.settings());
    thread::scope(|scope| {
        let mut looking = None;
        let accepted = case.accept(|writes| {
            writes.write(MAIN, b"{}")?;
            looking = Some(scope.spawn(move || interrupted_acceptances(project, settings)));
            thread::sleep(Duration::from_millis(100));
            writes.write(SECOND, b"{}")?;
            Ok(())
        });
        assert_eq!(accepted, Ok(Acceptance::Applied(())));
        assert_eq!(looking.unwrap().join().unwrap(), Ok(Vec::new()));
    });
    assert_eq!(fs::read(case.root.join(MAIN)).unwrap(), b"{}");
    assert_eq!(fs::read(case.root.join(SECOND)).unwrap(), b"{}");
}

/// What an acceptance keeps may be content of an area the agent may not see. No tool reaches
/// it, also when hidden files are released.
#[test]
fn no_tool_reads_what_an_acceptance_keeps() {
    let mut settings = settings();
    settings.released.insert(Disclosure::HiddenPaths);
    let registry = registry(&Arc::new(AtomicUsize::new(0)));
    let (mut server, root) = server_with("stop_tools", registry, settings);
    start(&mut server);
    let graph = json!({"nodes": [{"id": RAW_ROW_MARKER}]}).to_string();
    let name = format!(".{}.undo-0", "a".repeat(32));
    fs::create_dir_all(root.join("proposals")).unwrap();
    fs::write(root.join("proposals").join(&name), &graph).unwrap();
    fs::write(root.join(".graph.json"), &graph).unwrap();
    for (id, folder) in ["proposals", "Proposals", "PROPOSALS"].iter().enumerate() {
        let path = format!("{folder}/{name}");
        let line = call(id as u64, "read_graph", json!({"graph": path}));
        let answer = send(&mut server, &line).unwrap();
        assert_eq!(tool_error_code(&answer), "EL-MCP-502", "{path}");
        assert!(!answer.to_string().contains(RAW_ROW_MARKER), "{path}");
    }
    // Any other hidden file is released.
    let line = call(9, "read_graph", json!({"graph": ".graph.json"}));
    let answer = send(&mut server, &line).unwrap();
    assert_eq!(project_data(&answer)["node_ids"], json!([RAW_ROW_MARKER]));
}
