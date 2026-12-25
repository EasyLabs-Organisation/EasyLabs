//! Every value a migration carries comes from the place of the old files that holds it, and
//! every file a new file names was written by the migration with the content meant.

mod common;

use common::{limits, migrate_while, put, sample, sample_bytes, scratch};
use easylabs_legacy_import::{
    FileOutcome, Handling, Migration, MigrationOptions, Stage, facts_of, migrate,
};
use serde_json::json;
use std::fs;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

fn outcome<'a>(migration: &'a Migration, path: &str) -> &'a FileOutcome {
    migration
        .files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("no outcome for {path}"))
}

/// The reasons of every lost field of `outcome` named `field`.
fn lost_reasons<'a>(outcome: &'a FileOutcome, field: &str) -> Vec<&'a str> {
    outcome
        .reports
        .iter()
        .flat_map(|report| report.lost.iter())
        .filter(|item| item.field == field)
        .map(|item| item.reason.as_str())
        .collect()
}

#[test]
fn a_run_report_takes_no_learning_rate_from_an_architecture_it_did_not_run() {
    let old = scratch("foreign-architecture-old");
    let mut architecture = sample("architektur/Lauf_Transformer_A01/architecture.json");
    architecture["training"]["lr"] = json!(9.0);
    architecture["training"]["steps"] = json!(1);
    put(
        &old,
        "run/architecture.json",
        &serde_json::to_vec(&architecture).expect("json"),
    );
    put(
        &old,
        "run/report.json",
        &sample_bytes("architektur/Lauf_Transformer_A01/report.json"),
    );
    let new = scratch("foreign-architecture-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(
        !new.join("legacy-import/traces").exists(),
        "no trace may state a learning rate of another run"
    );
    let run = outcome(&migration, "run/report.json");
    let reasons = lost_reasons(run, "train_trace");
    assert!(
        reasons
            .iter()
            .any(|reason| reason.starts_with("not unique")),
        "{:?}",
        run.reports
    );
}

#[test]
fn a_run_report_takes_the_learning_rate_of_the_architecture_it_names() {
    let old = scratch("own-architecture-old");
    put(
        &old,
        "run/architecture.json",
        &sample_bytes("architektur/Lauf_Transformer_A01/architecture.json"),
    );
    put(
        &old,
        "run/report.json",
        &sample_bytes("architektur/Lauf_Transformer_A01/report.json"),
    );
    let new = scratch("own-architecture-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    let trace = "legacy-import/traces/run_report.jsonl";
    let log = fs::read_to_string(new.join(trace)).expect("trace");
    let step: serde_json::Value =
        serde_json::from_str(log.lines().nth(1).expect("a step")).expect("json");
    assert_eq!(step["learning_rate"], json!(0.004));
    assert_eq!(step["step"], json!(1));
    // It is no run of EasyLabs, and the report says so and where the trace is.
    assert!(!new.join("runs").exists());
    let run = outcome(&migration, "run/report.json");
    assert!(run.made.contains(&trace.to_owned()), "{:?}", run.made);
    let cannot = "cannot continue, evaluate or compare";
    let told = lost_reasons(run, "(run)");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(trace) && told[0].contains(cannot),
        "{told:?}"
    );
    // The overview says it before anything is written.
    let mut survey = migration.survey.files.iter();
    let entry = survey.find(|file| file.path == "run/report.json");
    let Some(Handling::Partial { lost }) = entry.map(|entry| &entry.handling) else {
        panic!("{entry:?}");
    };
    assert!(
        lost.contains("legacy-import/traces") && lost.contains(cannot),
        "{lost}"
    );
}

#[test]
fn a_recipe_is_written_only_with_the_graph_and_data_it_names() {
    let old = scratch("job-without-data-old");
    put(&old, "job.json", &sample_bytes("job/job.json"));
    let new = scratch("job-without-data-new");
    let migration = migrate_while(&old, &new, &options(), &limits(), Stage::Copy, || {
        put(&new, "graphs/job.json", b"existing graph");
    })
    .expect("migration");
    assert_eq!(
        fs::read(new.join("graphs/job.json")).expect("kept"),
        b"existing graph"
    );
    assert!(
        !migration
            .written
            .iter()
            .any(|path| path.starts_with("recipes/")),
        "{:?}",
        migration.written
    );
    let job = outcome(&migration, "job.json");
    for recipe in ["recipes/job-pretraining.json", "recipes/job-sft.json"] {
        let field = format!("({recipe})");
        assert!(
            !lost_reasons(job, &field).is_empty(),
            "{recipe} is reported as not written: {:?}",
            job.reports
        );
    }
    assert!(
        job.problems
            .iter()
            .any(|problem| problem.code == "EL-LEGACY-014"),
        "{:?}",
        job.problems
    );
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn a_job_with_its_data_gets_recipes_that_name_the_copies() {
    let old = scratch("job-with-data-old");
    for name in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
        put(
            &old,
            &format!("job/{name}"),
            &sample_bytes(&format!("job/{name}")),
        );
    }
    let new = scratch("job-with-data-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    for path in [
        "recipes/job_job-pretraining.json",
        "recipes/job_job-sft.json",
        "data/job_job-pretraining.json",
        "data/job_job-sft.json",
    ] {
        assert!(migration.written.iter().any(|file| file == path), "{path}");
    }
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn two_old_files_never_share_the_names_of_their_new_files() {
    let old = scratch("same-stem-old");
    let graph = sample_bytes("classic/Qwen_Beispielprojekt.json");
    put(&old, "a/b.json", &graph);
    put(&old, "a_b.json", &graph);
    let new = scratch("same-stem-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    let first = outcome(&migration, "a/b.json");
    let second = outcome(&migration, "a_b.json");
    assert!(first.problems.is_empty(), "{:?}", first.problems);
    assert!(second.problems.is_empty(), "{:?}", second.problems);
    for made in &first.made {
        assert!(!second.made.contains(made), "{made} is made twice");
    }
    assert_eq!(
        first
            .made
            .iter()
            .filter(|path| path.starts_with("graphs/"))
            .count(),
        1
    );
    assert_eq!(
        second
            .made
            .iter()
            .filter(|path| path.starts_with("graphs/"))
            .count(),
        1
    );
}

/// A name that is too long or that stands for another file in EasyLabs is changed, the same
/// way each time, and the report says so. Any other name stays.
#[test]
fn a_name_that_cannot_stay_is_changed_and_reported() {
    let old = scratch("changed-names-old");
    let graph = sample_bytes("classic/Qwen_Beispielprojekt.json");
    let long = format!("{}/{}.json", "a".repeat(40), "b".repeat(40));
    let checksum = facts_of(long.as_bytes()).sha256;
    let cut = format!("{}_{}-{}", "a".repeat(40), "b".repeat(14), &checksum[..8]);
    assert_eq!(cut.len(), 64);
    let names = [
        ("plain.json", "plain", None),
        ("plan.layout.json", "plan_layout", Some("plan_layout")),
        ("plan.json.json", "plan_json", Some("plan_json")),
        (long.as_str(), cut.as_str(), Some(cut.as_str())),
    ];
    for (path, _, _) in names {
        put(&old, path, &graph);
    }
    for attempt in ["changed-names-new", "changed-names-again"] {
        let migration = migrate(&old, &scratch(attempt), &options(), &limits()).expect("migration");
        for (path, stem, reported) in names {
            let file = outcome(&migration, path);
            assert!(file.problems.is_empty(), "{path}: {:?}", file.problems);
            for folder in ["graphs", "legacy-import/summaries"] {
                let made = format!("{folder}/{stem}.json");
                assert!(file.made.contains(&made), "{made}: {:?}", file.made);
            }
            let assumed = file.reports.iter().flat_map(|report| &report.assumed);
            let said = assumed.filter(|item| item.field == "(file name)");
            let said: Vec<&str> = said.map(|item| item.value.as_str()).collect();
            assert_eq!(said, Vec::from_iter(reported), "{path}");
        }
    }
}

/// The files a job is made into have names with an ending of their own. None of them is the
/// name of a file made of another old file, and with the ending each is short enough.
#[test]
fn the_endings_the_import_adds_belong_to_the_name() {
    let old = scratch("endings-old");
    let long = "j".repeat(56);
    for name in ["job", long.as_str()] {
        put(
            &old,
            &format!("{name}/{name}.json"),
            &sample_bytes("job/job.json"),
        );
        for data in ["train.txt", "sft.jsonl", "eval.jsonl"] {
            put(
                &old,
                &format!("{name}/{data}"),
                &sample_bytes(&format!("job/{data}")),
            );
        }
    }
    let pairs = json!({
        "schema": "kb-human-preferences-v1",
        "pairs": [{"prompt": "2 + 2?", "chosen": "4", "rejected": "5", "source": "human_manual"}]
    });
    put(
        &old,
        "job_job-sft.json",
        &serde_json::to_vec(&pairs).expect("json"),
    );
    let new = scratch("endings-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    for file in &migration.files {
        let (path, problems) = (&file.path, &file.problems);
        assert!(problems.is_empty(), "{path}: {problems:?}");
    }
    let named = |folder: &str| -> Vec<&str> {
        let made = migration.written.iter();
        made.filter_map(|path| path.strip_prefix(folder)?.strip_suffix(".json"))
            .filter(|name| !name.contains('/'))
            .collect()
    };
    assert_eq!(named("recipes/").len(), 4);
    let datasets = named("data/");
    assert_eq!(datasets.len(), 5, "{datasets:?}");
    for name in datasets.into_iter().chain(named("recipes/")) {
        assert!(name.len() <= 64, "{name}");
    }
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn a_dataset_manifest_without_its_files_is_not_written() {
    let old = scratch("empty-manifest-old");
    let files: Vec<serde_json::Value> = ["train.jsonl", "dev.jsonl", "eval.jsonl", "secret.jsonl"]
        .iter()
        .map(|name| json!({"name": name, "bytes": 42, "sha256": "0".repeat(64)}))
        .collect();
    let manifest = json!({"schema": "easylabs-preference-dataset-v1", "files": files});
    put(
        &old,
        "pairs.json",
        &serde_json::to_vec(&manifest).expect("json"),
    );
    let new = scratch("empty-manifest-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(!new.join("data/pairs.json").exists());
    let pairs = outcome(&migration, "pairs.json");
    assert!(
        pairs
            .problems
            .iter()
            .any(|problem| problem.code == "EL-LEGACY-014"),
        "{:?}",
        pairs.problems
    );
    for name in ["train.jsonl", "dev.jsonl", "eval.jsonl", "secret.jsonl"] {
        let field = format!("files[{name}]");
        assert!(
            !lost_reasons(pairs, &field).is_empty(),
            "{field}: {:?}",
            pairs.reports
        );
    }
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn a_dataset_manifest_with_its_files_names_the_verified_copies() {
    let old = scratch("full-manifest-old");
    let mut files = Vec::new();
    for (name, text) in [
        (
            "train.jsonl",
            "{\"prompt\":\"a\",\"chosen\":\"b\",\"rejected\":\"c\"}\n",
        ),
        (
            "dev.jsonl",
            "{\"prompt\":\"d\",\"chosen\":\"e\",\"rejected\":\"f\"}\n",
        ),
        (
            "eval.jsonl",
            "{\"prompt\":\"g\",\"chosen\":\"h\",\"rejected\":\"i\"}\n",
        ),
    ] {
        put(&old, &format!("prefs/{name}"), text.as_bytes());
        let facts = easylabs_legacy_import::facts_of(text.as_bytes());
        files.push(json!({"name": name, "bytes": facts.bytes, "sha256": facts.sha256}));
    }
    let manifest = json!({"schema": "easylabs-preference-dataset-v1", "files": files});
    put(
        &old,
        "prefs/preference-manifest.json",
        &serde_json::to_vec(&manifest).expect("json"),
    );
    let new = scratch("full-manifest-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    let made = outcome(&migration, "prefs/preference-manifest.json");
    assert!(made.problems.is_empty(), "{:?}", made.problems);
    assert!(
        migration
            .written
            .iter()
            .any(|path| path == "data/prefs_preference-manifest.json")
    );
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn a_tensor_graph_and_an_sgd_recipe_are_not_paired_by_guess() {
    let old = scratch("pairing-old");
    put(
        &old,
        "pilot/tensor-graph.json",
        br#"{"schema":"easy-labs-tensor-graph-v1","batch":4,"context":16,"vocab":16,
        "nodes":[{"id":"tokens","op":"input_ids","inputs":[],"options":{}},
                 {"id":"emb","op":"embedding","inputs":["tokens"],"options":{"width":8}},
                 {"id":"head","op":"head","inputs":["emb"],"options":{}}],"output":"head"}"#,
    );
    put(
        &old,
        "pilot/recipe.json",
        br#"{"schema":"easylabs-graph-sgd-recipe-v1","seed":3,"pre_updates":10,"sft_updates":5,"learning_rate":0.05}"#,
    );
    let new = scratch("pairing-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(
        !migration
            .written
            .iter()
            .any(|path| path.starts_with("recipes/")),
        "{:?}",
        migration.written
    );
    let recipe = outcome(&migration, "pilot/recipe.json");
    for field in ["learning_rate", "pre_updates", "seed", "sft_updates"] {
        assert!(
            lost_reasons(recipe, field)
                .iter()
                .any(|reason| reason.starts_with("not unique")),
            "{field}: {:?}",
            recipe.reports
        );
    }
    let graph = outcome(&migration, "pilot/tensor-graph.json");
    assert!(
        !lost_reasons(graph, "batch").is_empty(),
        "{:?}",
        graph.reports
    );
}

#[test]
fn an_architecture_gets_no_recipe_for_data_it_never_had() {
    let old = scratch("architecture-old");
    put(
        &old,
        "Beispiel_GRU.json",
        &sample_bytes("architektur/Beispiel_GRU.json"),
    );
    let new = scratch("architecture-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(new.join("graphs/Beispiel_GRU.json").is_file());
    assert!(!new.join("recipes/Beispiel_GRU.json").exists());
    let architecture = outcome(&migration, "Beispiel_GRU.json");
    assert!(
        !lost_reasons(architecture, "training").is_empty(),
        "{:?}",
        architecture.reports
    );
    common::assert_references_hold(&new, &migration.written);
}
