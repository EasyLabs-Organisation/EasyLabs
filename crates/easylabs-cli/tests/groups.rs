//! The commands for several seeds and for evaluating a run, from the outside: the program
//! `easylabs` with the real worker.

use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, JsonFile, Recipe, SCHEMA_VERSION, StartWeights,
    fingerprint,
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

/// The longest time one call of `easylabs` may take.
const CALL_LIMIT: Duration = Duration::from_secs(600);

/// A folder of its own for one test, removed again when the test ends in any way.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-cli-groups-{name}-{}-{}",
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

/// Runs `easylabs` with `arguments`, the settings folder `home` and the real worker.
fn easylabs(home: &Path, arguments: &[&str]) -> Output {
    let worker = Path::new(env!("CARGO_BIN_EXE_easylabs"))
        .with_file_name(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
    assert!(
        worker.is_file(),
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker`",
        worker.display()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .env("EASYLABS_HOME", home)
        .env("EASYLABS_WORKER", worker)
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

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs `easylabs` and expects it to succeed; returns what it wrote.
fn ok(home: &Path, arguments: &[&str]) -> String {
    let output = easylabs(home, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {:?}\n{}\n{}",
        output.status,
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

/// Runs `easylabs`, expects it to fail with exit code 1, and returns its error output.
fn refused(home: &Path, arguments: &[&str]) -> String {
    let output = easylabs(home, arguments);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{arguments:?}\n{}\n{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stderr)
}

/// Every file below `folder`, by its path inside it, with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().display().to_string();
                found.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// A new project in `lab` with a short recipe and a dataset with a held-out split.
fn project(home: &Path, lab: &Path) {
    ok(
        home,
        &["new", "--folder", lab.to_str().unwrap(), "--name", "seeds"],
    );
    let recipe_path = lab.join("recipes/default.json");
    let mut recipe = Recipe::from_json(&fs::read(&recipe_path).unwrap()).unwrap();
    recipe.steps = 8;
    recipe.checkpoint_every = 4;
    fs::write(lab.join("recipes/short.json"), recipe.to_json().unwrap()).unwrap();
    let held = "The bird and the dog sat by the pond, and the cat looked at the fish in it. \
                A run that stops keeps its checkpoint and goes on from it later on. ";
    fs::create_dir_all(lab.join("data/held")).unwrap();
    fs::write(lab.join("data/held/validation.txt"), held).unwrap();
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "held".to_owned(),
        title: None,
        format: DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "validation".to_owned(),
            file: "data/held/validation.txt".to_owned(),
            sha256: fingerprint(held.as_bytes()),
            bytes: held.len() as u64,
        }],
    };
    fs::write(lab.join("data/held.json"), dataset.to_json().unwrap()).unwrap();
}

/// The name of the group a `run --seeds` made.
fn group_id(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| line.starts_with("made the group "))
        .unwrap();
    line.split_whitespace().nth(3).unwrap().to_owned()
}

#[test]
fn a_group_is_run_stopped_resumed_and_summarized_with_its_interval() {
    let scratch = Scratch::new("walk");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    project(&home, &lab);
    let lab_text = lab.to_str().unwrap();
    let help = ok(&home, &[]);
    for command in ["resume-group", "groups", "group", "evaluate"] {
        assert!(help.contains(&format!("  {command} ")), "{help}");
    }
    let text = ok(
        &home,
        &[
            "run",
            "--project",
            lab_text,
            "--recipe",
            "recipes/short.json",
            "--seeds",
            "1-3",
            "--stop-after",
            "3",
        ],
    );
    let group = group_id(&text);
    assert!(text.contains("with the seeds 1, 2, 3"), "{text}");
    assert!(text.contains("luck of its seed"), "{text}");
    assert!(text.contains("seed 1: run "), "{text}");
    assert!(!text.contains("seed 2: run "), "{text}");
    assert!(
        text.contains(&format!(
            "continue with: easylabs resume-group --project {lab_text} --group {group}"
        )),
        "{text}"
    );
    let text = ok(
        &home,
        &[
            "group",
            "--project",
            lab_text,
            "--group",
            &group,
            "--data",
            "data/held.json",
        ],
    );
    assert!(text.contains("seed 1: run "), "{text}");
    assert!(text.contains(", paused"), "{text}");
    assert!(text.contains("seed 2: not started"), "{text}");
    assert!(text.contains("0 of 3 runs counted"), "{text}");
    assert!(text.contains("not counted: seed 3: not started"), "{text}");
    let text = ok(
        &home,
        &["resume-group", "--project", lab_text, "--group", &group],
    );
    assert!(text.contains("continues from step 3"), "{text}");
    assert!(text.contains("seed 3: run "), "{text}");
    assert!(text.contains("every run of the group"), "{text}");
    let text = ok(&home, &["groups", "--project", lab_text]);
    assert!(
        text.contains(&format!(
            "{group}  recipes/short.json  3 of 3 runs finished"
        )),
        "{text}"
    );
    let before = files(&lab.join("runs"));
    let text = ok(
        &home,
        &[
            "group",
            "--project",
            lab_text,
            "--group",
            &group,
            "--data",
            "data/held.json",
        ],
    );
    assert!(text.contains("3 of 3 runs counted"), "{text}");
    assert!(text.contains(" ± "), "{text}");
    assert!(text.contains("2 degrees of freedom"), "{text}");
    assert!(text.contains("sample standard deviation"), "{text}");
    assert!(text.contains("95 % confidence"), "{text}");
    assert!(!text.contains("warning"), "{text}");
    // The same summary again, to the character, and no run changed.
    let again = ok(
        &home,
        &[
            "group",
            "--project",
            lab_text,
            "--group",
            &group,
            "--data",
            "data/held.json",
        ],
    );
    assert_eq!(again, text);
    assert_eq!(files(&lab.join("runs")), before);
    // A group needs its runs finished; a finished one starts nothing more.
    let text = ok(
        &home,
        &["resume-group", "--project", lab_text, "--group", &group],
    );
    assert!(!text.contains("seed 1: run"), "{text}");
    assert_eq!(files(&lab.join("runs")), before);
}

/// The name of the run a `run` made.
fn run_id(text: &str) -> String {
    let line = text.lines().find(|line| line.contains(" started on "));
    let words = line.unwrap_or_else(|| panic!("{text}")).split_whitespace();
    words
        .skip_while(|word| *word != "run")
        .nth(1)
        .unwrap()
        .to_owned()
}

/// Numbers that happen to be bytes fit the model that reads text, so nothing fails: only a word
/// about it tells the user that the text may mean something else to the model.
#[test]
fn text_after_ready_made_numbers_is_warned_about_and_never_measured() {
    let scratch = Scratch::new("numbers");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    project(&home, &lab);
    let lab_text = lab.to_str().unwrap();
    let row = (0..16).map(|id: u8| id.to_string()).collect::<Vec<_>>();
    let row = row.join(",");
    let numbers = format!("{{\"ids\":[{row}],\"target\":[{row}]}}\n").repeat(8);
    fs::create_dir_all(lab.join("data/numbers")).unwrap();
    fs::write(lab.join("data/numbers/train.jsonl"), &numbers).unwrap();
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "numbers".to_owned(),
        title: None,
        format: DatasetFormat::JsonLines,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".to_owned(),
            file: "data/numbers/train.jsonl".to_owned(),
            sha256: fingerprint(numbers.as_bytes()),
            bytes: numbers.len() as u64,
        }],
    };
    fs::write(lab.join("data/numbers.json"), dataset.to_json().unwrap()).unwrap();
    let short = Recipe::from_json(&fs::read(lab.join("recipes/short.json")).unwrap()).unwrap();
    let write = |name: &str, data: &str, start: Option<&str>| {
        let recipe = Recipe {
            data: data.to_owned(),
            start: start.map(|run| StartWeights::Run {
                run: run.to_owned(),
                step: None,
            }),
            ..short.clone()
        };
        fs::write(lab.join(name), recipe.to_json().unwrap()).unwrap();
    };
    let call = |command: &str, recipe: &str, more: &[&str]| {
        let start = [command, "--project", lab_text, "--recipe", recipe];
        ok(&home, &[&start[..], more].concat())
    };
    let warning = "learned from ready-made numbers (dataset numbers)";

    write("recipes/numbers.json", "data/numbers.json", None);
    let text = call("run", "recipes/numbers.json", &[]);
    assert!(!text.contains("warning"), "{text}");
    let first = run_id(&text);
    // Numbers after numbers mean the same: nothing to say.
    write("recipes/again.json", "data/numbers.json", Some(&first));
    let text = call("run", "recipes/again.json", &["--stop-after", "1"]);
    assert!(!text.contains("warning"), "{text}");

    // Text after them: the check says it, and so does the start of a run and of a group.
    write("recipes/text.json", &short.data, Some(&first));
    let said = format!("warning: the run {first} {warning}, this recipe learns from text");
    let text = call("check", "recipes/text.json", &[]);
    assert!(text.contains(&said), "{text}");
    let text = call("run", "recipes/text.json", &[]);
    assert!(text.contains(&said), "{text}");
    let before_steps = text.find(&said) < text.find("step 1/");
    assert!(before_steps, "{text}");
    let second = run_id(&text);
    let text = call(
        "run",
        "recipes/text.json",
        &["--seeds", "1,2", "--stop-after", "1"],
    );
    assert_eq!(text.matches(&said).count(), 1, "{text}");
    assert!(text.find(&said) < text.find("seed 1: run "), "{text}");
    // A run that goes on from that one is told which run learned the numbers.
    write("recipes/later.json", &short.data, Some(&second));
    let text = call("run", "recipes/later.json", &["--stop-after", "1"]);
    let said = format!("warning: the run {second} builds on the run {first}, which {warning}");
    assert!(text.contains(&said), "{text}");

    // The run that learned the numbers is not measured on text, the one that learned text is.
    let evaluate = |run: &str, data: &str, split: &str| {
        let run = ["--project", lab_text, "--run", run];
        let on = ["--data", data, "--split", split];
        easylabs(&home, &[&["evaluate"][..], &run[..], &on[..]].concat())
    };
    let output = evaluate(&first, "data/held.json", "validation");
    assert_eq!(output.status.code(), Some(1));
    let error = self::text(&output.stderr);
    assert!(error.contains("error EL-CORE-190"), "{error}");
    assert!(
        error.contains(&first) && error.contains("\"numbers\""),
        "{error}"
    );
    let output = evaluate(&first, "data/numbers.json", "train");
    assert!(output.status.success(), "{}", self::text(&output.stderr));
    let output = evaluate(&second, "data/held.json", "validation");
    assert!(output.status.success(), "{}", self::text(&output.stderr));
}

#[test]
fn a_summary_says_what_it_cannot_say_and_warns_about_the_training_data() {
    let scratch = Scratch::new("few");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    project(&home, &lab);
    let lab_text = lab.to_str().unwrap();
    // A dataset with the training text only.
    let manifest = fs::read(lab.join("data/tiny.json")).unwrap();
    let mut dataset = DatasetManifest::from_json(&manifest).unwrap();
    dataset.splits.retain(|split| split.name == "train");
    assert_eq!(dataset.splits.len(), 1);
    fs::write(lab.join("data/alone.json"), dataset.to_json().unwrap()).unwrap();
    let short = fs::read(lab.join("recipes/short.json")).unwrap();
    let mut recipe = Recipe::from_json(&short).unwrap();
    recipe.data = "data/alone.json".to_owned();
    fs::write(lab.join("recipes/alone.json"), recipe.to_json().unwrap()).unwrap();
    let text = ok(
        &home,
        &[
            "run",
            "--project",
            lab_text,
            "--recipe",
            "recipes/alone.json",
            "--seeds",
            "4",
        ],
    );
    let group = group_id(&text);
    // No split "validation" in the run's own dataset: refused with its code.
    let error = refused(&home, &["group", "--project", lab_text, "--group", &group]);
    assert!(error.contains("error EL-CORE-121"), "{error}");
    let text = ok(
        &home,
        &[
            "group",
            "--project",
            lab_text,
            "--group",
            &group,
            "--split",
            "train",
        ],
    );
    assert!(text.contains("1 of 1 runs counted"), "{text}");
    assert!(text.contains("one run has no spread"), "{text}");
    assert!(!text.contains(" ± "), "{text}");
    assert!(!text.contains("standard deviation"), "{text}");
    assert!(
        text.contains("warning: this is the data the run was trained on"),
        "{text}"
    );
    let text = ok(
        &home,
        &[
            "run",
            "--project",
            lab_text,
            "--recipe",
            "recipes/short.json",
            "--seeds",
            "5,6",
        ],
    );
    let two = group_id(&text);
    // The dataset of the template holds a split for this: no argument is needed.
    let text = ok(&home, &["group", "--project", lab_text, "--group", &two]);
    assert!(text.contains("2 of 2 runs counted"), "{text}");
    assert!(!text.contains("warning: this is the data"), "{text}");
    let text = ok(
        &home,
        &[
            "group",
            "--project",
            lab_text,
            "--group",
            &two,
            "--data",
            "data/held.json",
        ],
    );
    assert!(text.contains("2 of 2 runs counted"), "{text}");
    assert!(
        text.contains("no interval: 2 runs say very little"),
        "{text}"
    );
    assert!(text.contains("sample standard deviation"), "{text}");
    assert!(!text.contains(" ± "), "{text}");
    // Seeds that make no group.
    for (seeds, code) in [
        ("1,1", "EL-CORE-103"),
        ("x", "EL-CORE-104"),
        ("1-40", "EL-CORE-102"),
    ] {
        let error = refused(&home, &["run", "--project", lab_text, "--seeds", seeds]);
        assert!(error.contains(&format!("error {code}")), "{seeds}: {error}");
    }
    let error = refused(&home, &["run", "--project", lab_text, "--time-limit", "5"]);
    assert!(error.contains("add --seeds"), "{error}");
    let error = refused(
        &home,
        &["group", "--project", lab_text, "--group", "group-none"],
    );
    assert!(error.contains("error EL-CORE-105"), "{error}");
}

#[test]
fn a_run_is_evaluated_without_a_change_to_its_folder() {
    let scratch = Scratch::new("evaluate");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    project(&home, &lab);
    let lab_text = lab.to_str().unwrap();
    let text = ok(
        &home,
        &[
            "run",
            "--project",
            lab_text,
            "--recipe",
            "recipes/short.json",
        ],
    );
    let run = text
        .lines()
        .find(|line| line.starts_with("run "))
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap()
        .to_owned();
    let before = files(&lab.join("runs"));
    let arguments = [
        "evaluate",
        "--project",
        lab_text,
        "--run",
        &run,
        "--data",
        "data/held.json",
    ];
    let text = ok(&home, &arguments);
    assert!(text.contains("checkpoint after step 8"), "{text}");
    assert!(
        text.contains("on the split \"validation\" of data/held.json"),
        "{text}"
    );
    assert!(text.contains("  loss "), "{text}");
    assert!(text.contains("best guess right at "), "{text}");
    assert!(!text.contains("warning"), "{text}");
    assert_eq!(ok(&home, &arguments), text);
    let text = ok(
        &home,
        &[
            "evaluate",
            "--project",
            lab_text,
            "--run",
            &run,
            "--split",
            "train",
            "--step",
            "4",
        ],
    );
    assert!(text.contains("checkpoint after step 4"), "{text}");
    assert!(
        text.contains("warning: this is the data the run was trained on"),
        "{text}"
    );
    assert_eq!(files(&lab.join("runs")), before);
    let error = refused(
        &home,
        &[
            "evaluate",
            "--project",
            lab_text,
            "--run",
            &run,
            "--split",
            "train",
            "--step",
            "5",
        ],
    );
    assert!(error.contains("error EL-CORE-122"), "{error}");
}

/// Every template, in the order the help lists them.
const TEMPLATES: [&str; 7] = [
    "simple-sentences",
    "tiny-bytes",
    "tiny-mlp",
    "tiny-transformer",
    "char-lm",
    "signal-classifier",
    "moe-experts",
];

/// The line that says how to make the first group can be typed as it stands.
#[test]
fn a_project_without_groups_says_how_to_make_one() {
    let scratch = Scratch::new("none-yet");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    project(&home, &lab);
    let lab_text = lab.to_str().unwrap();
    let text = ok(&home, &["groups", "--project", lab_text]);
    let typed = if lab_text.contains(char::is_whitespace) {
        format!("\"{lab_text}\"")
    } else {
        lab_text.to_owned()
    };
    let command = format!("easylabs run --project {typed} --seeds 1,2,3");
    assert!(text.contains(&command), "{text}");
}

#[test]
fn the_help_and_a_wrong_template_name_every_template() {
    let scratch = Scratch::new("template-names");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let names = TEMPLATES.join(", ");
    let help = ok(&home, &["new", "--help"]);
    // The help may be wrapped; the names and their order stay.
    let words = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains(&names), "{help}");
    let error = refused(
        &home,
        &[
            "new",
            "--folder",
            lab.to_str().unwrap(),
            "--template",
            "giant",
        ],
    );
    assert!(error.contains("error EL-CORE-004"), "{error}");
    let words = error.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains(&names), "{error}");
    assert!(!lab.exists());
}

/// Makes a project from `template`, checks it, trains three steps of its recipe and
/// evaluates the run without naming a split.
fn a_run_is_evaluated_on_its_validation_split(template: &str) {
    let scratch = Scratch::new(template);
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(
        &home,
        &["new", "--folder", lab_text, "--template", template],
    );
    let checked = ok(&home, &["check", "--project", lab_text]);
    assert!(checked.contains("is ready to run"), "{checked}");
    let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "3"]);
    let run = text
        .lines()
        .find(|line| line.starts_with("run "))
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap()
        .to_owned();
    let text = ok(&home, &["evaluate", "--project", lab_text, "--run", &run]);
    assert!(text.contains("checkpoint after step 3"), "{text}");
    assert!(text.contains("on the split \"validation\" of "), "{text}");
    assert!(text.contains("  loss "), "{text}");
    assert!(text.contains("best guess right at "), "{text}");
    assert!(!text.contains("warning"), "{text}");
}

#[test]
fn a_run_of_simple_sentences_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("simple-sentences");
}

#[test]
fn a_run_of_tiny_bytes_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("tiny-bytes");
}

#[test]
fn a_run_of_tiny_mlp_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("tiny-mlp");
}

#[test]
fn a_run_of_tiny_transformer_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("tiny-transformer");
}

#[test]
fn a_run_of_char_lm_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("char-lm");
}

#[test]
fn a_run_of_signal_classifier_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("signal-classifier");
}

#[test]
fn a_run_of_moe_experts_is_evaluated_without_naming_a_split() {
    a_run_is_evaluated_on_its_validation_split("moe-experts");
}
