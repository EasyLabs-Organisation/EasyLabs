//! The commands for other machines, from the outside. No test connects to anything: a machine
//! that cannot compute is refused before that.

use easylabs_ir::{
    DatasetFormat, DatasetManifest, EngineInfo, Event, Graph, Hardware, JsonFile, Recipe,
    RunManifest, SCHEMA_VERSION, SafetyProfile, StartWeights, fingerprint,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// A settings folder and a project for one test, removed again when the test ends in any way.
struct Desk {
    root: PathBuf,
}

impl Desk {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "easylabs-cli-machines-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let desk = Self { root };
        desk.ok(&["new", "--folder", "lab"]);
        desk
    }

    /// Runs `easylabs` and returns whether it succeeded and all it wrote.
    fn call(&self, arguments: &[&str]) -> (bool, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_easylabs"))
            .current_dir(&self.root)
            .env("EASYLABS_HOME", self.home())
            .env("EASYLABS_MACHINE_WORKER", self.root.join("missing"))
            .stdin(Stdio::null())
            .args(arguments)
            .output()
            .unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (
            output.status.success(),
            text(&output.stdout) + &text(&output.stderr),
        )
    }

    fn ok(&self, arguments: &[&str]) -> String {
        let (success, text) = self.call(arguments);
        assert!(success, "{arguments:?}: {text}");
        text
    }

    fn refused(&self, arguments: &[&str], code: &str) -> String {
        let (success, text) = self.call(arguments);
        assert!(!success && text.contains(code), "{arguments:?}: {text}");
        text
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn add(&self) -> String {
        self.ok(&[
            "machine-add",
            "--name",
            "Attic",
            "--host",
            "lab.example",
            "--user",
            "anna",
        ])
    }

    /// Notes what a check of the machine would have found, with the graphics cards `cards`.
    fn note_check(&self, cards: &[&str]) {
        let list = self.home().join("machines.json");
        let mut file: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        let cards: Vec<Value> = cards
            .iter()
            .map(|name| json!({"name": name, "memory_mib": 24_576}))
            .collect();
        file["machines"][0]["check"] = json!({
            "at_unix": 1_766_400_000,
            "system": "Linux",
            "architecture": "x86_64",
            "memory_mib": 32_000,
            "cards": cards,
        });
        fs::write(&list, file.to_string()).unwrap();
    }

    /// Puts the run `run` into the project as the core leaves one that was paused: each of
    /// `devices` computed one step of it and the checkpoint after that step.
    fn paused_run(&self, run: &str, devices: &[&str]) {
        let lab = self.root.join("lab");
        let folder = lab.join("runs").join(run);
        fs::create_dir_all(&folder).unwrap();
        let copy = |file: &str, name: &str| {
            let bytes = fs::read(lab.join(file)).unwrap();
            fs::write(folder.join(name), &bytes).unwrap();
            bytes
        };
        let recipe = Recipe::from_json(&copy("recipes/default.json", "recipe.json")).unwrap();
        let graph = Graph::from_json(&copy(&recipe.graph, "graph.json")).unwrap();
        let data = DatasetManifest::from_json(&copy(&recipe.data, "dataset.json")).unwrap();
        let manifest = RunManifest {
            schema_version: SCHEMA_VERSION,
            run_id: run.to_owned(),
            created_utc: "2026-12-22T08:00:00Z".to_owned(),
            recipe_sha256: recipe.fingerprint().unwrap(),
            graph_sha256: graph.fingerprint().unwrap(),
            dataset_sha256: data.fingerprint().unwrap(),
            blocks: Vec::new(),
            engine: EngineInfo {
                name: "burn".to_owned(),
                version: "1".to_owned(),
            },
            device: devices[0].to_owned(),
            profile: SafetyProfile::Learning,
            free_profile_confirmed: false,
            limits: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            start: None,
            files: Vec::new(),
        };
        let record = manifest.record_fingerprint().unwrap();
        let mut log = String::new();
        for (step, device) in (1_u64..).zip(devices) {
            let file = format!("checkpoints/part{step}/step{step}.safetensors");
            let weights = format!("stands for the weights after step {step}");
            let path = folder.join(&file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &weights).unwrap();
            let events = [
                Event::Started {
                    schema_version: SCHEMA_VERSION,
                    run_id: run.to_owned(),
                    step: step - 1,
                    device: (*device).to_owned(),
                    inputs_sha256: Some(record.clone()),
                },
                Event::Step {
                    step,
                    loss: 1.0,
                    learning_rate: 0.01,
                },
                Event::Checkpoint {
                    step,
                    file,
                    sha256: fingerprint(weights.as_bytes()),
                },
                Event::Cancelled { step },
            ];
            for event in &events {
                log.push_str(&event.to_line().unwrap());
            }
        }
        fs::write(folder.join("events.jsonl"), log).unwrap();
        fs::write(folder.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    }

    /// Puts the run `run` into the project as one that was sent to the machine and of which
    /// nothing came back, with `left` still there. Returns the note about that and what it holds.
    fn sent_run(&self, run: &str, left: &str) -> (PathBuf, String) {
        let folder = self.root.join("lab").join("runs").join(run);
        fs::create_dir_all(&folder).unwrap();
        let note = folder.join("remote.json");
        let text = format!(
            "{{\"schema_version\": 1, \"machine\": \"Attic\", \"connection\": \"c1\", \
             \"place\": \"easylabs-{run}-part1-6f\", \"segment\": 1, \"left\": \"{left}\"}}"
        );
        fs::write(&note, &text).unwrap();
        (note, text)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn any_run(project: &Path) -> bool {
    fs::read_dir(project.join("runs")).is_ok_and(|mut entries| entries.next().is_some())
}

#[test]
fn a_machine_is_entered_listed_and_removed_without_connecting() {
    let desk = Desk::new("list");
    assert!(desk.ok(&["machines"]).contains("no other machine"));
    let added = desk.add();
    assert!(
        added.contains("anna@lab.example  /home/anna/easylabs"),
        "{added}"
    );
    let listed = desk.ok(&["machines"]);
    assert!(listed.contains("Attic"), "{listed}");
    assert!(
        listed.contains("easylabs machine-check --name Attic"),
        "{listed}"
    );
    desk.refused(
        &[
            "machine-add",
            "--name",
            "attic",
            "--host",
            "other.example",
            "--user",
            "anna",
        ],
        "EL-REMOTE-113",
    );
    desk.refused(
        &[
            "machine-add",
            "--name",
            "Cellar",
            "--host",
            "-oProxyCommand=x",
            "--user",
            "anna",
        ],
        "EL-REMOTE-101",
    );
    let removed = desk.ok(&["machine-remove", "--name", "Attic"]);
    // The only way back to a run that computes there.
    assert!(
        removed.contains("under the same name and with the same connection"),
        "{removed}"
    );
    assert!(desk.ok(&["machines"]).contains("no other machine"));
    desk.refused(&["machine-remove", "--name", "Attic"], "EL-REMOTE-114");
    desk.refused(&["machine-check", "--name", "Attic"], "EL-REMOTE-114");
}

#[test]
fn a_run_goes_only_to_a_machine_that_was_checked_and_leaves_nothing_behind_if_refused() {
    let desk = Desk::new("run");
    let on_attic = ["run", "--project", "lab", "--on", "Attic"];
    desk.refused(&on_attic, "EL-REMOTE-114");
    desk.add();
    desk.refused(&on_attic, "EL-REMOTE-115");
    desk.note_check(&[]);
    assert!(desk.ok(&["machines"]).contains("32000 MiB of memory"));
    desk.refused(&on_attic, "EL-REMOTE-117");
    let both = desk.refused(
        &["run", "--project", "lab", "--on", "Attic", "--seeds", "1,2"],
        "--on",
    );
    assert!(both.contains("--seeds"), "{both}");
    assert!(!any_run(&desk.root.join("lab")));
}

/// Text after ready-made numbers may teach the model nonsense, and nothing fails: that is said for
/// a run on a machine as for one on this computer, and before anything goes there.
#[test]
fn a_run_on_a_machine_warns_about_text_after_ready_made_numbers() {
    let desk = Desk::new("numbers");
    let lab = desk.root.join("lab");
    let text = Recipe::from_json(&fs::read(lab.join("recipes/default.json")).unwrap()).unwrap();
    let data = fs::read(lab.join(&text.data)).unwrap();
    let numbers = DatasetManifest {
        name: "numbers".to_owned(),
        format: DatasetFormat::JsonLines,
        ..DatasetManifest::from_json(&data).unwrap()
    };
    // The run learned from what the file said then; now it says that the data are text.
    fs::write(lab.join(&text.data), numbers.to_json().unwrap()).unwrap();
    desk.paused_run("r1", &["CPU (Burn Flex)"]);
    fs::write(lab.join(&text.data), &data).unwrap();
    let recipe = Recipe {
        start: Some(StartWeights::Run {
            run: "r1".to_owned(),
            step: None,
        }),
        ..text
    };
    fs::write(lab.join("recipes/after.json"), recipe.to_json().unwrap()).unwrap();
    desk.add();
    let (success, said) = desk.call(&[
        "run",
        "--project",
        "lab",
        "--recipe",
        "recipes/after.json",
        "--on",
        "Attic",
    ]);
    assert!(!success, "{said}");
    let warning = "warning: the run r1 learned from ready-made numbers (dataset numbers)";
    assert!(said.contains(warning), "{said}");
}

/// Two graphics cards, as their driver names them.
const CARDS: [&str; 2] = ["NVIDIA GeForce RTX 3090", "NVIDIA RTX A6000"];

/// `card` as the record and the log of a run name it.
fn recorded(card: &str) -> String {
    format!("{card} (Vulkan, driver NVIDIA 595.71)")
}

/// The command that continues `run` on the machine, and the same with the consent to another
/// device.
fn go_on(run: &str) -> (Vec<&str>, Vec<&str>) {
    let command = vec!["resume", "--project", "lab", "--run", run, "--on", "Attic"];
    let agreed = [&command[..], &["--allow-other-device"]].concat();
    (command, agreed)
}

/// Continuing a run ends with this code once nothing but the program for the machine is
/// missing: past every question about the device, and before anything is sent.
const READY: &str = "EL-REMOTE-117";

#[test]
fn a_run_goes_on_with_another_graphics_card_only_with_the_consent_to_that() {
    let desk = Desk::new("other-card");
    desk.add();
    desk.paused_run("r1", &[&recorded(CARDS[0])]);
    let (command, agreed) = go_on("r1");
    let others: [(&[&str], &str); 2] = [
        (&CARDS[1..], CARDS[1]),
        (&[], "a machine without a graphics card"),
    ];
    for (cards, found) in others {
        desk.note_check(cards);
        let said = desk.refused(&command, "EL-CORE-026");
        assert!(said.contains(CARDS[0]) && said.contains(found), "{said}");
        assert!(
            said.contains(&format!("easylabs {}", agreed.join(" "))),
            "{said}"
        );
        // Nothing was said about files that go there, so nothing was about to go.
        assert!(!said.contains("to Attic"), "{said}");
        desk.refused(&agreed, READY);
    }
    desk.note_check(&CARDS);
    desk.refused(&command, READY);
    // Every machine has a processor.
    desk.note_check(&[]);
    desk.paused_run("r2", &["CPU (Burn Flex)"]);
    desk.refused(&go_on("r2").0, READY);
}

#[test]
fn a_run_goes_on_with_the_graphics_card_of_its_last_checkpoint() {
    let desk = Desk::new("moved-card");
    desk.add();
    // It began on the first card and went on with the second one.
    desk.paused_run("r1", &[&recorded(CARDS[0]), &recorded(CARDS[1])]);
    let (command, _) = go_on("r1");
    desk.note_check(&CARDS[1..]);
    desk.refused(&command, READY);
    desk.note_check(&CARDS[..1]);
    let said = desk.refused(&command, "EL-CORE-026");
    assert!(
        said.contains(&format!("computed on \"{}", CARDS[1])),
        "{said}"
    );
}

#[test]
fn a_run_is_given_up_only_with_the_word_for_it_and_without_connecting() {
    let desk = Desk::new("give-up");
    let give_up = ["give-up", "--project", "lab", "--run", "r1"];
    let confirmed = [&give_up[..], &["--confirm-loss"]].concat();
    desk.refused(&confirmed, "EL-CORE-183");
    let (note, text) = desk.sent_run("r1", "run");
    let said = desk.refused(&give_up, "--confirm-loss");
    assert!(
        said.contains("still computes on Attic, it goes on") && said.contains("is lost"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
    let done = desk.ok(&confirmed);
    assert!(
        done.contains("easylabs-r1-part1-6f") && done.contains("no checkpoint"),
        "{done}"
    );
    assert!(!any_run(&desk.root.join("lab")));
    desk.refused(&confirmed, "EL-CORE-183");
}

/// The connection entered now has another identifier than the one the run was sent over. Whether
/// it still leads to the same machine only the user can say.
#[test]
fn a_run_is_looked_for_over_another_connection_only_if_the_user_says_it_is_the_same_machine() {
    let desk = Desk::new("same-machine");
    desk.add();
    let (note, text) = desk.sent_run("r1", "run");
    let reconnect = ["reconnect", "--project", "lab", "--run", "r1"];
    let agreed = [&reconnect[..], &["--same-machine"]].concat();
    let said = desk.refused(&reconnect, "EL-CORE-185");
    assert!(
        said.contains(&format!("easylabs {}", agreed.join(" "))),
        "{said}"
    );
    // Past the question about the connection: only the check of the machine is missing.
    let said = desk.refused(&agreed, "EL-REMOTE-115");
    assert!(!said.contains("EL-CORE-185"), "{said}");
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
}

/// Whoever pauses a run on another machine connects to it for that. So everything that keeps
/// somebody from connecting is said in the same way, with the command that pauses.
#[test]
fn a_run_is_paused_on_its_machine_over_the_connection_it_was_sent_with() {
    let desk = Desk::new("pause");
    desk.add();
    let pause = ["pause", "--project", "lab", "--run", "r1"];
    let agreed = [&pause[..], &["--same-machine"]].concat();
    desk.refused(&pause, "EL-CORE-183");
    let (note, text) = desk.sent_run("r1", "run");
    let said = desk.refused(&pause, "EL-CORE-185");
    assert!(
        said.contains(&format!("easylabs {}", agreed.join(" "))),
        "{said}"
    );
    let said = desk.refused(&agreed, "EL-REMOTE-115");
    assert!(!said.contains("EL-CORE-185"), "{said}");
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
}

/// The window or another command follows the run and holds its lock. Waiting until that ends, as
/// the error says, would let the run compute to its end.
#[test]
fn whoever_cannot_pause_a_run_because_it_is_followed_learns_what_to_do() {
    let desk = Desk::new("pause-followed");
    desk.add();
    desk.note_check(&[]);
    let (note, text) = desk.sent_run("r1", "run");
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(note.with_file_name("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    let said = desk.refused(
        &["pause", "--project", "lab", "--run", "r1", "--same-machine"],
        "EL-CORE-005",
    );
    assert!(
        said.contains("pause it in the window if it is open") && said.contains("end that command"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
}

#[test]
fn a_run_whose_note_cannot_be_read_goes_on_only_after_it_is_given_up() {
    let desk = Desk::new("unreadable-note");
    desk.add();
    desk.paused_run("r1", &["CPU (Burn Flex)"]);
    let run = desk.root.join("lab").join("runs").join("r1");
    let note = run.join("remote.json");
    // Cut short, as by a full disk.
    let text = "{\"schema_version\": 1, \"machine\": \"Att";
    fs::write(&note, text).unwrap();
    let listed = desk.ok(&["runs", "--project", "lab"]);
    assert!(
        listed.contains("on an unknown machine, where it may still compute"),
        "{listed}"
    );
    let with = |command| [command, "--project", "lab", "--run", "r1"];
    desk.refused(&with("resume"), "EL-CORE-189");
    desk.refused(&go_on("r1").0, "EL-CORE-189");
    let said = desk.refused(&with("reconnect"), "EL-CORE-189");
    assert!(
        said.contains("remote.json") && said.contains("give the run up"),
        "{said}"
    );
    let said = desk.refused(&with("give-up"), "--confirm-loss");
    assert!(
        said.contains("still computes on an unknown machine, it goes on"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), text);

    let done = desk.ok(&[&with("give-up")[..], &["--confirm-loss"]].concat());
    assert!(
        done.contains("easylabs-r1-part*") && done.contains("from step 1"),
        "{done}"
    );
    assert!(!note.exists());
    let kept = fs::read_to_string(run.join("remote.unreadable-1.json"));
    assert_eq!(kept.unwrap(), text);
    let listed = desk.ok(&["runs", "--project", "lab"]);
    assert!(!listed.contains("machine"), "{listed}");
}

#[test]
fn a_run_does_not_go_on_here_while_files_of_it_may_be_on_a_machine() {
    let desk = Desk::new("files-there");
    let (note, text) = desk.sent_run("r1", "files");
    let listed = desk.ok(&["runs", "--project", "lab"]);
    assert!(listed.contains("files of it may be left"), "{listed}");
    let said = desk.refused(
        &["resume", "--project", "lab", "--run", "r1"],
        "EL-CORE-187",
    );
    assert!(
        said.contains("connect to the run") && said.contains("give it up"),
        "{said}"
    );
    let way_back = "easylabs reconnect --project lab --run r1";
    assert!(said.contains(way_back), "{said}");
    // Nor does it on a machine, for the same reason: this project has the run.
    desk.refused(&go_on("r1").0, "EL-CORE-187");
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
}

/// Without `--on` a run goes on on this computer, also one that was paused on a machine. Whether
/// it computes here does not matter: how it goes on there is said before that.
#[test]
fn a_run_that_was_paused_on_a_machine_says_how_it_goes_on_there() {
    let desk = Desk::new("way-there");
    let here = ["resume", "--project", "lab", "--run", "r1"];
    let there = "easylabs resume --project lab --run r1 --on Attic";
    desk.paused_run("r1", &["CPU (Burn Flex)"]);
    let (_, said) = desk.call(&here);
    assert!(!said.contains("--on"), "it never left: {said}");

    let desk = Desk::new("way-there-paused");
    desk.paused_run("r1", &["CPU (Burn Flex)"]);
    desk.sent_run("r1", "nothing");
    let (_, said) = desk.call(&here);
    assert!(!said.contains("--on"), "nobody knows Attic: {said}");

    let desk = Desk::new("way-there-entered");
    desk.add();
    desk.paused_run("r1", &["CPU (Burn Flex)"]);
    desk.sent_run("r1", "nothing");
    let (_, said) = desk.call(&here);
    assert!(said.contains(there), "{said}");

    // Its last part was computed on this computer.
    let desk = Desk::new("way-there-back");
    desk.add();
    desk.paused_run("r1", &["CPU (Burn Flex)", "CPU (Burn Flex)"]);
    desk.sent_run("r1", "nothing");
    let (_, said) = desk.call(&here);
    assert!(!said.contains("--on"), "{said}");
}
