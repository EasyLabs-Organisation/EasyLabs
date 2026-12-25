//! Jobs, orders, receipts and run reports.

mod common;

use common::{limits, put, sample, sample_bytes, scratch, sorted, synthetic};
use easylabs_ir::{Event, EventLog, Hardware, JsonFile, ParamValue, Recipe, SafetyProfile, order};
use easylabs_legacy_import::{
    MigrationOptions, RecipeTargets, TextTrainingSettings, facts_of, import_job, import_toy_run,
    migrate, text_job_recipes,
};
use serde_json::{Value, json};
use std::fs;

const SHA: &str = "2c9c07653827edef008206648f429c7bc9bf2214986fba3608a61e4010634868";

fn targets() -> RecipeTargets {
    RecipeTargets {
        graph: "graphs/job.json".to_owned(),
        data: "data/job-pretraining.json".to_owned(),
        sft_data: "data/job-sft.json".to_owned(),
    }
}

fn ir_limits() -> easylabs_ir::Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// A configurable job in the layout of the old program.
fn job_v2() -> Value {
    let mut job = sample("job/job.json");
    job["schema"] = json!("kb-native-text-worker-job-v2");
    job["recipe"] =
        json!({"seed": 5, "width": 16, "context_tokens": 32, "pre_updates": 40, "sft_updates": 20});
    job
}

/// The checkpoint a midtraining job of the old program started from, with these rates.
fn start_with(first: Value, second: Value) -> Vec<u8> {
    let mut payload = synthetic::checkpoint()["payload"].clone();
    payload["pre_lr_bits"] = first;
    payload["sft_lr_bits"] = second;
    let sha256 = facts_of(&serde_json::to_vec(&payload).unwrap()).sha256;
    serde_json::to_vec(&json!({"payload": payload, "payload_sha256": sha256})).unwrap()
}

/// A midtraining job that names the checkpoint `start` by its checksum.
fn job_mid(start: &[u8]) -> Value {
    let mut job = job_v2();
    job["schema"] = json!("kb-native-text-mid-worker-job-v1");
    job["recipe"] =
        json!({"seed": 17, "width": 12, "context_tokens": 4, "pre_updates": 40, "sft_updates": 20});
    job["checkpoint_sha256"] = json!(facts_of(start).sha256);
    job
}

/// The learning rate of `recipe`.
fn rate_of(recipe: &Recipe) -> f64 {
    match recipe.schedule.params.get("lr") {
        Some(ParamValue::Float(rate)) => *rate,
        other => panic!("no learning rate: {other:?}"),
    }
}

/// A receipt in the layout of the old program; no real one exists.
fn receipt(schema: &str) -> Value {
    let job = job_v2();
    json!({
        "schema": schema,
        "order_sha256": SHA,
        "job_sha256": SHA,
        "backend": "native_configurable_cpu_text_worker_v2",
        "state": "prepared_not_started",
        "recipe": {"seed": 5, "width": 16, "context_tokens": 32, "pre_updates": 40, "sft_updates": 20,
                   "pre_lr_decimal": "0.08", "sft_lr_decimal": "0.12", "worker_threads": 1},
        "profile": job["profile"],
        "hard_limits_applied": false,
        "cloud_compatible": false,
        "dataset_binding": null
    })
}

#[test]
fn the_real_fixed_job_gives_the_fixed_settings_of_the_worker() {
    let job = import_job(&sample("job/job.json"), None, &limits()).expect("job");
    assert_eq!(
        job.settings,
        Some(TextTrainingSettings {
            seed: 17,
            width: 12,
            context_tokens: 4,
            first_updates: 96,
            sft_updates: 256,
            learning_rates: Some((0.08, 0.12)),
            midtraining: false,
        })
    );
    assert_eq!(job.report.lost_fields(), ["profile"]);
    assert_eq!(job.report.elsewhere_fields(), ["files"]);
    assert_eq!(
        sorted(job.report.assumed_fields()),
        ["(learning rates)", "(recipe)"]
    );
    assert_eq!(job.summary.get("profile.cpu_logical_budget"), Some("4"));
    let unsupported = import_job(&sample("job/unsupported.json"), None, &limits())
        .expect("a GPU request is read");
    assert_eq!(
        unsupported.summary.get("profile.gpu_percent_requested"),
        Some("25")
    );
    assert_eq!(unsupported.report.lost_fields(), ["profile"]);
}

#[test]
fn a_text_job_becomes_a_graph_and_two_recipes() {
    let job = import_job(&job_v2(), None, &limits()).expect("job");
    let settings = job.settings.expect("settings");
    let (graph, recipes) = text_job_recipes(&settings, &targets()).expect("recipes");
    order(&graph.graph, &ir_limits().graph).expect("a valid graph");
    let stages: Vec<(&str, u64, &str)> = recipes
        .iter()
        .map(|stage| {
            (
                stage.stage.as_str(),
                stage.recipe.steps,
                stage.recipe.data.as_str(),
            )
        })
        .collect();
    assert_eq!(
        stages,
        [
            ("pretraining", 40, "data/job-pretraining.json"),
            ("sft", 20, "data/job-sft.json")
        ]
    );
    for stage in &recipes {
        assert_eq!((stage.recipe.batch, stage.recipe.seed), (1, 5));
        stage.recipe.check(&ir_limits()).expect("a valid recipe");
    }
    assert_eq!(graph.report.lost_fields(), ["(stage order)"]);
}

/// A job states none of these, so the report names each as a value the import put in.
#[test]
fn every_value_of_a_recipe_the_job_does_not_state_is_named_as_assumed() {
    let job = import_job(&job_v2(), None, &limits()).expect("job");
    assert_eq!(job.report.assumed_fields(), ["(learning rates)"]);
    let settings = job.settings.expect("settings");
    let (graph, recipes) = text_job_recipes(&settings, &targets()).expect("recipes");
    assert_eq!(
        sorted(graph.report.assumed_fields()),
        [
            "(batch)",
            "(checkpoint_every)",
            "(data)",
            "(device)",
            "(graph path)",
            "(graph)",
            "(loss)",
            "(optimizer)",
            "(schedule)",
            "(sft_data)"
        ]
    );
    let value_of = |field: &str| {
        let mut items = graph.report.assumed.iter();
        items
            .find(|item| item.field == field)
            .map(|item| item.value.clone())
    };
    for stage in &recipes {
        let recipe = &stage.recipe;
        assert_eq!(value_of("(batch)"), Some(recipe.batch.to_string()));
        for (field, block) in [
            ("(loss)", &recipe.loss),
            ("(optimizer)", &recipe.optimizer),
            ("(schedule)", &recipe.schedule),
        ] {
            assert_eq!(value_of(field), Some(json!(block.id).to_string()));
        }
    }
}

#[test]
fn a_midtraining_job_loses_its_starting_checkpoint() {
    let start = start_with(json!(0.25_f32.to_bits()), json!(0.3_f32.to_bits()));
    let read = import_job(&job_mid(&start), Some(&start[..]), &limits()).expect("mid job");
    assert_eq!(
        sorted(read.report.lost_fields()),
        ["checkpoint_sha256", "profile"]
    );
    let settings = read.settings.expect("settings");
    assert!(settings.midtraining);
    let (_, recipes) = text_job_recipes(&settings, &targets()).expect("recipes");
    assert_eq!(recipes[0].stage, "midtraining");
}

/// The old worker went on with the rates of the checkpoint, and the numbers are the decimals the
/// user typed, not the nearest 32-bit floats written out.
#[test]
fn a_midtraining_job_takes_the_learning_rates_of_its_checkpoint() {
    let start = start_with(json!(0.02_f32.to_bits()), json!(0.3_f32.to_bits()));
    let read = import_job(&job_mid(&start), Some(&start[..]), &limits()).expect("mid job");
    let rates: Vec<&str> = read
        .report
        .assumed
        .iter()
        .filter(|item| item.field == "(learning rates)")
        .map(|item| item.value.as_str())
        .collect();
    assert_eq!(rates, ["\"0.02 and 0.3\""]);
    let settings = read.settings.expect("settings");
    assert_eq!(settings.learning_rates, Some((0.02, 0.3)));
    let (_, recipes) = text_job_recipes(&settings, &targets()).expect("recipes");
    let rates: Vec<f64> = recipes.iter().map(|made| rate_of(&made.recipe)).collect();
    assert_eq!(rates, [0.02, 0.3]);
    for made in &recipes {
        made.recipe.check(&ir_limits()).expect("a valid recipe");
    }
}

#[test]
fn a_midtraining_job_without_the_rates_of_its_checkpoint_makes_no_recipe() {
    let good = json!(0.08_f32.to_bits());
    let named = start_with(good.clone(), good.clone());
    let other = start_with(good.clone(), json!(0.5_f32.to_bits()));
    let mut cases = vec![
        (job_mid(&named), None),
        (job_mid(&named), Some(other)),
        (job_mid(b"no JSON"), Some(b"no JSON".to_vec())),
        (job_mid(b"{}"), Some(b"{}".to_vec())),
    ];
    // Rates the old worker refused, and values that are no 32-bit float.
    for bad in [
        json!(0.75_f32.to_bits()),
        json!(0.0_f32.to_bits()),
        json!(f32::NAN.to_bits()),
        json!(u64::MAX),
        json!("0.08"),
        Value::Null,
    ] {
        let start = start_with(good.clone(), bad);
        cases.push((job_mid(&start), Some(start)));
    }
    for (index, (job, start)) in cases.into_iter().enumerate() {
        let read = import_job(&job, start.as_deref(), &limits()).expect("mid job");
        assert_eq!(
            sorted(read.report.lost_fields()),
            [
                "(learning rates)",
                "checkpoint_sha256",
                "profile",
                "recipe.pre_updates",
                "recipe.seed",
                "recipe.sft_updates"
            ],
            "case {index}"
        );
        let mut lost = read.report.lost.iter();
        let rates = lost.find(|item| item.field == "(learning rates)");
        assert_eq!(rates.map(|item| item.value.as_str()), Some("unknown"));
        assert!(!read.report.assumed_fields().contains(&"(learning rates)"));
        let settings = read.settings.expect("settings");
        assert_eq!(settings.learning_rates, None, "case {index}");
        let (graph, recipes) = text_job_recipes(&settings, &targets()).expect("a graph");
        assert!(recipes.is_empty(), "case {index}");
        assert_eq!(graph.report.assumed_fields(), ["(graph)"]);
        assert!(graph.report.is_complete(), "case {index}");
    }
}

#[test]
fn a_receipt_names_every_field_it_does_not_carry() {
    let read = import_job(&receipt("kb-lab-job-receipt-v2"), None, &limits()).expect("receipt");
    let settings = read.settings.expect("settings");
    assert_eq!(settings.learning_rates, Some((0.08, 0.12)));
    assert_eq!(
        sorted(read.report.lost_fields()),
        [
            "backend",
            "cloud_compatible",
            "dataset_binding",
            "hard_limits_applied",
            "job_sha256",
            "order_sha256",
            "profile",
            "recipe.worker_threads",
            "state"
        ]
    );
    let mut mid = receipt("kb-lab-mid-job-receipt-v1");
    mid["checkpoint_sha256"] = json!(SHA);
    mid["midtraining_preflight"] = json!({"schema": "kb-native-midtraining-preflight-v1"});
    let read = import_job(&mid, None, &limits()).expect("mid receipt");
    let settings = read.settings.expect("settings");
    assert!(settings.midtraining);
    assert_eq!(settings.learning_rates, None);
    let lost = read.report.lost_fields();
    for field in [
        "(learning rates)",
        "checkpoint_sha256",
        "midtraining_preflight",
        "recipe.pre_lr_decimal",
        "recipe.pre_updates",
        "recipe.seed",
        "recipe.sft_lr_decimal",
        "recipe.sft_updates",
    ] {
        assert!(lost.contains(&field), "{field} in {lost:?}");
    }
}

/// The old program wrote its fixed learning rates into every receipt, also into the one of a
/// midtraining, which went on with others.
#[test]
fn the_rates_of_a_midtraining_receipt_are_not_believed() {
    let start = start_with(json!(0.25_f32.to_bits()), json!(0.5_f32.to_bits()));
    let mut mid = receipt("kb-lab-mid-job-receipt-v1");
    mid["checkpoint_sha256"] = json!(facts_of(&start).sha256);
    let read = import_job(&mid, Some(&start[..]), &limits()).expect("mid receipt");
    let settings = read.settings.expect("settings");
    assert_eq!(settings.learning_rates, Some((0.25, 0.5)));
    let lost = read.report.lost_fields();
    assert!(lost.contains(&"recipe.pre_lr_decimal"), "{lost:?}");
    assert!(lost.contains(&"recipe.sft_lr_decimal"), "{lost:?}");
}

#[test]
fn an_order_and_a_worker_report_are_summaries_only() {
    let order = json!({
        "schema": "kb-lab-order-v1",
        "parent_sha256": null,
        "plan": {"schema": "kb-lab-flow-v1", "seed": 17, "steps": [{"id": "goal", "included": true}]},
        "plan_check": {"ok": true},
        "execution": {"state": "planning_only", "datasets_bound": false, "backend_bound": false, "start_authorized": false},
        "revision_sha256": SHA
    });
    let read = import_job(&order, None, &limits()).expect("order");
    assert_eq!(read.settings, None);
    assert_eq!(read.report.lost_fields(), ["(file)"]);
    assert_eq!(read.summary.get("plan.steps[0].id"), Some("goal"));
    assert_eq!(read.summary.get("parent_sha256"), Some("null"));
    let report =
        import_job(&sample("worker-output/report.json"), None, &limits()).expect("worker report");
    assert_eq!(
        report.summary.get("evaluation.after.exact_answers"),
        Some("2")
    );
}

#[test]
fn damaged_and_hostile_jobs_are_refused() {
    let mut cases = Vec::new();
    for (field, value) in [
        ("width", json!(1_000_000_000_000_u64)),
        ("width", json!(3)),
        ("context_tokens", json!(5)),
        ("pre_updates", json!(0)),
        ("seed", json!(-1)),
        ("seed", json!(1e40)),
        ("sft_updates", json!("20")),
    ] {
        let mut job = job_v2();
        job["recipe"][field] = value;
        cases.push(job);
    }
    let mut extra = job_v2();
    extra["recipe"]["lr"] = json!(0.1);
    cases.push(extra);
    let mut files = job_v2();
    files["files"] = json!(["../../train.txt", SHA, SHA]);
    cases.push(files);
    let mut unknown = sample("job/job.json");
    unknown["token"] = json!("secret");
    cases.push(unknown);
    let mut rate = receipt("kb-lab-job-receipt-v1");
    rate["recipe"]["pre_lr_decimal"] = json!("NaN");
    cases.push(rate);
    for case in cases {
        let error = import_job(&case, None, &limits()).expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{error}");
    }
    let error =
        import_job(&json!({"schema": "kb-lab-order-v9"}), None, &limits()).expect_err("unknown");
    assert_eq!(error.code(), "EL-LEGACY-004");
}

#[test]
fn the_real_run_report_becomes_an_event_log() {
    let report = sample("architektur/Lauf_Transformer_A01/report.json");
    let architecture = sample_bytes("architektur/Lauf_Transformer_A01/architecture.json");
    let run = import_toy_run(
        &report,
        Some(&architecture[..]),
        "Lauf_Transformer_A01",
        &limits(),
    )
    .expect("run");
    assert_eq!(run.events.len(), 8, "start, six traced steps, end");
    assert!(
        matches!(run.events[1], Event::Step { step: 1, learning_rate, .. } if learning_rate == 0.004)
    );
    assert!(matches!(run.events[7], Event::Finished { step: 50, loss } if loss == 0.007734));
    let mut bytes = Vec::new();
    for event in &run.events {
        bytes.extend(event.to_line().expect("line").into_bytes());
    }
    let log = EventLog::parse(&bytes).expect("a valid log");
    assert_eq!(log.status(), easylabs_ir::RunStatus::Finished);
    assert_eq!(
        sorted(run.report.lost_fields()),
        [
            "architecture_sha256",
            "checkpoint_kind",
            "graph",
            "label",
            "loss_after",
            "loss_before",
            "parameters",
            "runner_sha256",
            "runtime",
            "seconds",
            "train_tokens",
            "train_trace[*][2]",
            "weights_sha256"
        ]
    );
    assert_eq!(run.summary.get("runtime.device"), Some("CPU"));
}

#[test]
fn a_run_report_without_its_architecture_keeps_only_a_summary() {
    let report = sample("architektur/Lauf_Transformer_A01/report.json");
    let run = import_toy_run(&report, None, "run", &limits()).expect("run");
    assert!(run.events.is_empty());
    assert!(run.report.lost_fields().contains(&"train_trace"));
    assert!(run.report.lost_fields().contains(&"steps"));
}

#[test]
fn a_damaged_run_report_is_refused() {
    let report = sample("architektur/Lauf_Transformer_A01/report.json");
    let architecture = sample_bytes("architektur/Lauf_Transformer_A01/architecture.json");
    for (trace, steps) in [
        (json!([[1, 2.0, 1.0], [1, 1.0, 1.0]]), json!(1)),
        (json!([[1, 2.0, 1.0], [10, 1.0, 1.0]]), json!(50)),
        (json!([[0, 2.0, 1.0]]), json!(0)),
        (json!([[1, "x", 1.0]]), json!(1)),
        (json!([[1, 2.0]]), json!(1)),
        (json!("trace"), json!(1)),
        (json!([]), json!(1)),
    ] {
        let mut damaged = report.clone();
        damaged["train_trace"] = trace;
        damaged["steps"] = steps;
        let error = import_toy_run(&damaged, Some(&architecture[..]), "run", &limits())
            .expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{error}");
    }
    let error = import_toy_run(&report, Some(&architecture[..]), "../run", &limits())
        .expect_err("a bad run name");
    assert_eq!(error.code(), "EL-LEGACY-005");
}

#[test]
fn a_run_report_names_its_architecture_by_checksum_steps_and_tokens() {
    let report = sample("architektur/Lauf_Transformer_A01/report.json");
    let bytes = sample_bytes("architektur/Lauf_Transformer_A01/architecture.json");
    let not_unique = |run: &easylabs_legacy_import::RunImport| {
        assert!(run.events.is_empty());
        assert!(
            run.report
                .lost
                .iter()
                .any(|item| item.field == "train_trace" && item.reason.starts_with("not unique")),
            "{:?}",
            run.report.lost
        );
    };
    let mut other = sample("architektur/Lauf_Transformer_A01/architecture.json");
    other["training"]["lr"] = json!(9.0);
    let other = serde_json::to_vec(&other).expect("json");
    not_unique(
        &import_toy_run(&report, Some(&other[..]), "run", &limits()).expect("another architecture"),
    );

    let mut unnamed = report.clone();
    unnamed
        .as_object_mut()
        .expect("object")
        .remove("architecture_sha256");
    not_unique(&import_toy_run(&unnamed, Some(&bytes[..]), "run", &limits()).expect("no checksum"));

    // The checksum matches, but the report itself was changed to state other counts.
    let mut tokens = report.clone();
    tokens["train_tokens"] = json!(9_601);
    not_unique(&import_toy_run(&tokens, Some(&bytes[..]), "run", &limits()).expect("other tokens"));
    let mut steps = report.clone();
    steps["steps"] = json!(40);
    steps["train_trace"] = json!([[1, 2.0, 1.0], [40, 1.0, 1.0]]);
    not_unique(&import_toy_run(&steps, Some(&bytes[..]), "run", &limits()).expect("other steps"));

    let run =
        import_toy_run(&report, Some(&bytes[..]), "run", &limits()).expect("its own architecture");
    assert_eq!(run.events.len(), 8);
}

/// The old worker went on from the checkpoint beside the job and with its rates, which the user
/// could choose, so the constants of the other jobs are wrong here. A recipe states the rates of
/// the checkpoint, or there is none.
#[test]
fn no_recipe_of_a_midtraining_job_states_rates_its_checkpoint_contradicts() {
    let old = scratch("mid-rates-old");
    let new = scratch("mid-rates-new");
    let start = start_with(json!(0.25_f32.to_bits()), json!(0.5_f32.to_bits()));
    let job = job_mid(&start);
    put(&old, "job/mid-start.json", &start);
    put(&old, "job/job.json", &serde_json::to_vec(&job).unwrap());
    for name in ["train.txt", "sft.jsonl", "eval.jsonl"] {
        let path = format!("job/{name}");
        put(&old, &path, &sample_bytes(&path));
    }
    let options = MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    };
    let migration = migrate(&old, &new, &options, &limits()).expect("migration");
    let file = migration
        .files
        .iter()
        .find(|file| file.path == "job/job.json")
        .expect("the job");
    assert_eq!(
        file.format.as_deref(),
        Some("kb-native-text-mid-worker-job-v1")
    );
    assert!(file.problems.is_empty(), "{:?}", file.problems);
    let mut rates = Vec::new();
    for made in file.made.iter().filter(|path| path.starts_with("recipes/")) {
        let recipe = Recipe::load(&new.join(made)).expect("recipe");
        let rate = rate_of(&recipe);
        assert!([0.25, 0.5].contains(&rate), "{made} states {rate}");
        rates.push(rate);
    }
    assert_eq!(rates.len(), 2, "both stages of the job have a recipe");

    // Without the checkpoint nobody knows the rates: no recipe, and no word of a failure.
    fs::remove_file(old.join("job/mid-start.json")).expect("no checkpoint");
    let new_too = scratch("mid-rates-without");
    let migration = migrate(&old, &new_too, &options, &limits()).expect("migration");
    let mut files = migration.files.iter();
    let file = files.find(|file| file.path == "job/job.json");
    let file = file.expect("the job");
    assert!(file.problems.is_empty(), "{:?}", file.problems);
    assert!(file.made.iter().any(|path| path.starts_with("graphs/")));
    assert!(!file.made.iter().any(|path| path.starts_with("recipes/")));
    let mut lost = file.reports.iter().flat_map(|report| &report.lost);
    assert!(lost.any(|item| item.field == "(learning rates)" && item.value == "unknown"));
    for folder in [old, new, new_too] {
        let _ = fs::remove_dir_all(folder);
    }
}
