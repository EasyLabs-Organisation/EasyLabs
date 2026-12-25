//! Surveying and migrating a whole old project folder.

mod common;

use common::{limits, migrate_while, put, sample, sample_bytes, scratch, transformer_weights};
use easylabs_ir::{
    DatasetManifest, EventLog, Graph, Hardware, JsonFile, ProjectFile, Recipe, RunStatus,
    SafetyProfile, TomlFile,
};
use easylabs_legacy_import::{
    Handling, IMPORT_FOLDER, LegacyLimits, MigrationOptions, MigrationState, Stage, facts_of,
    migrate, migration_state, read_safetensors, survey,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn ir_limits() -> easylabs_ir::Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Altes Projekt".to_owned(),
        logical_processors: Some(8),
    }
}

/// A small old project folder made of the samples, with a few files that are none.
fn old_folder() -> PathBuf {
    let folder = scratch("old");
    for (from, to) in [
        (
            "architektur/Beispiel_GRU.json",
            "Architektur/Beispiel_GRU.json",
        ),
        (
            "architektur/Lauf_Transformer_A01/architecture.json",
            "Architektur/Lauf_Transformer_A01/architecture.json",
        ),
        (
            "architektur/Lauf_Transformer_A01/report.json",
            "Architektur/Lauf_Transformer_A01/report.json",
        ),
        (
            "classic/Qwen_Beispielprojekt.json",
            "Qwen_Beispielprojekt.json",
        ),
        (
            "plattform/beispiel_plattform.json",
            "Plattform/beispiel_plattform.json",
        ),
        ("job/job.json", "job/job.json"),
        ("job/train.txt", "job/train.txt"),
        ("job/sft.jsonl", "job/sft.jsonl"),
        ("job/eval.jsonl", "job/eval.jsonl"),
        ("worker-output/report.json", "worker-output/report.json"),
        (
            "worker-output/pre-checkpoint.json",
            "worker-output/pre-checkpoint.json",
        ),
        ("adapt/output-bias.json", "adapt/output-bias.json"),
        ("misc/limits.json", "limits.json"),
        (
            "settings/Native-Preferences.json",
            "Native-Preferences.json",
        ),
    ] {
        put(&folder, to, &sample_bytes(from));
    }
    put(
        &folder,
        "Architektur/Lauf_Transformer_A01/model.safetensors",
        &transformer_weights(),
    );
    put(&folder, "notizen.txt", b"meine Notizen");
    put(&folder, "Runner/laeufe.sqlite", b"SQLite format 3\0page");
    put(
        &folder,
        "kaputt.json",
        br#"{"schema":"kb-lab-order-v1","plan":"#,
    );
    put(&folder, "target/debug/build.json", b"{}");
    folder
}

/// Every file below `folder` with its checksum.
fn fingerprints(folder: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(
                    path.clone(),
                    facts_of(&fs::read(&path).expect("file")).sha256,
                );
            }
        }
    }
    found
}

#[test]
fn the_survey_lists_every_file_as_data() {
    let old = old_folder();
    let result = survey(&old, &limits()).expect("survey");
    let formats: BTreeMap<&str, Option<&str>> = result
        .files
        .iter()
        .map(|entry| (entry.path.as_str(), entry.format.as_deref()))
        .collect();
    assert_eq!(
        formats["Qwen_Beispielprojekt.json"],
        Some("classic-graph-v0.1-v0.2")
    );
    assert_eq!(
        formats["worker-output/pre-checkpoint.json"],
        Some("kb-neural-text-v1")
    );
    assert_eq!(formats["Runner/laeufe.sqlite"], Some("sqlite-database"));
    assert_eq!(formats["notizen.txt"], None);
    assert_eq!(result.files.len(), 18);
    let broken = result
        .files
        .iter()
        .find(|entry| entry.path == "kaputt.json")
        .expect("listed");
    assert!(matches!(broken.handling, Handling::Unsupported { .. }));
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].path, "target");
    let paths: Vec<&str> = result
        .files
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    let mut ordered = paths.clone();
    ordered.sort_unstable();
    assert_eq!(paths, ordered);
}

/// Nothing in EasyLabs reads the settings that are taken over. The survey says so before anything
/// is written, and the report afterwards.
#[test]
fn old_settings_are_said_to_be_copied_without_effect() {
    let old = scratch("settings-old");
    let preferences = sample("settings/Native-Preferences.json");
    for (path, value) in [
        ("preferences.json", &preferences),
        ("profile.json", &preferences["compute"]),
    ] {
        put(&old, path, &serde_json::to_vec(value).expect("json"));
    }
    let found = survey(&old, &limits()).expect("survey");
    assert_eq!(found.files.len(), 2);
    for entry in &found.files {
        let Handling::Partial { lost } = &entry.handling else {
            panic!("{entry:?}");
        };
        assert!(lost.contains("only copied and have no effect"), "{lost}");
    }
    let migration = migrate(&old, &scratch("settings-new"), &options(), &limits());
    for file in migration.expect("migration").files {
        let mut lost = file.reports.iter().flat_map(|report| &report.lost);
        let item = lost.find(|item| item.field == "(in effect)");
        let item = item.unwrap_or_else(|| panic!("{}: {:?}", file.path, file.reports));
        assert_eq!(item.value, "no");
        assert!(item.reason.contains("only copied"), "{}", item.reason);
        assert!(file.made.iter().any(|path| item.reason.contains(path)));
    }
}

#[test]
fn a_folder_is_migrated_without_touching_the_old_files() {
    let old = old_folder();
    let before = fingerprints(&old);
    let new = scratch("new");
    let migration = migrate_while(&old, &new, &options(), &limits(), Stage::Copy, || {
        put(&new, "eigene-datei.txt", b"bleibt");
    })
    .expect("migration");
    assert_eq!(fingerprints(&old), before, "the old folder is unchanged");
    assert_eq!(
        fs::read(new.join("eigene-datei.txt")).expect("kept"),
        b"bleibt"
    );

    let written: Vec<&str> = migration.written.iter().map(String::as_str).collect();
    for expected in [
        "graphs/Architektur_Beispiel_GRU.json",
        "graphs/Qwen_Beispielprojekt.json",
        "graphs/Plattform_beispiel_plattform.json",
        "legacy-import/traces/Architektur_Lauf_Transformer_A01_report.jsonl",
        "weights/Architektur_Lauf_Transformer_A01_model.safetensors",
        "graphs/job_job.json",
        "recipes/job_job-pretraining.json",
        "recipes/job_job-sft.json",
        "data/job_job-pretraining.json",
        "data/job_job-sft.json",
        "weights/worker-output_pre-checkpoint.safetensors",
        "weights/adapt_output-bias.safetensors",
        "legacy-import/settings/Native-Preferences.json",
        "legacy-import/summaries/limits.json",
        "legacy-import/original/notizen.txt",
        "legacy-import/original/Runner/laeufe.sqlite",
        "easylabs.toml",
    ] {
        assert!(written.contains(&expected), "{expected} in {written:?}");
    }
    assert!(new.join(IMPORT_FOLDER).join("report.json").is_file());
    assert!(
        !new.join("runs").exists(),
        "an old run is no run of EasyLabs"
    );

    for graph in [
        "graphs/Architektur_Beispiel_GRU.json",
        "graphs/Qwen_Beispielprojekt.json",
        "graphs/job_job.json",
    ] {
        let graph = Graph::load(&new.join(graph)).expect("graph");
        easylabs_ir::order(&graph, &ir_limits().graph).expect("valid");
    }
    assert!(
        !written.contains(&"recipes/Architektur_Beispiel_GRU.json"),
        "the synthetic task of an architecture has no data file a recipe could name"
    );
    common::assert_references_hold(&new, &migration.written);
    for recipe in [
        "recipes/job_job-pretraining.json",
        "recipes/job_job-sft.json",
    ] {
        Recipe::load(&new.join(recipe))
            .expect("recipe")
            .check(&ir_limits())
            .expect("valid");
    }
    for name in ["data/job_job-pretraining.json", "data/job_job-sft.json"] {
        let manifest = DatasetManifest::load(&new.join(name)).expect("manifest");
        manifest.check(&ir_limits()).expect("valid");
        for split in &manifest.splits {
            split
                .open_verified(&new, &ir_limits())
                .expect("the copied data matches");
        }
    }
    let trace = "legacy-import/traces/Architektur_Lauf_Transformer_A01_report.jsonl";
    let log = EventLog::parse(&fs::read(new.join(trace)).expect("trace")).expect("events");
    assert_eq!(log.status(), RunStatus::Finished);
    let weights =
        fs::read(new.join("weights/worker-output_pre-checkpoint.safetensors")).expect("weights");
    let (_, tensors) = read_safetensors(&weights, &limits()).expect("tensors");
    assert_eq!(tensors.len(), 5);
    let project =
        ProjectFile::from_toml(&fs::read_to_string(new.join("easylabs.toml")).expect("toml"))
            .expect("project");
    assert_eq!(project.name, "Altes Projekt");

    let outcome = |path: &str| {
        migration
            .files
            .iter()
            .find(|file| file.path == path)
            .expect(path)
    };
    assert!(outcome("kaputt.json").made.is_empty());
    assert!(outcome("kaputt.json").copied_to.is_some());
    assert!(outcome("Architektur/Beispiel_GRU.json").problems.is_empty());
    let checkpoint = outcome("worker-output/pre-checkpoint.json");
    assert!(
        checkpoint
            .reports
            .iter()
            .any(|report| report.lost_fields().contains(&"(engine checkpoint)"))
    );
    // Tensors and instruction pairs are kept, and the report says what EasyLabs cannot do
    // with them.
    let said = |path: &str, words: &str| {
        let reports = outcome(path).reports.iter();
        reports
            .flat_map(|report| report.lost.iter().chain(&report.assumed))
            .any(|item| item.reason.contains(words))
    };
    for file in [
        "worker-output/pre-checkpoint.json",
        "Architektur/Lauf_Transformer_A01/model.safetensors",
    ] {
        assert!(said(file, "in no list"), "{file}");
    }
    assert!(said("job/job.json", "no training can read them yet"));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(new.join("legacy-import/report.json")).expect("report"))
            .expect("json");
    assert_eq!(report["files"].as_array().map(Vec::len), Some(18));
}

#[test]
fn a_second_migration_into_the_same_folder_is_refused_and_changes_nothing() {
    let old = old_folder();
    let new = scratch("twice");
    migrate(&old, &new, &options(), &limits()).expect("first");
    let after_first = fingerprints(&new);
    let error = migrate(&old, &new, &options(), &limits()).expect_err("second");
    assert_eq!(error.code(), "EL-LEGACY-011");
    assert_eq!(fingerprints(&new), after_first);
}

#[test]
fn files_already_in_the_target_are_not_replaced() {
    let old = old_folder();
    // A folder that holds anything is not taken at all.
    let new = scratch("taken");
    put(&new, "graphs/Qwen_Beispielprojekt.json", b"mine");
    put(&new, "easylabs.toml", b"schema_version = 1\n");
    let before = fingerprints(&new);
    let error = migrate(&old, &new, &options(), &limits()).expect_err("taken");
    assert_eq!(error.code(), "EL-LEGACY-011", "{error}");
    assert_eq!(fingerprints(&new), before);

    // A name that is taken while the migration runs stays with the file that took it.
    let new = scratch("taken-meanwhile");
    let migration = migrate_while(&old, &new, &options(), &limits(), Stage::Copy, || {
        put(&new, "graphs/Qwen_Beispielprojekt.json", b"mine");
    })
    .expect("migration");
    assert_eq!(
        fs::read(new.join("graphs/Qwen_Beispielprojekt.json")).expect("kept"),
        b"mine"
    );
    let qwen = migration
        .files
        .iter()
        .find(|file| file.path == "Qwen_Beispielprojekt.json")
        .expect("outcome");
    assert!(
        qwen.problems
            .iter()
            .any(|problem| problem.code == "EL-LEGACY-011")
    );
    assert!(qwen.copied_to.is_some());
}

/// The project file is published last. One that another program made meanwhile stays, and the
/// folder is that of a migration that stopped.
#[test]
fn a_project_file_that_appears_while_a_migration_runs_is_not_replaced() {
    let old = old_folder();
    let new = scratch("project-taken");
    let error = migrate_while(&old, &new, &options(), &limits(), Stage::Finish, || {
        put(&new, "easylabs.toml", b"schema_version = 1\n");
    })
    .expect_err("the name is taken");
    assert_eq!(error.code(), "EL-LEGACY-011", "{error}");
    assert_eq!(
        fs::read(new.join("easylabs.toml")).expect("kept"),
        b"schema_version = 1\n"
    );
    assert_eq!(migration_state(&new), Ok(MigrationState::Incomplete));
}

#[test]
fn folders_inside_each_other_are_refused() {
    let old = old_folder();
    let inside = old.join("neu");
    fs::create_dir(&inside).expect("folder");
    let error = migrate(&old, &inside, &options(), &limits()).expect_err("inside");
    assert_eq!(error.code(), "EL-LEGACY-010");
    let error = migrate(&inside, &old, &options(), &limits()).expect_err("around");
    assert_eq!(error.code(), "EL-LEGACY-010");
    let error = migrate(&old, &old.join("fehlt"), &options(), &limits()).expect_err("missing");
    assert_eq!(error.code(), "EL-LEGACY-001");
}

#[test]
fn the_bounds_of_the_caller_hold() {
    let old = old_folder();
    let few = LegacyLimits {
        max_folder_entries: 5,
        ..limits()
    };
    assert_eq!(
        survey(&old, &few).expect_err("entries").code(),
        "EL-LEGACY-013"
    );
    let shallow = LegacyLimits {
        max_folder_depth: 1,
        ..limits()
    };
    assert_eq!(
        survey(&old, &shallow).expect_err("depth").code(),
        "EL-LEGACY-013"
    );
    let small = LegacyLimits {
        max_copy_bytes: 1_000,
        max_weight_bytes: 1_000,
        ..limits()
    };
    let new = scratch("small");
    let migration = migrate(&old, &new, &options(), &small).expect("migration");
    let report = fs::read_to_string(new.join("legacy-import/report.json")).expect("report");
    assert!(
        report.contains("EL-LEGACY-002"),
        "a file over the bound is reported"
    );
    let root = fs::canonicalize(&old).expect("root").display().to_string();
    assert!(
        !report.contains(&root.replace('\\', "\\\\")),
        "the report names no place on this machine"
    );
    assert!(!report.contains(&root));
    let weights = migration
        .files
        .iter()
        .find(|file| file.path.ends_with("model.safetensors"))
        .expect("outcome");
    assert_eq!(weights.copied_to, None, "a large file stays where it is");
    assert!(
        !new.join("legacy-import/original/Architektur/Lauf_Transformer_A01/model.safetensors")
            .exists()
    );
}

#[test]
fn links_in_the_old_folder_are_not_followed() {
    let old = old_folder();
    let outside = scratch("outside");
    put(&outside, "geheim.json", br#"{"schema":"kb-lab-order-v1"}"#);
    // A junction on Windows, which needs no special right, a symbolic link elsewhere; judged
    // by its result.
    let linked = easylabs_ir::test_links::try_link_folder(&old.join("verweis"), &outside);
    linked.expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    let result = survey(&old, &limits()).expect("survey");
    assert!(
        result
            .skipped
            .iter()
            .any(|entry| entry.path == "verweis" && entry.reason.contains("link"))
    );
    assert!(
        result
            .files
            .iter()
            .all(|entry| !entry.path.starts_with("verweis"))
    );
    let new = scratch("linked");
    migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(!new.join("legacy-import/original/verweis").exists());

    // Nor is a link in the new folder that another program made while the migration ran.
    let target = scratch("linked-target");
    let elsewhere = scratch("elsewhere");
    let migration = migrate_while(&old, &target, &options(), &limits(), Stage::Copy, || {
        easylabs_ir::test_links::link_folder(&target.join("graphs"), &elsewhere);
    })
    .expect("migration");
    let qwen = migration
        .files
        .iter()
        .find(|file| file.path == "Qwen_Beispielprojekt.json")
        .expect("outcome");
    assert!(
        qwen.problems
            .iter()
            .any(|problem| problem.code == "EL-LEGACY-010"),
        "{qwen:?}"
    );
    assert_eq!(
        fs::read_dir(&elsewhere).expect("folder").count(),
        0,
        "nothing left the folder"
    );
}

#[test]
fn a_tensor_graph_is_not_paired_with_the_one_sgd_recipe_beside_it() {
    let old = scratch("pair-old");
    let graph = br#"{"schema":"easy-labs-tensor-graph-v1","batch":4,"context":16,"vocab":16,
        "nodes":[{"id":"tokens","op":"input_ids","inputs":[],"options":{}},
                 {"id":"emb","op":"embedding","inputs":["tokens"],"options":{"width":8}},
                 {"id":"head","op":"head","inputs":["emb"],"options":{}}],"output":"head"}"#;
    put(&old, "pilot/tensor-graph.json", graph);
    put(
        &old,
        "pilot/recipe.json",
        br#"{"schema":"easylabs-graph-sgd-recipe-v1","seed":3,"pre_updates":10,"sft_updates":5,"learning_rate":0.05}"#,
    );
    put(&old, "alone/tensor-graph.json", graph);
    let new = scratch("pair-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    let written: Vec<&str> = migration.written.iter().map(String::as_str).collect();
    assert!(
        !written.iter().any(|path| path.starts_with("recipes/")),
        "the old program kept no link between a graph and an SGD recipe: {written:?}"
    );
    for graph in ["pilot/tensor-graph.json", "alone/tensor-graph.json"] {
        let outcome = migration
            .files
            .iter()
            .find(|file| file.path == graph)
            .expect("outcome");
        assert!(
            outcome
                .reports
                .iter()
                .any(|report| report.lost_fields() == ["batch"]),
            "{graph}"
        );
    }
}

#[test]
fn hostile_names_inside_files_never_become_paths() {
    let old = scratch("hostile-old");
    put(
        &old,
        "graph.json",
        br#"{"name":"../../../Windows/System32","nodes":[{"id":"..\\..\\x","kind":"input","label":"a","config":{},"code":""}],"edges":[]}"#,
    );
    put(
        &old,
        "Lauf/report.json",
        br#"{"schema":"architecture-toy-run-a01","steps":1e400,"train_trace":[]}"#,
    );
    let new = scratch("hostile-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    for path in &migration.written {
        easylabs_ir::check_relative_path(path, usize::MAX).expect("a path inside the folder");
        assert!(!path.contains(".."), "{path}");
    }
    let run = migration
        .files
        .iter()
        .find(|file| file.path == "Lauf/report.json")
        .expect("outcome");
    assert!(run.made.is_empty(), "{run:?}");
}

/// Holds the part files the way a virus scanner does: open for reading, without letting
/// anyone remove them, while the returned files live.
#[cfg(windows)]
mod scanner {
    use std::{
        cell::RefCell,
        fs::{File, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        path::Path,
        rc::Rc,
    };

    /// The part files held so far, by name.
    pub type Held = Rc<RefCell<Vec<(String, File)>>>;

    /// Opens the part file `path` as a scanner does and keeps it in `held`.
    pub fn hold(held: &Held, path: &Path) {
        let file = OpenOptions::new()
            .read(true)
            // Reading and writing are shared, removing is not.
            .share_mode(0x1 | 0x2)
            .open(path)
            .expect("the part file opens");
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        held.borrow_mut().push((name, file));
    }
}

/// An open file can be removed there. A part file stays while its folder is write-protected,
/// which lasts while the returned folders live.
#[cfg(unix)]
mod scanner {
    use std::{
        cell::RefCell,
        fs::{Permissions, set_permissions},
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        rc::Rc,
    };

    /// The part files held so far, by name.
    pub type Held = Rc<RefCell<Vec<(String, Protected)>>>;

    /// A folder that is write-protected until this is dropped.
    pub struct Protected(PathBuf);

    impl Drop for Protected {
        fn drop(&mut self) {
            let _ = set_permissions(&self.0, Permissions::from_mode(0o755));
        }
    }

    /// Lets nothing be removed from the folder of the part file `path` and keeps that in
    /// `held`.
    pub fn hold(held: &Held, path: &Path) {
        let folder = path.parent().expect("a part file lies in a folder");
        set_permissions(folder, Permissions::from_mode(0o555)).expect("the folder is ours");
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        held.borrow_mut()
            .push((name, Protected(folder.to_path_buf())));
    }
}

/// A part file that cannot be removed, as while a virus scanner holds it, is never passed
/// over: the migration names it. The scanner takes the first part file in the moment it
/// gets its name, so the test does not depend on how threads are scheduled.
///
/// Only on Windows can one part file stay while the migration goes on to its end: elsewhere
/// a folder nothing can be removed from takes no further part file either.
#[cfg(windows)]
#[test]
fn a_part_file_that_cannot_be_removed_is_never_passed_over() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let old = old_folder();
    let new = scratch("held-part");
    let temp = new.join(IMPORT_FOLDER).join("temp");
    let held = scanner::Held::default();
    let file_system = {
        let held = held.clone();
        FileSystem {
            link: Box::new(move |from, to| {
                if held.borrow().is_empty() {
                    scanner::hold(&held, from);
                }
                fs::hard_link(from, to)
            }),
            ..FileSystem::default()
        }
    };
    let migration = on_this_thread(file_system, || migrate(&old, &new, &options(), &limits()));
    let reported = format!("{migration:?}");
    // The name of the new folder: it shows in every spelling of its path, also with the
    // backslashes a debug output doubles.
    let place = new
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .expect("the new folder has a name");
    let names: Vec<String> = held.borrow().iter().map(|(name, _)| name.clone()).collect();
    let stays: Vec<bool> = names.iter().map(|name| temp.join(name).exists()).collect();
    held.borrow_mut().clear();
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    let migration = migration.expect("migration");
    assert_eq!(names.len(), 1, "{reported}");
    assert_eq!(stays, [true], "the part file was not held");
    let name = &names[0];
    assert!(
        migration
            .left_over
            .iter()
            .any(|left| left.shown.ends_with(name.as_str())),
        "the part file {name} stays and the migration does not name it: {reported}"
    );
    // The part file is named inside the new folder only, never by a place of this machine.
    assert!(!reported.contains(&place), "{reported}");
}

/// A migration that fails after a part file could not be removed names that part file in
/// its error.
#[test]
fn a_failed_migration_names_the_part_files_that_stay() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::io;
    let new = scratch("failed-held-part");
    if !easylabs_ir::test_links::rights_bind(&new) {
        let _ = fs::remove_dir_all(&new);
        return;
    }
    let old = old_folder();
    let temp = new.join(IMPORT_FOLDER).join("temp");
    let held = scanner::Held::default();
    let file_system = {
        let held = held.clone();
        FileSystem {
            link: Box::new(move |from, to| {
                // The report, written last, cannot get its name, and a scanner holds its
                // part file.
                if to.file_name().is_some_and(|name| name == "report.json")
                    && to.parent().and_then(Path::file_name)
                        == Some(std::ffi::OsStr::new(IMPORT_FOLDER))
                {
                    scanner::hold(&held, from);
                    return Err(io::Error::other("refused on purpose"));
                }
                fs::hard_link(from, to)
            }),
            ..FileSystem::default()
        }
    };
    let migration = on_this_thread(file_system, || migrate(&old, &new, &options(), &limits()));
    // The name of the new folder: it shows in every spelling of its path, also with the
    // backslashes a debug output doubles.
    let place = new
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .expect("the new folder has a name");
    let names: Vec<String> = held.borrow().iter().map(|(name, _)| name.clone()).collect();
    let stays: Vec<bool> = names.iter().map(|name| temp.join(name).exists()).collect();
    held.borrow_mut().clear();
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    let error = migration.expect_err("the report cannot be written");
    assert_eq!(error.code(), "EL-LEGACY-012", "{error}");
    assert_eq!(stays, [true], "the part file was not held");
    let shown: Vec<&str> = error
        .left_over()
        .iter()
        .map(|left| left.shown.as_str())
        .collect();
    assert_eq!(
        shown,
        [format!("{IMPORT_FOLDER}/temp/{}", names[0]).as_str()],
        "{error}"
    );
    assert!(error.to_string().contains(&names[0]), "{error}");
    // The part file is named inside the new folder only, never by a place of this machine,
    // also not in the debug output of the error.
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains(&place), "{shown}");
}
