//! The command line from the outside: the program `easylabs` with the real worker.
//!
//! The worker is the program `easylabs-worker` next to `easylabs`; `cargo test --workspace`
//! builds it. Each test keeps its settings and projects in a folder of its own.

#[path = "../../easylabs-blocks/tests/common/by_hand.rs"]
mod by_hand;

use by_hand::write_blocks;
use easylabs_ir::{
    BlockId, BlockUse, JsonFile, LoraSpec, LoraTarget, ParamValue, Recipe, StartWeights,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

/// The longest time one call of `easylabs` may take; past it the call is ended (its worker
/// ends with it, under the cap of its core) and the test fails.
const CALL_LIMIT: Duration = Duration::from_secs(600);

/// A folder of its own for one test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-cli-{name}-{}-{}",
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
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker` \
         (`cargo test --workspace` builds it)",
        program.display()
    );
    program
}

/// Whoever calls `easylabs` from everywhere has a link to it in a folder of the search path. The
/// worker lies beside the program, not beside the link.
#[cfg(unix)]
#[test]
fn called_through_a_link_it_finds_the_worker_beside_itself() {
    let _ = worker();
    let scratch = Scratch::new("link");
    let link = scratch.path("easylabs");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_easylabs"), &link).unwrap();
    let mut command = Command::new(&link);
    command
        .env("EASYLABS_HOME", scratch.path("home"))
        .env_remove("EASYLABS_WORKER");
    let output = easylabs_with(command, None, &["devices"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Runs `easylabs` with `arguments` and the settings folder `home`, at most [`CALL_LIMIT`].
fn easylabs(home: &Path, arguments: &[&str]) -> Output {
    easylabs_in(None, home, arguments)
}

/// Runs `easylabs` like [`easylabs`], in the working folder `folder` if one is given.
fn easylabs_in(folder: Option<&Path>, home: &Path, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs"));
    command
        .env("EASYLABS_HOME", home)
        .env("EASYLABS_WORKER", worker());
    easylabs_with(command, folder, arguments)
}

/// Runs `command`, a call of `easylabs` with its environment, with `arguments` in the
/// working folder `folder` if one is given, at most [`CALL_LIMIT`].
fn easylabs_with(mut command: Command, folder: Option<&Path>, arguments: &[&str]) -> Output {
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let mut child = command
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
        thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs `easylabs` and expects it to succeed; returns what it wrote.
fn ok(home: &Path, arguments: &[&str]) -> String {
    let output = easylabs(home, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {:?}\n{}\n{}",
        output.status,
        stdout(&output),
        stderr(&output)
    );
    stdout(&output)
}

#[test]
fn a_run_started_from_another_one_says_so() {
    let scratch = Scratch::new("start");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let project = ["--project", lab.to_str().unwrap()];
    let call = |command: &[&str]| {
        ok(
            &home,
            &[&command[..1], &project[..], &command[1..]].concat(),
        )
    };
    ok(&home, &["new", "--folder", project[1], "--name", "start"]);
    let first = run_id(&call(&["run", "--stop-after", "2"]));
    // The recipe, started from the run just made.
    let recipe = fs::read_to_string(lab.join("recipes/default.json")).unwrap();
    let open = recipe.find('{').unwrap() + 1;
    let started = format!(
        "{}\n  \"start\": {{ \"from\": \"run\", \"run\": \"{first}\" }},{}",
        &recipe[..open],
        &recipe[open..]
    );
    fs::write(lab.join("recipes/start.json"), started).unwrap();
    let recipe = ["--recipe", "recipes/start.json"];
    let text = call(&["check", recipe[0], recipe[1]]);
    assert!(text.contains("is ready to run"), "{text}");
    let text = call(&["run", recipe[0], recipe[1], "--stop-after", "1"]);
    assert!(text.contains("trains "), "{text}");
    let text = call(&["show", "--run", &run_id(&text)]);
    assert!(
        text.contains(&format!("starts from: the run {first} after step 2")),
        "{text}"
    );
}

#[test]
fn a_run_with_an_adapter_says_what_it_trains_from_the_check_to_the_export() {
    let scratch = Scratch::new("adapter");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let project = ["--project", lab.to_str().unwrap()];
    let call = |command: &[&str]| {
        ok(
            &home,
            &[&command[..1], &project[..], &command[1..]].concat(),
        )
    };
    ok(&home, &["new", "--folder", project[1], "--name", "adapter"]);
    let first = run_id(&call(&["run", "--stop-after", "1"]));
    let bytes = fs::read(lab.join("recipes/default.json")).unwrap();
    let mut recipe = Recipe::from_json(&bytes).unwrap();
    recipe.start = Some(StartWeights::Run {
        run: first,
        step: None,
    });
    recipe.adapter = Some(LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "hidden/weight".to_owned(),
            block: None,
        }],
    });
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    fs::write(lab.join("recipes/adapter.json"), recipe.to_json().unwrap()).unwrap();
    let recipe = ["--recipe", "recipes/adapter.json"];
    // The layer `hidden` of the template takes 32 numbers and gives 64.
    let text = call(&["check", recipe[0], recipe[1]]);
    for said in [
        "model: trains 192 of ",
        "an adapter of rank 2 with alpha 4;",
        "hidden/weight  32 x 64  192 numbers",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }
    let run = run_id(&call(&["run", recipe[0], recipe[1]]));
    let text = call(&["show", "--run", &run]);
    let file = "adapter: files/part1/adapter.safetensors";
    // Once in the record of the run and once among its events.
    assert_eq!(text.matches(file).count(), 2, "{text}");
    assert!(text.contains("an adapter of rank 2"), "{text}");
    let out = scratch.path("export");
    let text = call(&["export", "--run", &run, "--to", out.to_str().unwrap()]);
    assert!(
        text.contains("the adapter of rank 2 is computed into the weights of 1 matrices"),
        "{text}"
    );
    assert!(out.join("adapter.safetensors").is_file());
}

#[test]
fn the_models_of_a_project_are_listed_and_only_an_installed_one_is_taken() {
    let scratch = Scratch::new("models");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text, "--name", "models"]);
    let text = ok(&home, &["models", "--project", lab_text]);
    assert!(text.contains("the project holds no models yet"), "{text}");
    // A folder nobody installed anything in, however it is named.
    let folder = scratch.path("library/installed/model.tiny/files");
    fs::create_dir_all(&folder).unwrap();
    let from = folder.to_str().unwrap();
    let arguments = ["take-model", "--project", lab_text, "--from", from];
    let output = easylabs(&home, &arguments);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("error EL-COMP-60"), "{said}");
    // The list as a model that was taken leaves it.
    let listed = "schema_version = 1\n\n[[models]]\nname = \"tiny\"\n\
                  source = \"https://example.org/tiny\"\nrevision = \"rev7\"\n\n\
                  [[models.files]]\npath = \"config.json\"\n";
    let listed = format!("{listed}sha256 = \"{}\"\nbytes = 12\n", "0".repeat(64));
    fs::write(lab.join("models.lock.toml"), listed).unwrap();
    let text = ok(&home, &["models", "--project", lab_text]);
    assert!(
        text.contains("tiny  1 files, 12 bytes  https://example.org/tiny at rev7"),
        "{text}"
    );
}

/// The names in the folder `runs` of the project `lab`, sorted.
fn runs_in(lab: &Path) -> Vec<String> {
    let entries = fs::read_dir(lab.join("runs")).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

#[test]
fn a_run_is_deleted_by_its_name_and_what_needed_it_is_told() {
    let scratch = Scratch::new("remove-run");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let project = ["--project", lab.to_str().unwrap()];
    ok(&home, &["new", "--folder", project[1], "--name", "remove"]);
    let run = ["run", project[0], project[1], "--stop-after", "1"];
    let (first, second) = (run_id(&ok(&home, &run)), run_id(&ok(&home, &run)));
    let bytes = fs::read(lab.join("recipes/default.json")).unwrap();
    let mut recipe = Recipe::from_json(&bytes).unwrap();
    recipe.start = Some(StartWeights::Run {
        run: first.clone(),
        step: None,
    });
    fs::write(lab.join("recipes/start.json"), recipe.to_json().unwrap()).unwrap();
    let from_first = ["--recipe", "recipes/start.json"];
    let third = run_id(&ok(&home, &[&run[..], &from_first[..]].concat()));

    let text = ok(&home, &["remove-run", &first, project[0], project[1]]);
    assert!(
        text.contains(&format!("deleted the run {first} (")),
        "{text}"
    );
    assert!(
        text.contains("begin with it and need another start: recipes/start.json"),
        "{text}"
    );
    let built_on = format!("which data they learned from first is no longer known: {third}\n");
    assert!(text.contains(&built_on), "{text}");
    assert_eq!(runs_in(&lab), [second.as_str(), third.as_str()]);
    assert_eq!(
        fs::read(lab.join("recipes/default.json")).unwrap(),
        bytes,
        "the recipes stay"
    );

    // In the folder of the project nobody has to name it.
    let output = easylabs_in(Some(&lab), &home, &["remove-run", &second]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("deleted the run"), "{text}");
    assert!(!text.contains("start.json"), "{text}");
    assert!(!text.contains("build on it"), "{text}");
    assert_eq!(runs_in(&lab), [third.as_str()]);
}

/// Nothing of a run goes that is refused, and neither does anything for a name no run has.
#[test]
fn a_run_that_is_used_or_holds_something_else_is_not_deleted() {
    let scratch = Scratch::new("remove-run-refused");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let project = ["--project", lab.to_str().unwrap()];
    ok(&home, &["new", "--folder", project[1], "--name", "refused"]);
    // A damaged run is one all the same.
    let folder = lab.join("runs/run-1");
    fs::create_dir_all(&folder).unwrap();
    for file in ["run.lock", "manifest.json", "notes.txt"] {
        fs::write(folder.join(file), "{").unwrap();
    }
    let refused = |name: &str, code: &str| {
        let output = easylabs(&home, &["remove-run", name, project[0], project[1]]);
        let said = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{name}: {said}");
        assert!(said.contains(&format!("error {code}: ")), "{name}: {said}");
        assert_eq!(runs_in(&lab), ["run-1"], "{name}");
        said
    };
    let said = refused("run-1", "EL-CORE-193");
    assert!(said.contains("\"runs/run-1/notes.txt\""), "{said}");
    fs::remove_file(folder.join("notes.txt")).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(folder.join("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    refused("run-1", "EL-CORE-005");
    lock.unlock().unwrap();
    drop(lock);
    for name in ["run-2", "RUN-1", "../runs/run-1", ""] {
        refused(name, "EL-CORE-006");
    }
    assert!(folder.join("manifest.json").is_file());

    // Without a name the line itself is wrong.
    let output = easylabs(&home, &["remove-run", project[0], project[1]]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    ok(&home, &["remove-run", "run-1", project[0], project[1]]);
    assert_eq!(runs_in(&lab), Vec::<String>::new());
}

/// The name of the run a `run` command started.
fn run_id(text: &str) -> String {
    let line = text.lines().find(|line| line.starts_with("run ")).unwrap();
    line.split_whitespace().nth(1).unwrap().to_owned()
}

#[test]
fn the_help_lists_every_command_and_a_wrong_line_is_refused() {
    let scratch = Scratch::new("help");
    let home = scratch.path("home");
    let text = ok(&home, &[]);
    for command in [
        "new",
        "check",
        "run",
        "resume",
        "runs",
        "remove-run",
        "try",
        "devices",
        "blocks",
        "block",
        "make-block",
        "make-variant",
        "discard-variant",
        "take-blocks",
        "import",
        "export",
        "models",
        "take-model",
        "mcp",
        "agents",
        "open-to-agents",
        "close-to-agents",
        "data-import",
        "data-hold-out",
        "data-remove",
    ] {
        assert!(text.contains(&format!("  {command} ")), "{text}");
    }
    let text = ok(&home, &["resume", "--help"]);
    assert!(text.contains("--run <text>"), "{text}");
    assert!(text.contains("(required)"), "{text}");
    let text = ok(&home, &["remove-run", "--help"]);
    assert!(
        text.contains("remove-run [--project <path>] <run>"),
        "{text}"
    );
    let output = easylabs(&home, &["fly"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("there is no command \"fly\""),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_version_is_told_in_one_line() {
    let scratch = Scratch::new("version");
    let home = scratch.path("home");
    let line = format!("easylabs {}", env!("CARGO_PKG_VERSION"));
    for asked in ["--version", "-V"] {
        assert_eq!(ok(&home, &[asked]).trim_end(), line);
    }
    let output = easylabs(&home, &["--version", "run"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(!home.exists(), "asking for the version writes nothing");
}

#[test]
fn a_project_is_made_checked_run_stopped_resumed_and_shown() {
    let scratch = Scratch::new("walk");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    let text = ok(&home, &["new", "--folder", lab_text, "--name", "walk"]);
    assert!(text.contains("made the project \"walk\""), "{text}");
    // A path is shown as people write it, without the prefix Windows uses inside.
    assert!(!text.contains(r"\\?\"), "{text}");
    let text = ok(&home, &["check", "--project", lab_text]);
    assert!(
        text.contains("recipes/default.json is ready to run"),
        "{text}"
    );
    assert!(text.contains("device: CPU (Burn Flex)"), "{text}");
    let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "10"]);
    assert!(text.contains("step 10/30"), "{text}");
    assert!(!text.contains("step 11/30"), "{text}");
    assert!(text.contains("paused after 10 steps"), "{text}");
    let run = run_id(&text);
    // The hint names every argument the command needs. A folder with blank space in its path
    // (the temporary folder of an account named "First Last", say) is quoted, so that the
    // line can be copied.
    let typed = if lab_text.contains(char::is_whitespace) {
        format!("\"{lab_text}\"")
    } else {
        lab_text.to_owned()
    };
    assert!(
        text.contains(&format!("easylabs resume --project {typed} --run {run}")),
        "{text}"
    );
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(
        text.contains(&format!("{run}  paused  10/30 steps")),
        "{text}"
    );
    let text = ok(&home, &["resume", "--project", lab_text, "--run", &run]);
    assert!(text.contains("continues from step 10"), "{text}");
    assert!(text.contains("finished after 30 steps"), "{text}");
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(
        text.contains(&format!("{run}  finished  30/30 steps")),
        "{text}"
    );
    let text = ok(&home, &["show", "--project", lab_text, "--run", &run]);
    assert!(
        text.contains("engine: burn 0.22.1 on CPU (Burn Flex)"),
        "{text}"
    );
    assert!(text.contains("paused after 10 steps"), "{text}");
    assert!(text.contains("started at step 10"), "{text}");
    assert!(text.contains("finished after 30 steps"), "{text}");
    let output = easylabs(&home, &["resume", "--project", lab_text, "--run", &run]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("error EL-CORE-007"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_command_line_shows_paths_as_typed_and_never_a_control_character() {
    let scratch = Scratch::new("typed");
    let home = scratch.path("home");
    let root = scratch.path("");
    let at = Some(root.as_path());
    // Help where a value belongs shows help and makes no folder.
    let output = easylabs_in(at, &home, &["new", "--folder", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        stdout(&output).contains("easylabs new"),
        "{}",
        stdout(&output)
    );
    assert!(!root.join("--help").exists());
    let output = easylabs_in(at, &home, &["run", "--project", "--confirm-free"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let output = easylabs_in(at, &home, &["\u{1b}[31mfly"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!stderr(&output).contains('\u{1b}'), "{:?}", stderr(&output));
    // A folder typed as a relative path is shown so.
    let made = easylabs_in(at, &home, &["new", "--folder", "lab"]);
    assert!(made.status.success(), "{}", stderr(&made));
    let text = stdout(&made);
    assert!(text.contains(" in lab from "), "{text}");
    let trusted = easylabs_in(at, &home, &["trust", "--project", "lab"]);
    assert!(trusted.status.success(), "{}", stderr(&trusted));
    assert!(
        stdout(&trusted).contains("runs in lab are"),
        "{}",
        stdout(&trusted)
    );
    // A folder that is no project is named as typed, without a prefix of the system.
    fs::create_dir_all(root.join("plain")).unwrap();
    let output = easylabs_in(at, &home, &["runs", "--project", "plain"]);
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains("EL-CORE-002"), "{error}");
    assert!(error.contains("\"plain\""), "{error}");
    assert!(!error.contains(r"\\?\"), "{error}");
    let output = easylabs(
        &home,
        &["runs", "--project", root.join("missing").to_str().unwrap()],
    );
    assert!(!stderr(&output).contains(r"\\?\"), "{}", stderr(&output));
}

/// The longest line the command line writes: a few texts of the core, each of at most
/// 8192 bytes, with the words around them.
const LONGEST_LINE: usize = 20_000;

/// Fails if a line of `output` is longer than [`LONGEST_LINE`] or holds a control
/// character other than a tab.
fn assert_lines_shown(what: &str, output: &Output) {
    for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        let text = String::from_utf8_lossy(bytes);
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            assert!(
                line.len() <= LONGEST_LINE,
                "{what}, {stream}: a line of {} bytes",
                line.len()
            );
            let control = line
                .chars()
                .find(|character| character.is_control() && *character != '\t');
            assert!(
                control.is_none(),
                "{what}, {stream}: the control character {control:?}"
            );
        }
    }
}

#[test]
fn no_line_of_the_command_line_is_unbounded_or_holds_a_control_character() {
    let scratch = Scratch::new("bounded");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    // A run whose log ends in a failure with a long message, and one whose last line is an
    // event of a kind with a name of 900 kB.
    let mut runs = Vec::new();
    for tail in [
        format!(
            "{{\"event\":\"failed\",\"step\":3,\"code\":\"EL-API-232\",\"message\":\"{}\"}}\n",
            r"m\n".repeat(300_000)
        ),
        format!("{{\"event\":\"{}\"}}\n", "u".repeat(900_000)),
    ] {
        let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "3"]);
        let run = run_id(&text);
        let events = lab.join("runs").join(&run).join("events.jsonl");
        let content = fs::read_to_string(&events).unwrap();
        let mut lines: Vec<&str> = content.lines().collect();
        if tail.contains("failed") {
            // The stop is replaced by the failure.
            lines.pop();
        }
        fs::write(&events, format!("{}\n{tail}", lines.join("\n"))).unwrap();
        runs.push(run);
    }
    let dirty = "\u{1b}[2J\r\u{7}x".repeat(2_500);
    let output = easylabs(&home, &["runs", "--project", lab_text]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_lines_shown("runs", &output);
    for run in runs.iter().chain([&dirty]) {
        for command in ["show", "resume"] {
            let output = easylabs(&home, &[command, "--project", lab_text, "--run", run]);
            assert_lines_shown(command, &output);
        }
    }
    for arguments in [
        vec!["new", "--folder", lab_text, "--name", &dirty],
        vec!["new", "--folder", &dirty],
        vec![
            "import",
            "--project",
            lab_text,
            "--file",
            &dirty,
            "--to",
            "g",
        ],
        vec!["check", "--project", lab_text, "--recipe", &dirty],
    ] {
        let output = easylabs(&home, &arguments);
        assert_lines_shown(arguments[0], &output);
    }
}

#[test]
fn a_damaged_event_log_is_reported() {
    let scratch = Scratch::new("damaged");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "3"]);
    let run = run_id(&text);
    let events = lab.join("runs").join(&run).join("events.jsonl");
    let content = fs::read_to_string(&events).unwrap();
    let mut lines: Vec<&str> = content.lines().collect();
    lines[2] = "{\"event\":\"step\",\"step\":\"three\"}";
    fs::write(&events, format!("{}\n", lines.join("\n"))).unwrap();
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(text.contains("damaged, EL-IR-"), "{text}");
    assert!(text.contains("line 3"), "{text}");
    let output = easylabs(&home, &["resume", "--project", lab_text, "--run", &run]);
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains("error EL-IR-"), "{error}");
    assert!(error.contains("line 3"), "{error}");
}

#[test]
fn a_project_of_another_user_runs_only_after_it_is_trusted() {
    let scratch = Scratch::new("trust");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&scratch.path("maker"), &["new", "--folder", lab_text]);
    let other = scratch.path("other");
    let output = easylabs(&other, &["run", "--project", lab_text]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("error EL-IR-321"),
        "{}",
        stderr(&output)
    );
    let text = ok(&other, &["trust", "--project", lab_text]);
    assert!(text.contains("runs use the learning profile"), "{text}");
    let text = ok(&other, &["run", "--project", lab_text, "--stop-after", "1"]);
    assert!(text.contains("paused after 1 steps"), "{text}");
}

#[test]
fn the_hint_after_a_cancelled_run_in_the_free_profile_names_its_confirmation() {
    let scratch = Scratch::new("free");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let file = lab.join("easylabs.toml");
    let text = fs::read_to_string(&file).unwrap();
    // The file asks for more than making the project approves.
    assert!(text.contains("safety_profile = \"standard\""), "{text}");
    fs::write(
        &file,
        text.replace("safety_profile = \"standard\"", "safety_profile = \"free\""),
    )
    .unwrap();
    let text = ok(
        &home,
        &["trust", "--project", lab_text, "--profile", "free"],
    );
    assert!(text.contains("runs use the free profile"), "{text}");
    let text = ok(
        &home,
        &[
            "run",
            "--project",
            lab_text,
            "--confirm-free",
            "--stop-after",
            "3",
        ],
    );
    assert!(text.contains("paused after 3 steps"), "{text}");
    let run = run_id(&text);
    // The hint is a command that works: a run in the free profile goes on only with a
    // confirmation of its own.
    assert!(
        text.contains(&format!(
            "easylabs resume --project {lab_text} --run {run} --confirm-free"
        )),
        "{text}"
    );
    let output = easylabs(&home, &["resume", "--project", lab_text, "--run", &run]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let text = ok(
        &home,
        &[
            "resume",
            "--project",
            lab_text,
            "--run",
            &run,
            "--confirm-free",
        ],
    );
    assert!(text.contains("finished after 30 steps"), "{text}");
}

#[test]
fn a_log_that_claims_a_finish_it_did_not_reach_is_damaged() {
    let scratch = Scratch::new("forged");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "10"]);
    let run = run_id(&text);
    let events = lab.join("runs").join(&run).join("events.jsonl");
    let content = fs::read_to_string(&events).unwrap();
    let mut lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.last(), Some(&"{\"event\":\"cancelled\",\"step\":10}"));
    *lines.last_mut().unwrap() = "{\"event\":\"finished\",\"step\":10,\"loss\":0.1}";
    fs::write(&events, format!("{}\n", lines.join("\n"))).unwrap();
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(text.contains(&format!("{run}  damaged")), "{text}");
    assert!(!text.contains("finished"), "{text}");
    assert!(text.contains("damaged, EL-IR-235"), "{text}");
    for command in ["show", "resume"] {
        let output = easylabs(&home, &[command, "--project", lab_text, "--run", &run]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        let error = stderr(&output);
        assert!(error.contains("error EL-IR-235"), "{command}: {error}");
        assert!(error.contains("plans 30 steps"), "{command}: {error}");
        assert!(
            !stdout(&output).contains("finished"),
            "{command}: {}",
            stdout(&output)
        );
    }
}

/// As with `easylabs ... | head`: whoever reads the output has gone before the first line. The
/// command does its work all the same, and a run is not lost with its reader.
#[test]
fn a_command_goes_on_when_nobody_reads_its_output_any_more() {
    let scratch = Scratch::new("unread");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let unread = |arguments: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs"))
            .args(arguments)
            .env("EASYLABS_HOME", &home)
            .env("EASYLABS_WORKER", worker())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        let said = stderr(&output);
        assert_eq!(output.status.code(), Some(0), "{arguments:?}: {said}");
        assert!(!said.contains("panicked"), "{arguments:?}: {said}");
    };
    unread(&["run", "--project", lab_text]);
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(text.contains("  finished  30/30 steps"), "{text}");
    unread(&["runs", "--project", lab_text]);
}

/// Output that somebody sent to a file on a full disk is missed, so the command says that it is
/// not whole.
#[cfg(target_os = "linux")]
#[test]
fn output_that_finds_no_room_is_told() {
    let scratch = Scratch::new("no-room");
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .args(["help", "run"])
        .env("EASYLABS_HOME", scratch.path("home"))
        .stdin(Stdio::null())
        .stdout(full)
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let said = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("could not be written"), "{said}");
    assert!(!said.contains("panicked"), "{said}");
}

#[test]
fn a_run_whose_program_is_killed_is_interrupted_and_resumed() {
    let scratch = Scratch::new("killed");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let recipe = fs::read_to_string(lab.join("recipes/default.json")).unwrap();
    let long = recipe
        .replace("\"steps\": 30", "\"steps\": 1000")
        .replace("\"checkpoint_every\": 10", "\"checkpoint_every\": 5");
    assert_ne!(long, recipe);
    fs::write(lab.join("recipes/long.json"), long).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .args([
            "run",
            "--project",
            lab_text,
            "--recipe",
            "recipes/long.json",
        ])
        .env("EASYLABS_HOME", &home)
        .env("EASYLABS_WORKER", worker())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (lines, seen) = std::sync::mpsc::channel();
    thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let deadline = Instant::now() + CALL_LIMIT;
    let mut run = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = seen.recv_timeout(left) else {
            let _ = child.kill();
            panic!("no step 12 within the limit");
        };
        if line.starts_with("run ") {
            run = Some(run_id(&line));
        }
        if line.starts_with("step 12/1000") {
            break;
        }
    }
    // The program is ended from the outside, as by a closed window or a power cut; its
    // worker ends with the cap of its core.
    child.kill().unwrap();
    child.wait().unwrap();
    let run = run.unwrap();
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(text.contains(&format!("{run}  interrupted")), "{text}");
    let saved: u64 = text
        .split("checkpoint after step ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap();
    assert!(saved >= 10, "{text}");
    let stop = (saved + 5).to_string();
    let output = easylabs(
        &home,
        &[
            "resume",
            "--project",
            lab_text,
            "--run",
            &run,
            "--stop-after",
            &stop,
        ],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        stdout(&output),
        stderr(&output)
    );
    let text = stdout(&output);
    assert!(
        text.contains(&format!("continues from step {saved}")),
        "{text}"
    );
    assert!(
        text.contains(&format!("paused after {stop} steps")),
        "{text}"
    );
    let text = ok(&home, &["runs", "--project", lab_text]);
    assert!(
        text.contains(&format!("{run}  paused  {stop}/1000 steps")),
        "{text}"
    );
}

/// Every way the folder `folder` of this machine may be written in a message.
fn machine_forms(folder: &Path) -> Vec<String> {
    let mut forms = vec![folder.display().to_string()];
    if let Ok(resolved) = fs::canonicalize(folder) {
        let text = resolved.display().to_string();
        forms.push(text.trim_start_matches(r"\\?\").to_owned());
        forms.push(text);
    }
    let forward: Vec<String> = forms.iter().map(|form| form.replace('\\', "/")).collect();
    forms.extend(forward);
    forms
        .into_iter()
        .map(|form| form.trim_end_matches(['\\', '/']).to_owned())
        .collect()
}

#[test]
fn no_message_names_a_folder_of_the_machine_the_user_did_not_type() {
    let scratch = Scratch::new("named");
    let root = scratch.path("");
    let at = Some(root.as_path());
    let home = Path::new("home");
    // The folders of this machine above the test: the folder for temporary files holds
    // the name of the user.
    let machine = machine_forms(&std::env::temp_dir());
    let refused = |output: &Output, code: &str| -> String {
        let error = stderr(output);
        assert_eq!(output.status.code(), Some(1), "{code}: {error}");
        assert!(error.contains(code), "{code}: {error}");
        for form in &machine {
            assert!(
                !error.contains(form.as_str()),
                "{code} names {form}: {error}"
            );
        }
        error
    };

    let made = easylabs_in(at, home, &["new", "--folder", "lab"]);
    assert!(made.status.success(), "{}", stderr(&made));
    // A project folder: not empty, not a project, not there.
    let error = refused(
        &easylabs_in(at, home, &["new", "--folder", "lab"]),
        "EL-CORE-003",
    );
    assert!(error.contains("\"lab\""), "{error}");
    fs::create_dir_all(root.join("plain")).unwrap();
    refused(
        &easylabs_in(at, home, &["runs", "--project", "plain"]),
        "EL-CORE-002",
    );
    refused(
        &easylabs_in(at, home, &["runs", "--project", "missing"]),
        "EL-CORE-002",
    );
    // Files of the project: missing, outside, broken.
    refused(
        &easylabs_in(
            at,
            home,
            &[
                "check",
                "--project",
                "lab",
                "--recipe",
                "recipes/missing.json",
            ],
        ),
        "error EL-",
    );
    refused(
        &easylabs_in(
            at,
            home,
            &["check", "--project", "lab", "--recipe", "../outside.json"],
        ),
        "error EL-IR-",
    );
    fs::write(root.join("lab/recipes/bad.json"), b"{").unwrap();
    refused(
        &easylabs_in(
            at,
            home,
            &["check", "--project", "lab", "--recipe", "recipes/bad.json"],
        ),
        "error EL-IR-",
    );
    refused(
        &easylabs_in(
            at,
            home,
            &[
                "import",
                "--project",
                "lab",
                "--file",
                "missing.json",
                "--to",
                "g",
            ],
        ),
        "error EL-",
    );
    // A run: unknown, and one whose checkpoint was changed.
    refused(
        &easylabs_in(at, home, &["show", "--project", "lab", "--run", "nope"]),
        "EL-CORE-006",
    );
    let started = easylabs_in(at, home, &["run", "--project", "lab", "--stop-after", "10"]);
    assert!(started.status.success(), "{}", stderr(&started));
    let run = run_id(&stdout(&started));
    let checkpoint = root
        .join("lab/runs")
        .join(&run)
        .join("checkpoints/part1/step10.safetensors");
    fs::write(&checkpoint, b"changed").unwrap();
    let error = refused(
        &easylabs_in(at, home, &["resume", "--project", "lab", "--run", &run]),
        "error EL-IR-",
    );
    assert!(error.contains("step10.safetensors"), "{error}");
    // A worker program that is not there, named as typed.
    let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs"));
    command
        .env("EASYLABS_HOME", home)
        .env("EASYLABS_WORKER", "tools/missing-worker.exe");
    let error = refused(&easylabs_with(command, at, &["devices"]), "EL-CORE-009");
    assert!(error.contains("tools/missing-worker.exe"), "{error}");
    // One below the folder of the user, whose name nobody typed on this line.
    let user = root.join("somebody");
    let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs"));
    command
        .env("EASYLABS_HOME", home)
        .env("HOME", &user)
        .env("USERPROFILE", &user)
        .env("EASYLABS_WORKER", user.join("tools/missing-worker.exe"));
    let error = refused(&easylabs_with(command, at, &["devices"]), "EL-CORE-009");
    assert!(error.contains("missing-worker.exe"), "{error}");
    assert!(!error.contains("somebody"), "{error}");
    // A path the user typed whole is shown whole.
    let typed = root.join("missing");
    let typed = typed.to_str().unwrap();
    let output = easylabs_in(at, home, &["runs", "--project", typed]);
    assert!(stderr(&output).contains(typed), "{}", stderr(&output));
    // Settings that cannot be read: in the folder the user named, and in the one the
    // system names.
    fs::write(root.join("home/trust.json"), b"{").unwrap();
    let error = refused(
        &easylabs_in(at, home, &["runs", "--project", "lab"]),
        "EL-CORE-018",
    );
    assert!(
        error.contains(r"home\trust.json") || error.contains("home/trust.json"),
        "{error}"
    );
    // The settings folder the system names lies in a folder of the user: it is named by
    // its variable. The folders of the system are folders of the test, never the user's.
    let system = root.join("system");
    let settings = if cfg!(windows) {
        system.join("EasyLabs")
    } else if cfg!(target_os = "macos") {
        system.join("Library/Application Support/EasyLabs")
    } else {
        system.join(".local/share/EasyLabs")
    };
    fs::create_dir_all(&settings).unwrap();
    fs::write(settings.join("trust.json"), b"{").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_easylabs"));
    command
        .env_remove("EASYLABS_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("LOCALAPPDATA", &system)
        .env("APPDATA", system.join("roaming"))
        .env("HOME", &system)
        .env("EASYLABS_WORKER", worker());
    let error = refused(
        &easylabs_with(command, at, &["runs", "--project", "lab"]),
        "EL-CORE-018",
    );
    assert!(
        error.contains("%LOCALAPPDATA%") || error.contains("$HOME"),
        "{error}"
    );
}

#[test]
fn a_run_is_exported_to_a_new_folder_and_never_over_an_old_one() {
    let scratch = Scratch::new("export");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let run = run_id(&ok(&home, &["run", "--project", lab_text]));
    let help = ok(&home, &["export", "--help"]);
    for part in [
        "--to <path>",
        "--step <count>",
        "--no-timestamp",
        "--run <text>",
    ] {
        assert!(help.contains(part), "{help}");
    }
    let out = scratch.path("export");
    let out_text = out.to_str().unwrap();
    let text = ok(
        &home,
        &[
            "export",
            "--project",
            lab_text,
            "--run",
            &run,
            "--to",
            out_text,
        ],
    );
    assert!(
        text.contains("exported step 30 of 30 of the finished run"),
        "{text}"
    );
    assert!(text.contains("model.safetensors"), "{text}");
    assert!(text.contains("records the time of the export"), "{text}");
    for name in [
        "model.safetensors",
        "graph.json",
        "README.md",
        "easylabs-export.json",
    ] {
        assert!(out.join(name).is_file(), "{name}");
    }
    let description = fs::read_to_string(out.join("easylabs-export.json")).unwrap();
    assert!(description.contains("\"exported_utc\""), "{description}");
    // Over the same folder again: refused, and the folder is as it was.
    let before = fs::read(out.join("model.safetensors")).unwrap();
    let output = easylabs(
        &home,
        &[
            "export",
            "--project",
            lab_text,
            "--run",
            &run,
            "--to",
            out_text,
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let refused = stderr(&output);
    assert!(refused.contains("error EL-WEIGHTS-030"), "{refused}");
    assert!(
        !refused.contains(&scratch.path("").display().to_string()),
        "{refused}"
    );
    assert_eq!(fs::read(out.join("model.safetensors")).unwrap(), before);
    // Without the time, and from an earlier checkpoint.
    let early = scratch.path("early");
    let text = ok(
        &home,
        &[
            "export",
            "--project",
            lab_text,
            "--run",
            &run,
            "--to",
            early.to_str().unwrap(),
            "--step",
            "10",
            "--no-timestamp",
        ],
    );
    assert!(text.contains("exported step 10 of 30 of the run"), "{text}");
    assert!(text.contains("records no time"), "{text}");
    let description = fs::read_to_string(early.join("easylabs-export.json")).unwrap();
    assert!(!description.contains("exported_utc"), "{description}");
    // Into the project: refused.
    let inside = lab.join("export");
    let output = easylabs(
        &home,
        &[
            "export",
            "--project",
            lab_text,
            "--run",
            &run,
            "--to",
            inside.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("error EL-WEIGHTS-033"),
        "{}",
        stderr(&output)
    );
    assert!(!inside.exists());
}

/// The steps with their losses that `run` and `resume` wrote.
fn step_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("step "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn own_blocks_written_by_hand_train_from_the_command_line() {
    for language in ["formula", "script"] {
        let scratch = Scratch::new(&format!("own-{language}"));
        let home = scratch.path("home");
        let lab = scratch.path("lab");
        let lab_text = lab.to_str().unwrap();
        ok(&home, &["new", "--folder", lab_text]);
        write_blocks(&lab, language);
        for (file, from, to) in [
            ("graphs/main.json", "\"std.gelu\"", "\"my.layer\""),
            (
                "recipes/default.json",
                "\"std.cross_entropy\"",
                "\"my.loss\"",
            ),
        ] {
            let text = fs::read_to_string(lab.join(file)).unwrap();
            assert!(text.contains(from), "{file}");
            fs::write(lab.join(file), text.replace(from, to)).unwrap();
        }
        let path = lab.join("recipes/default.json");
        let mut recipe = Recipe::load(&path).unwrap();
        recipe.schedule = BlockUse {
            id: BlockId::new("my.schedule"),
            params: BTreeMap::new(),
        };
        fs::write(&path, recipe.to_json().unwrap()).unwrap();

        // A source whose checksum nobody took over is not used, and the message says so.
        let text = ok(&home, &["blocks", "--project", lab_text]);
        assert!(text.contains("not usable, EL-BLOCKS-007"), "{text}");
        let refused = easylabs(&home, &["run", "--project", lab_text]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(
            stderr(&refused).contains("EL-BLOCKS-007"),
            "{}",
            stderr(&refused)
        );
        let text = ok(&home, &["take-blocks", "--project", lab_text]);
        assert_eq!(
            text.matches(&format!("{language}: accepted")).count(),
            3,
            "{text}"
        );
        assert!(!text.contains("not usable"), "{text}");
        let text = ok(&home, &["take-blocks", "--project", lab_text]);
        assert!(text.contains("no source of a block changed"), "{text}");
        ok(&home, &["check", "--project", lab_text]);

        let whole = step_lines(&ok(&home, &["run", "--project", lab_text]));
        assert!(!whole.is_empty());
        let first = ok(&home, &["run", "--project", lab_text, "--stop-after", "10"]);
        let second = ok(
            &home,
            &["resume", "--project", lab_text, "--run", &run_id(&first)],
        );
        let mut pieced = step_lines(&first);
        pieced.extend(step_lines(&second));
        assert_eq!(pieced, whole, "{language}");
    }
}

/// An own loss for text on the command line: the list says which formula suits text, a run
/// with the other one is refused with the way out, and the one that suits trains, stops, goes
/// on and is evaluated with the numbers of the built-in loss.
#[test]
fn a_formula_loss_that_picks_trains_and_is_evaluated_from_the_command_line() {
    let scratch = Scratch::new("own-picking");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    fs::create_dir_all(lab.join("blocks")).unwrap();
    for (id, source) in [
        ("my_squares", "mean(square(pred - target))"),
        ("my_text_loss", "-mean(pick(log_softmax(pred), target))"),
    ] {
        let text = format!(
            "schema_version = 1\nid = \"{id}\"\nkind = \"loss\"\ntitle = \"A loss\"\n\
             summary = \"A loss of the project.\"\nsource = \"{source}\"\n"
        );
        fs::write(lab.join(format!("blocks/{id}.toml")), text).unwrap();
    }
    let text = ok(&home, &["blocks", "--project", lab_text]);
    assert_eq!(text.matches("formula: accepted").count(), 2, "{text}");
    let unfit = "no run can train with it";
    assert_eq!(text.matches(unfit).count(), 1, "{text}");
    let (_, squares) = text.split_once("my_squares").unwrap();
    let place = squares.find(unfit).unwrap();
    assert!(!squares[..place].contains("my_text_loss"), "{text}");

    let path = lab.join("recipes/default.json");
    let template = fs::read_to_string(&path).unwrap();
    let train_with = |loss: &str| {
        let recipe = template.replace("\"std.cross_entropy\"", &format!("\"{loss}\""));
        assert!(recipe.contains(loss));
        fs::write(&path, recipe).unwrap();
    };
    train_with("my_squares");
    let refused = easylabs(&home, &["run", "--project", lab_text]);
    assert_eq!(refused.status.code(), Some(1));
    let error = stderr(&refused);
    assert!(error.contains("pick(values, target)"), "{error}");

    let mut seen = Vec::new();
    for loss in ["std.cross_entropy", "my_text_loss"] {
        train_with(loss);
        let first = ok(&home, &["run", "--project", lab_text, "--stop-after", "10"]);
        let run = run_id(&first);
        let second = ok(&home, &["resume", "--project", lab_text, "--run", &run]);
        let text = ok(&home, &["evaluate", "--project", lab_text, "--run", &run]);
        let measured = text.lines().find(|line| line.starts_with("  loss "));
        let measured = measured.unwrap_or_else(|| panic!("{text}")).to_owned();
        let mut lines = step_lines(&first);
        assert_eq!(lines.len(), 10, "{first}");
        lines.extend(step_lines(&second));
        lines.push(measured);
        seen.push(lines);
    }
    assert_eq!(seen[1], seen[0]);
}

/// From nothing to a run with one's own loss, learning rate and optimizer, without a file made by
/// hand: what a new block starts as works at once, and is changed like any other source.
#[test]
fn new_blocks_are_made_checked_and_trained_with_from_the_command_line() {
    let scratch = Scratch::new("new-blocks");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    let make = |kind: &str, name: &str| {
        easylabs(
            &home,
            &[
                "make-block",
                "--project",
                lab_text,
                "--kind",
                kind,
                "--name",
                name,
            ],
        )
    };
    for (kind, name, file) in [
        ("loss", "My loss", "my_loss.formula"),
        ("layer", "My layer", "my_layer.formula"),
        ("schedule", "My rate", "my_rate.formula"),
        ("optimizer", "My optimizer", "my_optimizer.rhai"),
    ] {
        let output = make(kind, name);
        assert!(output.status.success(), "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.contains(&format!("made the {kind} my_")), "{text}");
        assert!(text.contains(&format!("blocks/{file}")), "{text}");
        assert!(lab.join("blocks").join(file).is_file(), "{file}");
    }
    let text = ok(&home, &["blocks", "--project", lab_text]);
    assert_eq!(text.matches(": accepted").count(), 4, "{text}");
    for trouble in ["not usable", "no run can train with it"] {
        assert!(!text.contains(trouble), "{text}");
    }

    let path = lab.join("graphs/main.json");
    let graph = fs::read_to_string(&path).unwrap();
    let own = graph.replace("\"std.gelu\"", "\"my_layer\"");
    assert_ne!(own, graph);
    fs::write(&path, own).unwrap();
    let path = lab.join("recipes/default.json");
    let mut recipe = Recipe::load(&path).unwrap();
    let own = |id: &str| BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    };
    recipe.loss = own("my_loss");
    recipe.optimizer = own("my_optimizer");
    recipe.schedule = BlockUse {
        params: BTreeMap::from([("lr".to_owned(), ParamValue::Float(0.02))]),
        ..own("my_rate")
    };
    fs::write(&path, recipe.to_json().unwrap()).unwrap();
    let first = step_lines(&ok(&home, &["run", "--project", lab_text]));
    assert!(!first.is_empty());

    let source = lab.join("blocks/my_loss.formula");
    let text = fs::read_to_string(&source).unwrap();
    fs::write(&source, text.replace("-mean(", "-2 * mean(")).unwrap();
    let text = ok(&home, &["take-blocks", "--project", lab_text]);
    assert_eq!(text.matches(": accepted").count(), 1, "{text}");
    let second = step_lines(&ok(&home, &["run", "--project", lab_text]));
    assert_eq!(second.len(), first.len());
    assert_ne!(second, first, "the changed loss computes something else");

    for (kind, name, said) in [
        ("metric", "Mine", "loss, layer"),
        ("loss", " ", "it is empty"),
    ] {
        let output = make(kind, name);
        assert_eq!(output.status.code(), Some(1), "{kind}");
        let error = stderr(&output);
        assert!(error.contains("EL-CORE-022"), "{error}");
        assert!(error.contains(said), "{error}");
    }
}

#[test]
fn a_variant_is_made_shown_and_discarded_from_the_command_line() {
    let scratch = Scratch::new("variant");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(&home, &["new", "--folder", lab_text]);
    write_blocks(&lab, "formula");
    ok(&home, &["take-blocks", "--project", lab_text]);
    let on =
        |command: &str, block: &str| ok(&home, &[command, "--project", lab_text, "--block", block]);
    let text = on("make-variant", "my.layer");
    assert!(
        text.contains("made the variant my.layer_variant_1"),
        "{text}"
    );
    let source = lab.join("blocks/my.layer_variant_1.formula");
    fs::write(&source, "relu(x) - 0.4 * relu(-x)").unwrap();
    let text = ok(&home, &["take-blocks", "--project", lab_text]);
    assert!(text.contains("a variant of my.layer"), "{text}");
    let text = on("block", "my.layer_variant_1");
    assert!(text.contains("- relu(x) - 0.2 * relu(-x)"), "{text}");
    assert!(text.contains("+ relu(x) - 0.4 * relu(-x)"), "{text}");
    assert!(on("block", "my.layer").contains("relu(x) - 0.2 * relu(-x)"));
    on("discard-variant", "my.layer_variant_1");
    assert!(!source.exists());

    // A block of EasyLabs has no source to copy, and only a variant is discarded.
    for (command, block, code) in [
        ("make-variant", "std.linear", "EL-CORE-022"),
        ("block", "std.linear", "EL-CORE-022"),
        ("discard-variant", "my.layer", "EL-BLOCKS-017"),
    ] {
        let output = easylabs(&home, &[command, "--project", lab_text, "--block", block]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert!(stderr(&output).contains(code), "{}", stderr(&output));
    }

    // Someone else's settings: the folder is only read until it is allowed.
    let other = scratch.path("other");
    let text = ok(&other, &["blocks", "--project", lab_text]);
    assert!(
        text.contains("formula: a draft; it was read and not run"),
        "{text}"
    );
    assert!(text.contains("EL-BLOCKS-020"), "{text}");
}
