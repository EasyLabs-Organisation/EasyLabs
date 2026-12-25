//! Every combination of the files of a run, as the command line shows it: a run of the real
//! worker in three segments, then for each combination a copy of its folder with changed
//! files (the cases of the core, `easylabs-core/tests/common/run_cases.rs`). `runs`, `show` and
//! `resume` must each give the state of the one table of the core.

#[path = "../../easylabs-core/tests/common/run_cases.rs"]
mod run_cases;

use easylabs_ir::{JsonFile, RunManifest, fingerprint};
use run_cases::{
    Case, Expected, Lock, Manifest, Source, copy_folder, every_case, hold, make, named, snapshot,
};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The longest time one call of `easylabs` may take; past it the call is ended and the
/// test fails.
const CALL_LIMIT: Duration = Duration::from_secs(600);

/// A folder of its own for the test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("easylabs-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn worker() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_easylabs"))
        .with_file_name(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
    assert!(
        program.is_file(),
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker`",
        program.display()
    );
    program
}

/// Runs `easylabs` with `arguments` and the settings folder `home`, at most [`CALL_LIMIT`].
fn easylabs(home: &Path, arguments: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .env("EASYLABS_HOME", home)
        .env("EASYLABS_WORKER", worker())
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        bytes
    });
    let err = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = err.read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + CALL_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("easylabs {arguments:?} did not end within {CALL_LIMIT:?} and was ended");
        }
        thread::sleep(Duration::from_millis(2));
    };
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs `easylabs` and expects it to succeed; returns what it wrote.
fn ok(home: &Path, arguments: &[&str]) -> String {
    let output = easylabs(home, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {}\n{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

fn state_name(expected: Expected) -> &'static str {
    match expected {
        Expected::Unlisted => "not listed",
        Expected::Running => "running",
        Expected::Interrupted { .. } => "interrupted",
        Expected::Cancelled { .. } => "paused",
        Expected::Finished => "finished",
        Expected::Damaged => "damaged",
    }
}

/// How many combinations lie in one project, where one call of `runs` lists them.
const IN_ONE_PROJECT: usize = 48;

/// What stands for the name of a run in an answer and in its files.
const RUN: &str = "<run>";

/// What `easylabs` wrote about a run, with [`RUN`] for its name, and its exit code.
#[derive(Debug, Clone)]
struct Answer {
    code: Option<i32>,
    out: String,
    err: String,
}

/// The answers to `show` and then to `resume`, and whether the run was the same after them.
#[derive(Debug, Clone)]
struct Answers {
    shown: Answer,
    resumed: Answer,
    unchanged: bool,
}

/// The combinations under test, in a project of their own for every [`IN_ONE_PROJECT`].
///
/// Some combinations make the same files, as when the last checkpoint is to be changed and the
/// log records none. The program is asked about the same files once, and its answers are held
/// against what the table says of each of these combinations.
struct Table {
    scratch: Scratch,
    source: Source,
    /// The answers so far, by the files they are about ([`Table::files_of`]).
    answers: Mutex<HashMap<String, Answers>>,
}

/// Asks `easylabs`, with the settings folder `home`, for `command` about the run `name` of
/// `project`.
fn ask(home: &Path, project: &Path, name: &str, command: &str) -> Answer {
    let arguments = [
        command,
        "--project",
        project.to_str().unwrap(),
        "--run",
        name,
    ];
    let output = easylabs(home, &arguments);
    let said = |bytes: &[u8]| text(bytes).replace(name, RUN);
    Answer {
        code: output.status.code(),
        out: said(&output.stdout),
        err: said(&output.stderr),
    }
}

impl Table {
    /// A checksum of `files`, those of the run `name`, that is the same for the same files of
    /// a run with another name: the name, and the fingerprint of the record of the run, which
    /// the name changes, are left out. Files that differ in anything else differ here.
    fn files_of(&self, name: &str, files: &[(String, Vec<u8>)]) -> String {
        let manifest = fs::read(self.source.stopped.join("manifest.json")).unwrap();
        let mut manifest = RunManifest::from_json(&manifest).unwrap();
        manifest.run_id = name.to_owned();
        let record = manifest.record_fingerprint().unwrap();
        let mut sums = String::new();
        for (file, bytes) in files {
            let sum = match std::str::from_utf8(bytes) {
                Ok(text) => {
                    let text = text.replace(name, RUN).replace(&record, "<record>");
                    // A start that pins another record differs from it in the first digit.
                    fingerprint(text.replace(&record[1..], "<other>").as_bytes())
                }
                Err(_) => fingerprint(bytes),
            };
            sums.push_str(&format!("{file} {sum}\n"));
        }
        fingerprint(sums.as_bytes())
    }

    /// The answers about the run `name` of `project`, whose lock is `lock`.
    fn answers(&self, home: &Path, project: &Path, name: &str, lock: Lock) -> Answers {
        let folder = project.join("runs").join(name);
        let before = snapshot(&folder);
        let files = format!("{lock:?} {}", self.files_of(name, &before));
        let known = self.answers.lock().unwrap().get(&files).cloned();
        known.unwrap_or_else(|| {
            let answers = Answers {
                shown: ask(home, project, name, "show"),
                resumed: ask(home, project, name, "resume"),
                unchanged: snapshot(&folder) == before,
            };
            self.answers.lock().unwrap().insert(files, answers.clone());
            answers
        })
    }

    /// Makes the runs of `cases` in a project of their own, the one with the number `number`,
    /// and holds what the command line says about each against the table. The project has a
    /// settings folder of its own too, so that nothing is shared with the ones beside it.
    fn check(&self, number: usize, cases: &[Case]) {
        let home = self.scratch.path(&format!("home-{number}"));
        let project = self.scratch.path(&format!("table-{number}"));
        let project_text = project.to_str().unwrap();
        ok(&home, &["new", "--folder", project_text]);
        let mut made: Vec<(String, Case, Expected)> = Vec::new();
        for (index, case) in cases.iter().enumerate() {
            let name = format!("run-c{number:02}-{index:02}");
            let expected = make(*case, &self.source, &project, &name);
            made.push((name, *case, expected));
        }
        let mut locks = Vec::new();
        for (name, case, _) in &made {
            if case.lock == Lock::Held {
                locks.push(hold(&project.join("runs").join(name)));
            }
        }
        let listed = ok(&home, &["runs", "--project", project_text]);
        for (name, case, expected) in &made {
            assert_listed(&listed, name, *case, *expected);
        }
        for (name, case, expected) in &made {
            let answers = self.answers(&home, &project, name, case.lock);
            assert_shown(&answers.shown, *case, *expected);
            assert_resumed(&answers, *case, *expected);
        }
        drop(locks);
    }
}

/// Fails unless `listed`, the list of the runs, gives the run `name` the state `expected`.
fn assert_listed(listed: &str, name: &str, case: Case, expected: Expected) {
    let what = named(case);
    let mut lines = listed.lines().skip_while(|line| !line.starts_with(name));
    // A folder that holds no run is not listed.
    if expected == Expected::Unlisted {
        assert!(lines.next().is_none(), "{what}: listed: {listed}");
        return;
    }
    let line = lines
        .next()
        .unwrap_or_else(|| panic!("{what}: not listed: {listed}"));
    let state = state_name(expected);
    assert!(
        line.starts_with(&format!("{name}  {state}  ")),
        "{what}: {line}\n{listed}"
    );
    let damaged = lines
        .take_while(|line| line.starts_with("    "))
        .any(|line| line.starts_with("    damaged, EL-"));
    assert_eq!(damaged, expected == Expected::Damaged, "{what}: {listed}");
}

/// Fails unless `shown`, the answer to `show`, tells of a run in the state `expected`.
fn assert_shown(shown: &Answer, case: Case, expected: Expected) {
    let what = named(case);
    let Answer { code, out, err } = shown;
    // A folder that holds no run has no details either.
    if expected == Expected::Unlisted {
        assert_ne!(*code, Some(0), "{what}");
        assert!(err.contains("error EL-CORE-006"), "{what}: {err}");
        return;
    }
    let readable = expected != Expected::Damaged && case.manifest != Manifest::Missing;
    assert_eq!(*code == Some(0), readable, "{what}: {err}");
    if readable {
        let state = state_name(expected);
        assert!(
            out.starts_with(&format!("{RUN}  {state}  ")),
            "{what}: {out}"
        );
        assert_eq!(
            out.contains("    finished after 30 steps"),
            expected == Expected::Finished,
            "{what}: {out}"
        );
    } else {
        assert!(err.contains("error EL-"), "{what}");
    }
}

/// Fails unless the answer to `resume` is that of a run in the state `expected`: it went on
/// from the step the table names, or was refused and stayed as it was.
fn assert_resumed(answers: &Answers, case: Case, expected: Expected) {
    let what = named(case);
    let Answer { code, out, err } = &answers.resumed;
    match (expected.resumes_from(), case.lock) {
        (Some(from), Lock::Free) => {
            assert_eq!(*code, Some(0), "{what}: {out}\n{err}");
            let start = if from == 0 {
                format!("run {RUN} started on ")
            } else {
                format!("run {RUN} continues from step {from} on ")
            };
            assert!(out.starts_with(&start), "{what}: {out}");
            assert!(out.contains("finished after 30 steps"), "{what}: {out}");
        }
        _ => {
            assert_eq!(*code, Some(1), "{what}: {out}\n{err}");
            let refused = match (case.lock, expected) {
                (Lock::Held, _) => "error EL-CORE-005",
                (Lock::Free, Expected::Finished) => "error EL-CORE-007",
                _ => "error EL-",
            };
            assert!(err.contains(refused), "{what}: {err}");
            assert!(answers.unchanged, "{what}: the refusal changed the run");
        }
    }
}

/// How many projects are tested at the same time: as many as `RUST_TEST_THREADS` says, as this
/// is the only test of the program, otherwise as many as the computer has processors.
fn at_once() -> usize {
    let said = std::env::var("RUST_TEST_THREADS").ok();
    let many = said.map(|said| said.parse::<NonZeroUsize>().unwrap());
    many.or(thread::available_parallelism().ok())
        .map_or(1, NonZeroUsize::get)
}

#[test]
fn every_combination_of_the_files_of_a_run_has_the_state_of_the_one_table_on_the_command_line() {
    let scratch = Scratch::new("state-table");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let started = ok(&home, &["run", "--project", lab_text, "--stop-after", "10"]);
    let run = started
        .lines()
        .find(|line| line.starts_with("run "))
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap()
        .to_owned();
    let resume = |stop: Option<&str>| {
        let mut arguments = vec!["resume", "--project", lab_text, "--run", &run];
        if let Some(stop) = stop {
            arguments.extend(["--stop-after", stop]);
        }
        ok(&home, &arguments);
    };
    resume(Some("20"));
    let run_folder = lab.join("runs").join(&run);
    let source = Source {
        stopped: scratch.path("source/stopped"),
        finished: scratch.path("source/finished"),
    };
    copy_folder(&run_folder, &source.stopped);
    resume(None);
    copy_folder(&run_folder, &source.finished);

    let table = Table {
        scratch,
        source,
        answers: Mutex::new(HashMap::new()),
    };
    let cases = every_case();
    let parts: Vec<&[Case]> = cases.chunks(IN_ONE_PROJECT).collect();
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..at_once() {
            scope.spawn(|| {
                loop {
                    let number = next.fetch_add(1, Ordering::Relaxed);
                    let Some(part) = parts.get(number) else {
                        break;
                    };
                    table.check(number, part);
                }
            });
        }
    });
    let asked = table.answers.lock().unwrap().len();
    println!("{} combinations, {asked} different runs", cases.len());
}
