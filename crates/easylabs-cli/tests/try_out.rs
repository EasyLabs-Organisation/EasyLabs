//! Trying a model out from the outside: the program `easylabs` with the real worker, once
//! for every template.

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
            "easylabs-cli-try-{name}-{}-{}",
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

/// Every file below `folder` with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// The lines of `text` that end with a probability, without it.
fn names(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_suffix(" %"))
        .filter_map(|line| line.trim().rsplit_once(' '))
        .map(|(name, _)| name.trim_end())
        .collect()
}

/// Makes a project from `template`, trains three steps of its recipe and tries the run out
/// on `input`; `classes` are the classes the model tells apart, none if it answers with
/// text.
fn a_run_is_tried_out(template: &str, input: &str, classes: &[&str]) {
    let scratch = Scratch::new(template);
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let lab_text = lab.to_str().unwrap();
    ok(
        &home,
        &["new", "--folder", lab_text, "--template", template],
    );
    let text = ok(&home, &["run", "--project", lab_text, "--stop-after", "3"]);
    let run = text
        .lines()
        .find(|line| line.starts_with("run "))
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap()
        .to_owned();
    let before = files(&lab);
    let with = |more: &[&str]| -> Vec<String> {
        let start = ["try", "--project", lab_text, "--run", &run];
        start
            .iter()
            .chain(more)
            .map(|word| (*word).to_owned())
            .collect()
    };
    let call = |more: &[&str]| {
        let line = with(more);
        let words: Vec<&str> = line.iter().map(String::as_str).collect();
        ok(&home, &words)
    };
    let refusal = |more: &[&str]| {
        let line = with(more);
        let words: Vec<&str> = line.iter().map(String::as_str).collect();
        refused(&home, &words)
    };
    let answer = call(&["--length", "8", input]);
    // The same line gives the same answer, and so does the checkpoint named by its step.
    assert_eq!(call(&["--length", "8", input]), answer);
    assert_eq!(call(&["--length", "8", "--checkpoint", "3", input]), answer);
    if classes.is_empty() {
        assert!(
            answer.contains("\nthe first token could have been:\n"),
            "{answer}"
        );
        assert_eq!(names(&answer).len(), 8, "{answer}");
    } else {
        let mut found = names(&answer);
        found.sort_unstable();
        assert_eq!(found, classes, "{answer}");
        assert_eq!(answer.lines().count(), classes.len(), "{answer}");
    }
    for (more, code) in [
        (&["--checkpoint", "2", input][..], "EL-CORE-144"),
        (&["--top-p", "2", input][..], "EL-CORE-146"),
        (&[""][..], "EL-CORE-141"),
    ] {
        let error = refusal(more);
        assert!(error.contains(&format!("error {code}: ")), "{error}");
    }
    // The models that read bytes take any text.
    if !["simple-sentences", "tiny-bytes"].contains(&template) {
        let error = refusal(&["\u{20ac}"]);
        assert!(error.contains("error EL-CORE-142: "), "{error}");
        assert!(error.contains('\u{20ac}'), "{error}");
    }
    assert_eq!(files(&lab), before);
}

#[test]
fn a_run_of_simple_sentences_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("simple-sentences", "The cat", &[]);
}

#[test]
fn a_run_of_tiny_bytes_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("tiny-bytes", "The cat", &[]);
}

#[test]
fn a_run_of_tiny_mlp_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("tiny-mlp", "the cat", &[]);
}

#[test]
fn a_run_of_tiny_transformer_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("tiny-transformer", "abcdab", &[]);
}

#[test]
fn a_run_of_char_lm_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("char-lm", "the cat", &[]);
}

#[test]
fn a_run_of_signal_classifier_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("signal-classifier", "abc!de", &["no", "yes"]);
}

#[test]
fn a_run_of_moe_experts_is_tried_out_on_the_command_line() {
    a_run_is_tried_out("moe-experts", "+ a28 b19", &["no", "wait", "yes"]);
}
