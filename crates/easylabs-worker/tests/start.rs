//! Runs that start from the weights of another run or of a model of the project, computed by
//! the real worker through the core.

mod common;

use common::{
    KeptRun, Lab, checkpoint_of, finish, finished, from_run, kept_run, last_checkpoint, pieces,
    plain_steps, steps, weights,
};
use easylabs_core::{
    CoreError, EvaluateOptions, ExportOptions, JobEnd, ModelFile, ModelToTake, RunState,
    StartFileKind, TryOutOptions,
    protocol::{CheckRequest, Request, WorkerMessage, decode_line},
};
use easylabs_engine::LlamaShape;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Event, Graph, Hardware, JsonFile, PreferenceSpec,
    Recipe, SCHEMA_VERSION, SafetyProfile, StartRecord, StartWeights, fingerprint,
};
use easylabs_weights::{WEIGHTS_FILE, WeightLimits, WeightsBuilder};
use std::{fs, io::Cursor, sync::OnceLock};

/// Requires `error` to have `code` and not to name a folder of the machine.
fn refused(lab: &Lab, error: &CoreError, code: &str) {
    assert_eq!(error.code(), code, "{error}");
    let root = lab.scratch.root.display().to_string();
    assert!(!error.to_string().contains(&root), "{error}");
}

/// Requires that a start of `recipe` is refused with `code` before a run is made, and a
/// check with the same code.
fn never_starts(lab: &Lab, recipe: &Recipe, code: &str) {
    let runs = || lab.core.runs(&lab.project).unwrap().len();
    let before = runs();
    let options = easylabs_core::RunOptions::default();
    let started = lab.core.start_run(&lab.project, recipe, options);
    refused(lab, &started.map(|_| ()).unwrap_err(), code);
    let checked = lab.core.check(&lab.project, recipe);
    refused(lab, &checked.map(|_| ()).unwrap_err(), code);
    assert_eq!(runs(), before);
}

/// A lab with the run every other run starts from: six steps of the transformer template. It is
/// the same run in every lab.
fn trained(name: &str) -> (Lab, Recipe, String) {
    static RUN: OnceLock<KeptRun> = OnceLock::new();
    let lab = Lab::from_template(name, "tiny-transformer");
    let mut recipe = plain_steps(&lab.recipe("recipes/default.json"), 0.05);
    recipe.steps = 6;
    recipe.checkpoint_every = 3;
    let run = kept_run(&RUN, &lab, &recipe);
    (lab, recipe, run)
}

#[test]
fn a_run_begins_with_exactly_the_numbers_another_run_ended_with() {
    let (lab, recipe, first) = trained("start-exact");
    let (step, _, sha256) = last_checkpoint(&lab.log(&first).events);
    assert_eq!(step, 6);
    // Steps of the size 0 leave every number as it was; the seed is another one, so random
    // numbers would show.
    let mut still = from_run(&plain_steps(&recipe, 0.0), &first, None);
    still.steps = 1;
    still.seed = recipe.seed + 1;
    let report = lab.core.check(&lab.project, &still).unwrap();
    let (second, events) = finished(&lab, &still);
    let trained = weights(&checkpoint_of(&lab, &first));
    assert!(!trained.is_empty());
    assert_eq!(weights(&checkpoint_of(&lab, &second)), trained);
    let fresh = Recipe {
        start: None,
        ..still.clone()
    };
    let (random, random_events) = finished(&lab, &fresh);
    assert_ne!(weights(&checkpoint_of(&lab, &random)), trained);

    let manifest = lab.core.run_detail(&lab.project, &second).unwrap().manifest;
    assert_eq!(
        manifest.start,
        Some(StartRecord {
            source: StartWeights::Run {
                run: first.clone(),
                step: Some(6),
            },
            sha256,
        })
    );
    // The log says how many numbers train; a run that starts from random numbers has the
    // log it always had.
    assert_eq!(
        events[1],
        Event::Parameters {
            step: 0,
            trainable: report.parameter_count,
            frozen: 0,
        }
    );
    let counts = |events: &[Event]| {
        events
            .iter()
            .filter(|event| matches!(event, Event::Parameters { .. }))
            .count()
    };
    assert_eq!((counts(&events), counts(&random_events)), (1, 0));
}

#[test]
fn a_run_with_a_start_is_evaluated_tried_out_and_exported_like_any_other() {
    let (lab, recipe, first) = trained("start-used");
    let mut still = from_run(&plain_steps(&recipe, 0.0), &first, Some(6));
    still.steps = 1;
    let (second, _) = finished(&lab, &still);
    // Both runs end with the same numbers, so all three answer the same for both.
    let loss = |run: &str| {
        lab.core
            .evaluate_run(&lab.project, run, &EvaluateOptions::split("validation"))
            .unwrap()
            .loss
            .to_bits()
    };
    assert_eq!(loss(&second), loss(&first));
    let answer = |run: &str| {
        let model = lab.core.try_out_model(&lab.project, run).unwrap();
        assert!(model.context >= 4, "{model:?}");
        let job = lab
            .core
            .try_out(&lab.project, run, &TryOutOptions::input("abc"))
            .unwrap();
        pieces(&job)
    };
    let tried = answer(&second);
    assert!(tried.len() > 1, "{tried:?}");
    assert_eq!(tried, answer(&first));
    let exported = |run: &str| {
        let folder = lab.scratch.path(&format!("export-{run}"));
        lab.core
            .export_run(&lab.project, run, &folder, &ExportOptions::default())
            .unwrap();
        weights(&folder.join(WEIGHTS_FILE))
    };
    assert_eq!(exported(&second), exported(&first));
}

#[test]
fn a_run_stopped_before_its_first_checkpoint_repeats_the_run_in_one_piece() {
    let (lab, recipe, first) = trained("start-repeat");
    let mut recipe = from_run(&recipe, &first, Some(3));
    recipe.checkpoint_every = 5;
    let (whole, events) = finished(&lab, &recipe);
    let wanted = steps(&events);
    assert_eq!(wanted.len(), 6);

    // Stopped before its first step.
    let job = lab.start(&recipe, Some(0));
    let run = job.run_id().to_owned();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    drop(job);
    let (events, end) = finish(&lab.resume(&run));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(steps(&events), wanted);
    assert_eq!(
        weights(&checkpoint_of(&lab, &run)),
        weights(&checkpoint_of(&lab, &whole))
    );

    // Ended after its second step, as by a crash: the log holds the steps and no checkpoint.
    let job = lab.start(&recipe, Some(2));
    let run = job.run_id().to_owned();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    drop(job);
    let path = lab.run_path(&run);
    let log = fs::read_to_string(path.join("events.jsonl")).unwrap();
    // The start, the counts and two steps.
    let kept: String = log.split_inclusive('\n').take(4).collect();
    fs::write(path.join("events.jsonl"), kept).unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    let detail = lab.core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Interrupted);
    assert_eq!(detail.summary.last_step, Some(2));
    let (events, end) = finish(&lab.resume(&run));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(steps(&events), wanted);

    // Continued from a checkpoint of its own, it computes the same too.
    let job = lab.start(&recipe, Some(4));
    let run = job.run_id().to_owned();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    drop(job);
    let (events, end) = finish(&lab.resume(&run));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(steps(&events), wanted[4..]);
}

#[test]
fn a_run_with_a_start_ends_with_the_same_numbers_wherever_it_was_stopped() {
    let (lab, plain, first) = trained("start-state");
    // The optimizer of the template keeps numbers of its own for every number of the model;
    // a run that goes on needs them too.
    let template = lab.recipe("recipes/default.json");
    assert_ne!(template.optimizer, plain.optimizer);
    let recipe = Recipe {
        optimizer: template.optimizer,
        ..from_run(&plain, &first, None)
    };
    let (whole, events) = finished(&lab, &recipe);
    let wanted = steps(&events);
    let trained = fs::read(checkpoint_of(&lab, &whole)).unwrap();
    // Stopped before, at and after its first regular checkpoint, which is that of step 3.
    for after in [1_u8, 3, 5] {
        let job = lab.start(&recipe, Some(u64::from(after)));
        let run = job.run_id().to_owned();
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        drop(job);
        let (events, end) = finish(&lab.resume(&run));
        assert_eq!(end, JobEnd::Finished, "{events:?}");
        assert_eq!(steps(&events), wanted[usize::from(after)..]);
        assert_eq!(last_checkpoint(&events).0, recipe.steps);
        let resumed = fs::read(checkpoint_of(&lab, &run)).unwrap();
        assert!(resumed == trained, "stopped after {after} steps");
    }
}

#[test]
fn weights_that_do_not_belong_to_the_run_are_refused_with_a_code() {
    let (lab, recipe, first) = trained("start-refused");
    never_starts(&lab, &from_run(&recipe, "run-missing", None), "EL-CORE-006");
    never_starts(&lab, &from_run(&recipe, &first, Some(4)), "EL-CORE-131");
    // Another graph.
    let graph = fs::read_to_string(lab.project.folder.join("graphs/main.json")).unwrap();
    let other = graph.replace("\"heads\": 4", "\"heads\": 2");
    assert_ne!(other, graph, "the template has an attention with 4 heads");
    lab.write("graphs/other.json", other.as_bytes());
    let mut elsewhere = from_run(&recipe, &first, None);
    elsewhere.graph = "graphs/other.json".to_owned();
    never_starts(&lab, &elsewhere, "EL-CORE-132");
    // The learning profile starts from no model of the library.
    let model = Recipe {
        start: Some(StartWeights::Model {
            name: "tiny".to_owned(),
        }),
        ..recipe.clone()
    };
    never_starts(&lab, &model, "EL-CORE-139");
}

/// A layer written as a formula.
const LEAKY: &str = r#"schema_version = 1
id = "my.leaky"
kind = "layer"
title = "Leaky rectifier"
summary = "Lets a small part of negative values through."
source = """
param slope = 0.2  # How much of a negative value passes.
relu(x) - slope * relu(-x)
"""
"#;

#[test]
fn a_formula_changed_since_the_other_run_makes_it_another_model() {
    let lab = Lab::new("start-formula");
    lab.write("blocks/my.leaky.toml", LEAKY.as_bytes());
    let graph = fs::read_to_string(lab.project.folder.join("graphs/main.json"))
        .unwrap()
        .replace("\"block\": \"std.gelu\"", "\"block\": \"my.leaky\"");
    lab.write("graphs/leaky.json", graph.as_bytes());
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = "graphs/leaky.json".to_owned();
    recipe.steps = 2;
    let (first, _) = finished(&lab, &recipe);
    let next = from_run(&recipe, &first, None);
    finished(&lab, &next);
    // The graph file is the same, the model is not.
    lab.write(
        "blocks/my.leaky.toml",
        LEAKY.replace("0.2 ", "0.3 ").as_bytes(),
    );
    never_starts(&lab, &next, "EL-CORE-132");
}

/// A tiny model built like Llama that reads bytes.
fn llama() -> LlamaShape {
    LlamaShape {
        vocab: 256,
        width: 8,
        layers: 2,
        heads: 2,
        kv_heads: 1,
        hidden: 12,
        context: 32,
        theta: 10_000.0,
        epsilon: 1e-5,
        tied: true,
        attention_bias: false,
    }
}

/// The configuration of [`llama`] as it is published.
fn llama_config() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "model_type": "llama", "hidden_act": "silu", "vocab_size": 256, "hidden_size": 8,
        "num_hidden_layers": 2, "num_attention_heads": 2, "num_key_value_heads": 1,
        "intermediate_size": 12, "max_position_embeddings": 32, "rope_theta": 10_000.0,
        "rms_norm_eps": 1e-5, "tie_word_embeddings": true
    }))
    .unwrap()
}

/// The weights of [`llama`] with made-up numbers, under their published names.
fn llama_weights() -> Vec<u8> {
    let mut state = 1_u64;
    let mut number = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.2
    };
    let mut builder = WeightsBuilder::new();
    let mut add = |name: &str, shape: Vec<u64>| {
        let count = shape.iter().product::<u64>();
        let values: Vec<f32> = (0..count).map(|_| number()).collect();
        builder.add_f32(name, shape, &values).unwrap();
    };
    add("model.embed_tokens.weight", vec![256, 8]);
    for layer in 0..2 {
        let name = |part: &str| format!("model.layers.{layer}.{part}.weight");
        add(&name("input_layernorm"), vec![8]);
        add(&name("self_attn.q_proj"), vec![8, 8]);
        add(&name("self_attn.k_proj"), vec![4, 8]);
        add(&name("self_attn.v_proj"), vec![4, 8]);
        add(&name("self_attn.o_proj"), vec![8, 8]);
        add(&name("post_attention_layernorm"), vec![8]);
        add(&name("mlp.gate_proj"), vec![12, 8]);
        add(&name("mlp.up_proj"), vec![12, 8]);
        add(&name("mlp.down_proj"), vec![8, 12]);
    }
    add("model.norm.weight", vec![8]);
    builder.to_bytes(&WeightLimits::unbounded()).unwrap()
}

/// A lab in the standard profile that took [`llama`] from a folder beside the project, and a
/// recipe of two steps that starts from it.
fn with_model(name: &str) -> (Lab, Recipe) {
    with_model_files(name, Vec::new())
}

/// [`with_model`], where the model has the files `more` too.
fn with_model_files(name: &str, more: Vec<(&str, Vec<u8>)>) -> (Lab, Recipe) {
    let mut lab = Lab::new(name);
    lab.use_standard_profile();
    let library = lab.scratch.path("library");
    fs::create_dir_all(&library).unwrap();
    let files = [
        ("config.json", llama_config()),
        ("model.safetensors", llama_weights()),
    ]
    .into_iter()
    .chain(more)
    .map(|(name, bytes)| {
        fs::write(library.join(name), &bytes).unwrap();
        ModelFile {
            path: name.to_owned(),
            from: library.join(name),
            sha256: fingerprint(&bytes),
            bytes: bytes.len() as u64,
        }
    })
    .collect();
    let model = ModelToTake {
        name: "tiny-llama".to_owned(),
        source: "https://example.org/tiny-llama".to_owned(),
        revision: "main@1".to_owned(),
        files,
    };
    lab.core.take_model(&lab.project, &model).unwrap();
    let graph = llama().graph().unwrap().to_json().unwrap();
    lab.write("graphs/llama.json", &graph);
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = "graphs/llama.json".to_owned();
    recipe.batch = 2;
    recipe.steps = 2;
    recipe.start = Some(StartWeights::Model {
        name: "tiny-llama".to_owned(),
    });
    (lab, recipe)
}

#[test]
fn a_run_starts_from_a_model_that_was_taken_into_the_project() {
    let (lab, recipe) = with_model("start-model");
    lab.core.check(&lab.project, &recipe).unwrap();
    let (run, events) = finished(&lab, &recipe);
    let losses = steps(&events);
    assert_eq!(losses.len(), 2);
    assert!(losses.iter().all(|(_, loss, _)| loss.is_finite()));
    let manifest = lab.core.run_detail(&lab.project, &run).unwrap().manifest;
    assert_eq!(
        manifest.start,
        Some(StartRecord {
            source: StartWeights::Model {
                name: "tiny-llama".to_owned(),
            },
            sha256: fingerprint(&llama_weights()),
        })
    );
    // With steps of the size 0 the numbers are still those of the model.
    let mut still = plain_steps(&recipe, 0.0);
    still.steps = 1;
    let (run, _) = finished(&lab, &still);
    let held = weights(&checkpoint_of(&lab, &run));
    let published = weights(
        &lab.project
            .folder
            .join("models/tiny-llama/model.safetensors"),
    );
    assert_eq!(held.len(), published.len());
    assert_eq!(held["embed/weight"], published["model.embed_tokens.weight"]);
    assert_eq!(held["norm/gain"], published["model.norm.weight"]);
    // Stopped before its first step, the run begins again with the model.
    let job = lab.start(&recipe, Some(0));
    let run = job.run_id().to_owned();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    drop(job);
    assert_eq!(steps(&finish(&lab.resume(&run)).0), losses);
}

/// Writes the dataset `data/ids.json`: two examples of token ids below `vocab`.
fn token_ids(lab: &Lab, vocab: i64) {
    let line = |ids: [i64; 4]| format!("{{\"ids\":{:?},\"target\":{:?}}}\n", &ids[..3], &ids[1..]);
    let last = vocab - 1;
    let bytes = [line([1, 2, 3, last]), line([last, 3, 2, 1])]
        .concat()
        .into_bytes();
    lab.write("data/ids/train.jsonl", &bytes);
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "ids".to_owned(),
        title: None,
        format: DatasetFormat::JsonLines,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".to_owned(),
            file: "data/ids/train.jsonl".to_owned(),
            sha256: fingerprint(&bytes),
            bytes: bytes.len() as u64,
        }],
    };
    lab.write("data/ids.json", &dataset.to_json().unwrap());
}

#[test]
fn a_model_with_a_tokenizer_trains_on_token_ids_and_never_on_text() {
    let tokenizer = vec![("tokenizer.json", b"{}".to_vec())];
    let (lab, text) = with_model_files("start-tokenizer", tokenizer);
    never_starts(&lab, &text, "EL-CORE-129");
    let mut ids = text.clone();
    ids.data = "data/ids.json".to_owned();
    token_ids(&lab, 256);
    lab.core.check(&lab.project, &ids).unwrap();
    let (first, events) = finished(&lab, &ids);
    assert_eq!(steps(&events).len(), 2);
    // The model is the same after its training, so a run that goes on from it is told the
    // same, and so is its evaluation.
    never_starts(&lab, &from_run(&text, &first, None), "EL-CORE-129");
    finished(&lab, &from_run(&ids, &first, None));
    let mut on_text = EvaluateOptions::split("train");
    on_text.dataset = Some(text.data.clone());
    let error = lab.core.evaluate_run(&lab.project, &first, &on_text);
    refused(&lab, &error.map(|_| ()).unwrap_err(), "EL-CORE-129");
    // Ids the model does not have are refused by the worker, which reads them.
    token_ids(&lab, 257);
    let mut beyond = ids;
    beyond.start = Some(StartWeights::Model {
        name: "tiny-llama".to_owned(),
    });
    let error = lab.core.check(&lab.project, &beyond).unwrap_err();
    refused(&lab, &error, "EL-WORKER-004");
}

#[test]
fn a_model_that_does_not_fit_or_was_changed_starts_no_run() {
    let (lab, recipe) = with_model("start-model-refused");
    let unknown = Recipe {
        start: Some(StartWeights::Model {
            name: "other".to_owned(),
        }),
        ..recipe.clone()
    };
    never_starts(&lab, &unknown, "EL-CORE-134");
    // The graph of the template is not the graph of the model. Only the worker can tell: the
    // check and the run say the same, and the run is not made.
    let wrong = Recipe {
        graph: "graphs/main.json".to_owned(),
        ..recipe.clone()
    };
    let checked = lab.core.check(&lab.project, &wrong).unwrap_err();
    refused(&lab, &checked, "EL-WORKER-016");
    let job = lab.start(&wrong, None);
    let (events, end) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    let JobEnd::Failed(failure) = end else {
        panic!("{end:?}");
    };
    assert_eq!(failure.code, "EL-WORKER-016", "{failure}");
    assert!(lab.core.runs(&lab.project).unwrap().is_empty());
    // One changed byte in the weights, then in the configuration.
    for file in ["model.safetensors", "config.json"] {
        let path = lab.project.folder.join("models/tiny-llama").join(file);
        let whole = fs::read(&path).unwrap();
        let mut changed = whole.clone();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&path, &changed).unwrap();
        never_starts(&lab, &recipe, "EL-IR-314");
        fs::write(&path, &whole).unwrap();
    }
    finished(&lab, &recipe);
}

/// The core refuses such a recipe itself; the worker must not rely on it.
#[test]
fn the_worker_refuses_what_an_order_leaves_open() {
    let lab = Lab::new("start-kind");
    let read = |relative: &str| fs::read(lab.project.folder.join(relative)).unwrap();
    let mut recipe = lab.recipe("recipes/default.json");
    let graph = Graph::from_json(&read(&recipe.graph)).unwrap();
    let dataset = DatasetManifest::from_json(&read(&recipe.data)).unwrap();
    let answer = |recipe: &Recipe| {
        let request = Request::Check {
            schema_version: SCHEMA_VERSION,
            check: Box::new(CheckRequest {
                project: lab.project.folder.clone(),
                limits: SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
                blocks: Vec::new(),
                graph: graph.clone(),
                recipe: Some(recipe.clone()),
                dataset: Some(dataset.clone()),
                start: None,
            }),
        };
        let mut order = serde_json::to_vec(&request).unwrap();
        order.push(b'\n');
        let mut output = Vec::new();
        easylabs_worker::run(Cursor::new(order), &mut output);
        let last = output
            .split(|byte| *byte == b'\n')
            .rfind(|line| !line.is_empty())
            .unwrap();
        match decode_line::<WorkerMessage>(last).unwrap() {
            WorkerMessage::Failure { failure } => failure.code,
            other => panic!("{other:?}"),
        }
    };
    // A start the order says nothing about is not passed over either.
    recipe.start = Some(StartWeights::Run {
        run: "run-1".to_owned(),
        step: Some(1),
    });
    assert_eq!(answer(&recipe), "EL-WORKER-001");
    // Text holds no preference pairs to learn from.
    recipe.preference = Some(PreferenceSpec { beta: 0.1 });
    assert_eq!(answer(&recipe), "EL-WORKER-018");
}

#[test]
fn the_checkpoint_of_a_run_is_found_by_its_step_and_proven() {
    let lab = Lab::new("start-from-run");
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.steps = 6;
    recipe.checkpoint_every = 2;
    let job = lab.start(&recipe, None);
    let run = job.run_id().to_owned();
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished);
    let (_, file, sha256) = last_checkpoint(&events);
    let detail = lab.core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    let graph = detail.manifest.graph_sha256;
    let find = |step| lab.core.run_weights(&lab.project, &run, step, &graph);

    let last = find(None).unwrap();
    assert_eq!(last.file, format!("runs/{run}/{file}"));
    assert_eq!(last.sha256, sha256);
    assert_eq!(
        last.kind,
        StartFileKind::Checkpoint {
            run: run.clone(),
            step: 6
        }
    );
    assert_eq!(find(Some(6)).unwrap(), last);
    let earlier = find(Some(2)).unwrap();
    assert_ne!(earlier.sha256, last.sha256);

    let refused = |error: easylabs_core::CoreError, code: &str| {
        assert_eq!(error.code(), code, "{error}");
        let root = lab.scratch.root.display().to_string();
        assert!(!error.to_string().contains(&root), "{error}");
    };
    refused(find(Some(3)).unwrap_err(), "EL-CORE-131");
    let other = "0".repeat(64);
    refused(
        lab.core
            .run_weights(&lab.project, &run, None, &other)
            .unwrap_err(),
        "EL-CORE-132",
    );
    refused(
        lab.core
            .run_weights(&lab.project, "run-missing", None, &graph)
            .unwrap_err(),
        "EL-CORE-006",
    );

    // A changed byte in an earlier checkpoint: that one is refused, the others are not.
    let path = lab.project.folder.join(&earlier.file);
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    refused(find(Some(2)).unwrap_err(), "EL-IR-314");
    assert_eq!(find(None).unwrap(), last);
}

#[test]
fn a_run_without_a_checkpoint_gives_no_weights() {
    let lab = Lab::new("start-without-checkpoint");
    let recipe = lab.recipe("recipes/default.json");
    // Stopped before its first step, so it writes no checkpoint.
    let job = lab.start(&recipe, Some(0));
    let run = job.run_id().to_owned();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let graph = lab
        .core
        .run_detail(&lab.project, &run)
        .unwrap()
        .manifest
        .graph_sha256;
    let error = lab
        .core
        .run_weights(&lab.project, &run, None, &graph)
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-130", "{error}");
}
