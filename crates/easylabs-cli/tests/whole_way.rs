//! The whole way of a person who knows what they want, in one project on the command line:
//! the program `easylabs` with the real worker. A text and pairs of one's own are taken in, a
//! run is stopped and resumed, a group of seeds is computed, an adapter (LoRA) learns on a run
//! of one's own, preferences (DPO) follow on pairs, a loss is written as a formula, and the
//! result is tried out and exported.
//!
//! What has to be equal is compared bit for bit: the losses as the logs of the runs hold them,
//! and the last checkpoint, byte for byte. Every template is made, checked, trained and
//! evaluated in `groups.rs`, and tried out in `try_out.rs`.

use easylabs_ir::{
    BlockId, BlockUse, Event, EventLog, JsonFile, LoraSpec, LoraTarget, PreferenceSpec, Recipe,
    StartWeights,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The longest time one call of `easylabs` may take; past it the call is ended (its worker
/// ends with it, under the cap of its core) and the test fails.
const CALL_LIMIT: Duration = Duration::from_secs(120);

/// The project of the test, in a folder that is removed when the test ends in any way.
struct Lab {
    root: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("easylabs-cli-whole-way-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Runs `easylabs` with `arguments` in the folder of the test and expects it to succeed;
    /// returns what it wrote.
    fn ok(&self, arguments: &[&str]) -> String {
        let worker = Path::new(env!("CARGO_BIN_EXE_easylabs"))
            .with_file_name(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
        assert!(
            worker.is_file(),
            "the worker {} is missing; build it first with `cargo build -p easylabs-worker`",
            worker.display()
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_easylabs"))
            .current_dir(&self.root)
            .env("EASYLABS_HOME", self.path("home"))
            .env("EASYLABS_WORKER", worker)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = read_all(child.stdout.take().unwrap());
        let err = read_all(child.stderr.take().unwrap());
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
        let (out, err) = (out.join().unwrap(), err.join().unwrap());
        assert!(status.success(), "{arguments:?}: {status:?}\n{out}\n{err}");
        out
    }

    /// Runs the command `line[0]` on the project with the rest of `line`.
    fn on(&self, line: &[&str]) -> String {
        self.ok(&[&line[..1], &["--project", "lab"][..], &line[1..]].concat())
    }

    /// Writes `recipe` as `recipes/<name>.json` and gives that path.
    fn save(&self, name: &str, recipe: &Recipe) -> String {
        let file = format!("recipes/{name}.json");
        fs::write(self.path("lab").join(&file), recipe.to_json().unwrap()).unwrap();
        file
    }

    fn log(&self, run: &str) -> EventLog {
        let path = self.path("lab/runs").join(run).join("events.jsonl");
        EventLog::load(&path, 1 << 24).unwrap()
    }

    /// The steps of `run` in the order of its log, with the bits of the loss and of the
    /// learning rate.
    fn steps(&self, run: &str) -> Vec<(u64, u64, u64)> {
        let events = self.log(run).events;
        events
            .iter()
            .filter_map(|event| match event {
                Event::Step {
                    step,
                    loss,
                    learning_rate,
                } => Some((*step, loss.to_bits(), learning_rate.to_bits())),
                _ => None,
            })
            .collect()
    }

    /// The bytes of the last checkpoint of `run`, which has to be that of the step `step`.
    fn checkpoint(&self, run: &str, step: u64) -> Vec<u8> {
        let log = self.log(run);
        let Some(Event::Checkpoint { step: at, file, .. }) = log.last_checkpoint() else {
            panic!("the run {run} has no checkpoint");
        };
        assert_eq!(*at, step, "{run}");
        fs::read(self.path("lab/runs").join(run).join(file)).unwrap()
    }

    /// Computes the recipe `file` in one piece, and once more stopped after `stop` steps and
    /// resumed. Both end with the same numbers. Gives the two runs.
    fn whole_and_resumed(&self, file: &str, stop: u64) -> (String, String) {
        let checked = self.on(&["check", "--recipe", file]);
        assert!(checked.contains("is ready to run"), "{checked}");
        let text = self.on(&["run", "--recipe", file]);
        let whole = run_id(&text);
        let end = format!("finished after {STEPS} steps");
        assert!(text.contains(&end), "{text}");

        let after = stop.to_string();
        let text = self.on(&["run", "--recipe", file, "--stop-after", &after]);
        let resumed = run_id(&text);
        assert!(
            text.contains(&format!("paused after {stop} steps")),
            "{text}"
        );
        let text = self.on(&["resume", "--run", &resumed]);
        assert!(
            text.contains(&format!("continues from step {stop}")),
            "{text}"
        );
        assert!(text.contains(&end), "{text}");

        let steps = self.steps(&whole);
        assert_eq!(steps.len() as u64, STEPS, "{file}");
        assert_eq!(self.steps(&resumed), steps, "{file}");
        assert!(
            self.checkpoint(&resumed, STEPS) == self.checkpoint(&whole, STEPS),
            "{file}: the last checkpoints differ"
        );
        (whole, resumed)
    }

    /// Exports `run` to the new folder `to` and gives the bytes of its weights.
    fn export(&self, run: &str, to: &str) -> Vec<u8> {
        let text = self.on(&["export", "--run", run, "--to", to, "--no-timestamp"]);
        let said = format!("exported step {STEPS} of {STEPS} of the finished run");
        assert!(text.contains(&said), "{text}");
        assert!(text.contains("records no time"), "{text}");
        fs::read(self.path(to).join("model.safetensors")).unwrap()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Reads `source` to its end beside the test, so that the program never waits for a reader.
fn read_all(mut source: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = source.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// The name of the run a `run` command started.
fn run_id(text: &str) -> String {
    let line = text.lines().find(|line| line.starts_with("run ")).unwrap();
    line.split_whitespace().nth(1).unwrap().to_owned()
}

/// The word after `before` in `text`.
fn word_after<'a>(text: &'a str, before: &str) -> &'a str {
    let (_, rest) = text
        .split_once(before)
        .unwrap_or_else(|| panic!("{before}: {text}"));
    rest.split_whitespace().next().unwrap()
}

/// The steps of every recipe of the test; a checkpoint is written every four.
const STEPS: u64 = 8;

/// A text of forty paragraphs of two lines; no line is there twice.
fn story() -> String {
    let paragraph = |day: u32| {
        format!(
            "On day {day} the fox walked {day} miles along the river.\n\
             There it met {day} frogs and asked them for the way home.\n"
        )
    };
    (1..=40).map(paragraph).collect::<Vec<_>>().join("\n")
}

/// Thirty pairs, each short enough for the 16 bytes the model reads at once; the preferred
/// answer is in lower case.
fn pairs() -> String {
    let words = ["fox", "river", "wood", "night", "garden"];
    (0..30)
        .map(|index| {
            let word = words[index % words.len()];
            let loud = word.to_uppercase();
            format!(
                "{{\"prompt\":\"say {index}: \",\"chosen\":\"{word}\",\"rejected\":\"{loud}\"}}\n"
            )
        })
        .collect()
}

#[test]
fn one_project_goes_from_a_text_to_an_adapted_model_and_every_stop_leaves_the_numbers_alone() {
    let lab = Lab::new();
    let made = lab.ok(&["new", "--folder", "lab", "--template", "tiny-bytes"]);
    assert!(made.contains("made the project"), "{made}");
    fs::write(lab.path("story.txt"), story()).unwrap();
    fs::write(lab.path("taste.jsonl"), pairs()).unwrap();
    let text = lab.on(&["data-import", "--file", "story.txt", "--name", "story"]);
    assert!(text.contains("train, to train on: 72 entries"), "{text}");
    let text = lab.on(&["data-import", "--file", "taste.jsonl", "--name", "taste"]);
    assert!(text.contains("train, to train on: 27 entries"), "{text}");

    // An ordinary training on the text.
    let bytes = fs::read(lab.path("lab/recipes/default.json")).unwrap();
    let mut plain = Recipe::from_json(&bytes).unwrap();
    plain.data = "data/story.json".to_owned();
    plain.steps = STEPS;
    plain.checkpoint_every = 4;
    let file = lab.save("plain", &plain);
    let (first, resumed) = lab.whole_and_resumed(&file, 3);
    let evaluated = lab.on(&["evaluate", "--run", &first]);
    assert!(evaluated.contains("on the split \"validation\" of "));
    let loss = word_after(&evaluated, "  loss ");
    assert!(loss.parse::<f64>().unwrap().is_finite(), "{evaluated}");
    let again = lab.on(&["evaluate", "--run", &resumed]);
    assert_eq!(word_after(&again, "  loss "), loss);

    // A group of three seeds, stopped in its first run. The member with the seed of the recipe
    // is the same training as the run of its own.
    let seed = plain.seed;
    let seeds = format!("{}-{}", seed - 1, seed + 1);
    let stopped = lab.on(&[
        "run",
        "--recipe",
        &file,
        "--seeds",
        &seeds,
        "--stop-after",
        "3",
    ]);
    let group = word_after(&stopped, "made the group ").to_owned();
    let text = lab.on(&["resume-group", "--group", &group]);
    assert!(text.contains("every run of the group"), "{text}");
    let member = word_after(&text, &format!("seed {seed}: run "));
    assert_eq!(lab.steps(member), lab.steps(&first));
    assert!(lab.checkpoint(member, STEPS) == lab.checkpoint(&first, STEPS));
    let other = word_after(&text, &format!("seed {}: run ", seed + 1));
    assert_ne!(lab.steps(other), lab.steps(&first));
    let summary = lab.on(&["group", "--group", &group, "--data", "data/story.json"]);
    assert!(summary.contains("3 of 3 runs counted"), "{summary}");
    assert!(summary.contains(" ± "), "{summary}");

    // An adapter on the run of one's own.
    let mut adapted = plain.clone();
    adapted.start = Some(StartWeights::Run {
        run: first.clone(),
        step: None,
    });
    adapted.adapter = Some(LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "hidden/weight".to_owned(),
            block: None,
        }],
    });
    let (with_adapter, _) = lab.whole_and_resumed(&lab.save("adapter", &adapted), 5);
    assert_ne!(lab.steps(&with_adapter), lab.steps(&first));

    // Preferences on the pairs, with an adapter on the same run.
    let mut preferring = adapted.clone();
    preferring.data = "data/taste.json".to_owned();
    preferring.batch = 2;
    preferring.preference = Some(PreferenceSpec { beta: 0.1 });
    let file = lab.save("taste", &preferring);
    let checked = lab.on(&["check", "--recipe", &file]);
    assert!(checked.contains("data: 27 preference pairs"), "{checked}");
    let (tasteful, tasteful_resumed) = lab.whole_and_resumed(&file, 3);
    let judged = lab.on(&["evaluate", "--run", &tasteful]);
    let share = word_after(&judged, "prefers the preferred answer in ");
    assert!(
        (0.0..=100.0).contains(&share.parse::<f64>().unwrap()),
        "{judged}"
    );
    assert!(judged.contains("over 3 pairs"), "{judged}");

    // The loss of the template, written as a formula, gives the same numbers.
    fs::create_dir_all(lab.path("lab/blocks")).unwrap();
    fs::write(
        lab.path("lab/blocks/my_text_loss.toml"),
        "schema_version = 1\nid = \"my_text_loss\"\nkind = \"loss\"\ntitle = \"My loss\"\n\
         summary = \"How surprised the model is by the next byte.\"\n\
         source = \"-mean(pick(log_softmax(pred), target))\"\n",
    )
    .unwrap();
    assert!(lab.on(&["blocks"]).contains("formula: accepted"));
    let mut own = plain.clone();
    own.loss = BlockUse {
        id: BlockId::new("my_text_loss"),
        params: BTreeMap::new(),
    };
    let (own_loss, _) = lab.whole_and_resumed(&lab.save("own-loss", &own), 5);
    assert_eq!(lab.steps(&own_loss), lab.steps(&first));

    // The adapted model answers, and the run that was stopped answers the same.
    let ask = |run: &str| lab.on(&["try", "--run", run, "--length", "8", "say 7: "]);
    let answer = ask(&tasteful);
    assert!(
        answer.contains("the first token could have been:"),
        "{answer}"
    );
    assert_eq!(ask(&tasteful_resumed), answer);

    // Both are exported as the same model, and not as the one they started from.
    let weights = lab.export(&tasteful, "model");
    assert!(lab.path("model/adapter.safetensors").is_file());
    assert!(lab.export(&tasteful_resumed, "model-resumed") == weights);
    assert!(lab.export(&first, "model-first") != weights);

    // Nothing was lost on the way: two runs of each of the four recipes and three of the group.
    let runs = lab.on(&["runs"]);
    let done = format!("  finished  {STEPS}/{STEPS} steps");
    assert_eq!(runs.matches(&done).count(), 11, "{runs}");
}
