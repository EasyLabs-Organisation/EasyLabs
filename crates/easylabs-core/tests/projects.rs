//! Project folders, trust, recipes, imports and the run list, without a worker that
//! computes.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, JobEnd, PROJECT_FILE, RUNS_FOLDER, RunOptions, RunState, templates};
use easylabs_ir::{
    Graph, Hardware, ProjectFile, ProjectTrust, RequestedProfile, SafetyProfile, TomlFile,
};
use std::fs;

fn core(scratch: &Scratch, settings: &str) -> Core {
    Core::new(config(&scratch.path(settings), no_worker()))
}

#[test]
fn a_project_is_made_from_the_template_and_opened_again() {
    let scratch = Scratch::new("template");
    let core = core(&scratch, "settings");
    let listed = core.templates().unwrap();
    assert_eq!(listed, templates().unwrap());
    assert!(listed.iter().any(|template| template.id == "tiny-bytes"));
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "", "tiny-bytes").unwrap();
    assert_eq!(project.file.name, "lab");
    assert_eq!(project.graphs, ["graphs/main.json"]);
    assert_eq!(project.recipes, ["recipes/default.json"]);
    assert_eq!(project.datasets, ["data/tiny.json"]);
    assert!(project.blocks.is_empty());
    assert_eq!(
        project.trust,
        ProjectTrust::Approved {
            up_to: SafetyProfile::Learning
        }
    );
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Learning));
    let opened = core.open_project(&folder).unwrap();
    assert_eq!(opened, project);
    let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    assert_eq!(recipe.steps, 30);
    assert_eq!(recipe.graph, "graphs/main.json");
    assert!(core.runs(&project).unwrap().is_empty());
}

#[test]
fn a_full_folder_an_unknown_template_and_a_plain_folder_are_refused() {
    let scratch = Scratch::new("refused");
    let core = core(&scratch, "settings");
    let full = scratch.path("full");
    fs::create_dir_all(&full).unwrap();
    fs::write(full.join("notes.txt"), b"mine").unwrap();
    let error = core.create_project(&full, "x", "tiny-bytes").unwrap_err();
    assert_eq!(error.code(), "EL-CORE-003", "{error}");
    // The message names the folder, not the folders of the machine it lies in.
    let message = error.to_string();
    assert!(message.contains("\"full\""), "{message}");
    let machine = scratch.path("").display().to_string();
    let machine = machine.trim_end_matches(['\\', '/']);
    assert!(!message.contains(machine), "{message}");
    assert_eq!(fs::read_dir(&full).unwrap().count(), 1);
    let error = core
        .create_project(&scratch.path("new"), "x", "giant")
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-004", "{error}");
    for template in templates().unwrap() {
        assert!(error.to_string().contains(template.id), "{error}");
    }
    assert!(!scratch.path("new").exists());
    let error = core.open_project(&full).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-002", "{error}");
}

#[test]
fn a_project_that_cannot_be_approved_names_the_temporary_files_that_stay() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let scratch = Scratch::new("unapproved");
    // The settings cannot be written: where their folder belongs is a file.
    fs::write(scratch.path("settings"), b"no folder").unwrap();
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let held = FileSystem::keeping_temporary_files("held open");
    let error =
        on_this_thread(held, || core.create_project(&folder, "lab", "tiny-bytes")).unwrap_err();
    let left = error.left_over();
    let shown: Vec<&str> = left.iter().map(|left| left.shown.as_str()).collect();
    assert!(
        shown.iter().any(|name| name.starts_with(".easylabs.toml.")),
        "{error}"
    );
    assert!(
        shown
            .iter()
            .any(|name| name.starts_with("graphs/.main.json.")),
        "{error}"
    );
    assert!(
        left.iter()
            .all(|left| fs::symlink_metadata(&left.path).is_ok()),
        "{error}"
    );
    assert!(error.to_string().contains("held open"), "{error}");
}

#[test]
fn a_folder_made_by_another_user_is_read_only_until_it_is_trusted() {
    let scratch = Scratch::new("trust");
    let maker = core(&scratch, "maker");
    let folder = scratch.path("lab");
    maker.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let other = core(&scratch, "other");
    let project = other.open_project(&folder).unwrap();
    assert_eq!(project.trust, ProjectTrust::ReadOnly);
    assert_eq!(project.effective.profile(), None);
    let recipe = other.load_recipe(&project, "recipes/default.json").unwrap();
    let error = other
        .start_run(&project, &recipe, RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    assert!(!folder.join(RUNS_FOLDER).exists());
    let trusted = other
        .trust_project(&folder, SafetyProfile::Standard)
        .unwrap();
    // A new project asks for the standard profile, so here the approval decides.
    assert_eq!(trusted.effective.profile(), Some(SafetyProfile::Standard));
    // Once the file asks for the learning profile, the stricter of wish and approval holds.
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Learning);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let trusted = other
        .trust_project(&folder, SafetyProfile::Standard)
        .unwrap();
    assert_eq!(trusted.effective.profile(), Some(SafetyProfile::Learning));
}

#[test]
fn the_free_profile_needs_the_confirmation_of_the_user_for_each_run() {
    let scratch = Scratch::new("free");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = core.trust_project(&folder, SafetyProfile::Free).unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Free));
    let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    let error = core
        .start_run(&project, &recipe, RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-322", "{error}");
    assert_eq!(fs::read_dir(folder.join(RUNS_FOLDER)).unwrap().count(), 0);
    // Confirmed, the run starts; the worker program is missing, so it ends with that code
    // and leaves no run folder behind.
    let options = RunOptions {
        confirm_free: true,
        stop_after: None,
        allow_other_device: false,
    };
    let job = core.start_run(&project, &recipe, options).unwrap();
    match job.wait_with(&mut |_| {}) {
        JobEnd::Failed(failure) => assert_eq!(failure.code, "EL-CORE-009", "{failure}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read_dir(folder.join(RUNS_FOLDER)).unwrap().count(), 0);
    let trust = fs::read_to_string(scratch.path("settings/trust.json")).unwrap();
    assert!(trust.contains(job.run_id()), "{trust}");
}

#[test]
fn a_graph_of_the_earlier_application_is_imported_with_the_settings_it_drops() {
    let scratch = Scratch::new("import");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let legacy = scratch.path("old.json");
    fs::write(
        &legacy,
        br#"{
  "schema": "easy-labs-tensor-graph-v1",
  "batch": 12,
  "context": 16,
  "vocab": 16,
  "nodes": [
    { "id": "tokens", "op": "input_ids", "inputs": [], "options": {} },
    { "id": "layer_01", "op": "embedding", "inputs": ["tokens"], "options": { "width": 8 } },
    { "id": "layer_02", "op": "head", "inputs": ["layer_01"], "options": {} }
  ],
  "output": "layer_02"
}"#,
    )
    .unwrap();
    let report = core.import_graph(&project, &legacy, "old").unwrap();
    assert_eq!(report.graph, "graphs/old.json");
    assert_eq!(report.nodes, 3);
    assert_eq!(report.dropped, ["batch = 12"]);
    let graph = Graph::from_json(&fs::read(folder.join("graphs/old.json")).unwrap()).unwrap();
    assert_eq!(graph.name, "old");
    // An existing graph is never replaced.
    let error = core.import_graph(&project, &legacy, "old").unwrap_err();
    assert_eq!(error.code(), "EL-CORE-008", "{error}");
    let error = core
        .import_graph(&project, &legacy, "../escape")
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
}

#[test]
fn a_run_with_damaged_files_is_listed_with_its_problem() {
    let scratch = Scratch::new("listing");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let run = folder.join("runs/run-20260101-000000");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("manifest.json"), b"{ not json").unwrap();
    fs::write(
        run.join("events.jsonl"),
        b"{\"event\":\"started\",\"schema_version\":1,\"run_id\":\"run-20260101-000000\",\"step\":0,\"device\":\"cpu\"}\n",
    )
    .unwrap();
    fs::create_dir_all(folder.join("runs/not a run name")).unwrap();
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    let summary = &runs[0];
    assert_eq!(summary.run_id, "run-20260101-000000");
    assert_eq!(summary.state, RunState::Damaged);
    assert_eq!(summary.segments, 1);
    let problem = summary.problem.as_ref().unwrap();
    assert!(problem.code.starts_with("EL-IR-"), "{problem}");
    let error = core
        .run_detail(&project, "run-20260101-000000")
        .unwrap_err();
    assert!(error.code().starts_with("EL-IR-"), "{error}");
    let error = core.run_detail(&project, "missing").unwrap_err();
    assert_eq!(error.code(), "EL-CORE-006", "{error}");
}

/// The profile of a new project has small budgets, but what the user made there is listed all
/// the same: a run that is missing from the list looks lost.
#[test]
fn every_run_graph_and_recipe_is_listed_whatever_the_profile() {
    let scratch = Scratch::new("listed");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Learning));
    let hardware = Hardware { memory_mib: 16_384 };
    let budget = SafetyProfile::Learning.limits(&hardware).files.max_entries;
    let made = budget + 6;
    let graph = fs::read(folder.join("graphs/main.json")).unwrap();
    let recipe = fs::read(folder.join("recipes/default.json")).unwrap();
    let mut names = Vec::new();
    for number in 0..made {
        let name = format!("run-20260101-{number:06}");
        let run = folder.join(RUNS_FOLDER).join(&name);
        fs::create_dir_all(&run).unwrap();
        fs::write(run.join("manifest.json"), b"{ not json").unwrap();
        names.push(name);
        fs::write(folder.join(format!("graphs/try-{number}.json")), &graph).unwrap();
        fs::write(folder.join(format!("recipes/try-{number}.json")), &recipe).unwrap();
    }
    let project = core.open_project(&folder).unwrap();
    assert_eq!(project.graphs.len(), made + 1);
    assert_eq!(project.recipes.len(), made + 1);
    let listed = |cancelled: &dyn Fn() -> bool| -> Vec<String> {
        let runs = core.runs_until(&project, cancelled).unwrap();
        runs.into_iter().map(|summary| summary.run_id).collect()
    };
    assert_eq!(listed(&|| false), names);
    assert_eq!(core.runs(&project).unwrap().len(), made);
    // A cancel ends the reading between two runs.
    let asked = std::cell::Cell::new(0);
    let after_three = || {
        asked.set(asked.get() + 1);
        asked.get() > 3
    };
    assert_eq!(listed(&after_three), names[..3]);
}

/// Whoever knows which runs changed reads only those again: the whole list takes long where the
/// runs are many or large.
#[test]
fn only_the_runs_asked_for_are_read() {
    let scratch = Scratch::new("runs-among");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    for name in ["run-1", "run-2", "run-3"] {
        let run = folder.join(RUNS_FOLDER).join(name);
        fs::create_dir_all(&run).unwrap();
        fs::write(run.join("manifest.json"), b"{ not json").unwrap();
    }
    let all = core.runs(&project).unwrap();
    assert_eq!(all.len(), 3);
    let read = std::cell::Cell::new(0);
    let among = |names: &[&str]| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        // The question whether to go on comes before each run that is read.
        let go_on = || {
            read.set(read.get() + 1);
            false
        };
        core.runs_among(&project, &names, &go_on).unwrap()
    };
    let some = among(&["run-3", "run-1", "run-gone", "../runs/run-2"]);
    assert_eq!(some, [all[0].clone(), all[2].clone()]);
    assert_eq!(read.get(), 2);
    assert!(among(&[]).is_empty());
    assert_eq!(read.get(), 2);
}

#[test]
fn the_core_can_be_shared_between_threads_and_a_job_handle_moved() {
    fn shared<T: Send + Sync + 'static>() {}
    fn moved<T: Send + 'static>() {}
    shared::<Core>();
    moved::<easylabs_core::JobHandle>();
    shared::<easylabs_core::CoreError>();
}

#[test]
fn the_settings_never_grow_beyond_what_they_can_be_read_with() {
    let scratch = Scratch::new("settings-size");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    // Decisions about many other folders fill the settings up to just below their limit.
    let path = scratch.path("settings/trust.json");
    let mut trust: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let entry = trust["projects"][0].clone();
    let limit = easylabs_ir::MAX_JSON_BYTES;
    let size = |trust: &serde_json::Value| serde_json::to_vec_pretty(trust).unwrap().len() + 1;
    let folder_of = |number: usize, pad: usize| {
        serde_json::Value::from(format!(
            "X:/elsewhere/project-{number:06}{}",
            "x".repeat(pad)
        ))
    };
    let empty = size(&trust);
    let mut one = entry.clone();
    one["folder"] = folder_of(0, 0);
    trust["projects"].as_array_mut().unwrap().push(one.clone());
    let each = size(&trust) - empty;
    let count = (limit - empty) / each - 1;
    for number in 1..count {
        let mut other = entry.clone();
        other["folder"] = folder_of(number, 0);
        trust["projects"].as_array_mut().unwrap().push(other);
    }
    // The last folder name fills the settings up to 10 bytes below their limit.
    let pad = limit - 10 - size(&trust);
    let last = trust["projects"].as_array().unwrap().len() - 1;
    trust["projects"][last]["folder"] = folder_of(count, pad);
    let mut bytes = serde_json::to_vec_pretty(&trust).unwrap();
    bytes.push(b'\n');
    assert_eq!(bytes.len(), limit - 10);
    fs::write(&path, &bytes).unwrap();
    core.open_project(&folder).unwrap();
    // One more decision does not fit: it is refused, and the settings stay readable.
    let other = scratch.path("other");
    let made = core.create_project(&other, "other", "tiny-bytes");
    let error = made.unwrap_err();
    assert_eq!(error.code(), "EL-CORE-018", "{error}");
    assert!(fs::read(&path).unwrap().len() <= limit);
    let project = core.open_project(&folder).unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Learning));
    core.trust_project(&folder, SafetyProfile::Learning)
        .unwrap();
}

#[test]
fn a_run_that_cannot_be_prepared_records_no_confirmation_of_the_free_profile() {
    let scratch = Scratch::new("free-refused");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = core.trust_project(&folder, SafetyProfile::Free).unwrap();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.graph = "graphs/missing.json".to_owned();
    let options = RunOptions {
        confirm_free: true,
        stop_after: None,
        allow_other_device: false,
    };
    let error = core.start_run(&project, &recipe, options).unwrap_err();
    assert!(error.code().starts_with("EL-IR-"), "{error}");
    assert_eq!(fs::read_dir(folder.join(RUNS_FOLDER)).unwrap().count(), 0);
    let trust: serde_json::Value =
        serde_json::from_slice(&fs::read(scratch.path("settings/trust.json")).unwrap()).unwrap();
    assert_eq!(trust["free_runs"], serde_json::json!([]), "{trust}");
}

#[test]
fn a_lock_of_the_settings_held_elsewhere_keeps_no_project_from_opening_and_ends_a_change_in_an_error()
 {
    let scratch = Scratch::new("settings-held");
    let core = core(&scratch, "settings");
    let folder = core
        .create_project(&scratch.path("project"), "", "tiny-bytes")
        .unwrap()
        .folder;
    // Another program holds the lock of the settings and does not let go.
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(scratch.path("settings/trust.lock"))
        .unwrap();
    lock.lock().unwrap();
    // Reading the decisions does not wait for it.
    let asked = std::time::Instant::now();
    let opened = core.open_project(&folder);
    let took = asked.elapsed();
    assert!(opened.is_ok(), "{opened:?}");
    assert!(
        took < std::time::Duration::from_secs(3),
        "opening took {took:?}"
    );
    // A change waits a bounded time for it and then says why it was not made.
    let (done, ended) = std::sync::mpsc::channel();
    let waiting = std::thread::spawn(move || {
        let _ = done.send(
            core.trust_project(&folder, SafetyProfile::Learning)
                .map(|_| ()),
        );
    });
    let outcome = ended.recv_timeout(std::time::Duration::from_secs(60));
    lock.unlock().unwrap();
    let error = outcome
        .expect("a change waits without end for the lock of the settings")
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-018", "{error}");
    assert!(error.to_string().contains("in use"), "{error}");
    waiting.join().unwrap();
}

#[test]
fn a_project_opens_while_the_settings_folder_cannot_be_written() {
    let scratch = Scratch::new("settings-unwritable");
    let folder = core(&scratch, "settings")
        .create_project(&scratch.path("project"), "", "tiny-bytes")
        .unwrap()
        .folder;
    // A file where the settings folder would have to be made: nothing can be written there.
    fs::write(scratch.path("blocked"), "no folder").unwrap();
    let reader = core(&scratch, "blocked/settings");
    let opened = reader.open_project(&folder);
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(fs::read(scratch.path("blocked")).unwrap(), b"no folder");
}

/// The command line and the window work on the runs of one project. Whatever one of them does to
/// a run, the other one sees it at the mark of that run, and only there.
#[test]
fn the_mark_of_a_run_moves_with_all_that_happens_to_it() {
    let scratch = Scratch::new("run-marks");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    let marks = || core.run_marks(&project).unwrap();
    assert!(marks().is_empty());
    let folder = |name: &str| project.folder.join(RUNS_FOLDER).join(name);
    for name in ["run-1", "run-2"] {
        fs::create_dir_all(folder(name)).unwrap();
        fs::write(folder(name).join("events.jsonl"), "{}\n").unwrap();
    }
    let mut before = marks();
    assert!(before.keys().eq(["run-1", "run-2"]), "{before:?}");
    assert_eq!(marks(), before, "nothing happened");

    let run = folder("run-1");
    let mut moves = |what: &str| {
        let now = marks();
        assert_ne!(now["run-1"], before["run-1"], "{what}");
        assert_eq!(now["run-2"], before["run-2"], "{what}");
        before = now;
    };
    fs::write(run.join("events.jsonl"), "{}\n{}\n").unwrap();
    moves("its log grows");
    fs::write(run.join("manifest.json"), "{}").unwrap();
    moves("it gets its record");
    fs::write(run.join("remote.json"), "{}").unwrap();
    moves("it goes to another machine");
    // Its log does not say that an older checkpoint went to free its space.
    let part = run.join("checkpoints/part1");
    fs::create_dir_all(&part).unwrap();
    for step in ["step1.safetensors", "step2.safetensors"] {
        fs::write(part.join(step), "weights").unwrap();
        moves("it saves a checkpoint");
    }
    fs::remove_file(part.join("step1.safetensors")).unwrap();
    moves("an older checkpoint goes");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(run.join("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    moves("a job takes it up");
    lock.unlock().unwrap();
    moves("its job ends");
    drop(lock);
    fs::remove_dir_all(&run).unwrap();
    assert!(marks().keys().eq(["run-2"]));
}

/// A project in `folder` whose file asks for the free profile and that the user allows it.
fn free_project(core: &Core, folder: &std::path::Path) -> easylabs_core::Project {
    core.create_project(folder, "lab", "tiny-bytes").unwrap();
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    core.trust_project(folder, SafetyProfile::Free).unwrap()
}

/// The confirmations of the free profile kept in the settings `settings`.
fn kept_confirmations(settings: &std::path::Path) -> usize {
    let text = fs::read_to_string(settings.join("trust.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["free_runs"].as_array().unwrap().len()
}

#[test]
fn a_confirmation_of_a_run_that_is_refused_is_not_kept() {
    let scratch = Scratch::new("free-refused");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    let project = free_project(&core, &folder);
    let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    let confirmed = RunOptions {
        confirm_free: true,
        stop_after: None,
        allow_other_device: false,
    };
    // Each file the run is checked against, broken in turn.
    for file in ["graphs/main.json", "data/tiny.json"] {
        let path = folder.join(file);
        let original = fs::read(&path).unwrap();
        fs::write(&path, b"{").unwrap();
        let refused = core.start_run(&project, &recipe, confirmed).unwrap_err();
        fs::write(&path, &original).unwrap();
        assert_ne!(refused.code(), "EL-IR-322", "{file}: {refused}");
        assert_eq!(kept_confirmations(&scratch.path("settings")), 0, "{file}");
        assert_eq!(fs::read_dir(folder.join(RUNS_FOLDER)).unwrap().count(), 0);
        // Right after, in the same second and so with the same name, a run without a
        // confirmation of its own is refused.
        let error = core
            .start_run(&project, &recipe, RunOptions::default())
            .unwrap_err();
        assert_eq!(error.code(), "EL-IR-322", "{file}: {error}");
    }
}

/// A settings file that holds a folder where it should hold an entry is not usable. The
/// message quotes the folder as the JSON reader writes it, with doubled separators; the
/// folder is named in it all the same.
#[test]
fn a_folder_quoted_in_an_unusable_settings_file_is_named() {
    let scratch = Scratch::new("settings-quoted");
    let core = core(&scratch, "settings");
    let folder = scratch.path("lab");
    core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    let settings = fs::canonicalize(scratch.path("settings")).unwrap();
    let quoted = serde_json::json!({ "projects": [settings.join("lab")] });
    fs::write(scratch.path("settings/trust.json"), quoted.to_string()).unwrap();
    let error = core.open_project(&folder).unwrap_err();
    let message = error.to_string();
    // Read as a person reads it: letters and digits, whatever stands between them.
    let letters = |text: &str| {
        text.chars()
            .filter(|character| character.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let plain = settings.display().to_string();
    let plain = plain.strip_prefix(r"\\?\").unwrap_or(&plain);
    assert!(
        !letters(&message).contains(&letters(plain)),
        "the message names the settings folder by where it is: {message}"
    );
}
