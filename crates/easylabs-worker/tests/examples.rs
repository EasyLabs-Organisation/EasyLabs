//! Training and evaluating on examples of token ids, the data most templates come with: the
//! real worker takes the very batches the templates are checked with, a run that is resumed
//! goes on with the same numbers, and data the model cannot read is refused with its reason.

mod common;

use common::{JOB_LIMIT, Lab, finish, steps};
use easylabs_api::{CompileRequest, Engine};
use easylabs_core::{CoreError, EvaluateOptions, JobEnd, JobHandle, Project, RunOptions};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Hardware, JsonFile, Recipe, SCHEMA_VERSION,
    SafetyProfile, fingerprint,
};
use easylabs_std::{Batches, Library, batch_types};
use std::fs;

/// A lab whose project is made from `template`.
fn lab_of(template: &str) -> Lab {
    let mut lab = Lab::new(&format!("examples-{template}"));
    let folder = lab.scratch.path(template);
    lab.project = lab
        .core
        .create_project(&folder, template, template)
        .unwrap();
    lab
}

/// Starts the default recipe of the lab with the data `data`, stopping after `stop` steps.
fn start(lab: &Lab, data: Option<&str>, stop: u64) -> Result<JobHandle, CoreError> {
    let mut recipe: Recipe = lab.recipe("recipes/default.json");
    if let Some(data) = data {
        recipe.data = data.to_owned();
    }
    let options = RunOptions {
        stop_after: Some(stop),
        ..RunOptions::default()
    };
    lab.core.start_run(&lab.project, &recipe, options)
}

/// Writes the dataset `data/own.json`: `bytes` as its training split.
fn own_data(lab: &Lab, format: DatasetFormat, bytes: &[u8]) {
    lab.write("data/own/train.txt", bytes);
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "own".to_owned(),
        title: None,
        format,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".to_owned(),
            file: "data/own/train.txt".to_owned(),
            sha256: fingerprint(bytes),
            bytes: bytes.len() as u64,
        }],
    };
    lab.write("data/own.json", &dataset.to_json().unwrap());
}

/// The code and the message with which the data `data/own.json` is refused.
fn refused(lab: &Lab) -> (String, String) {
    let project: &Project = &lab.project;
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.data = "data/own.json".to_owned();
    let error = lab.core.check(project, &recipe).unwrap_err();
    // A run is refused for the same reason as the check.
    let job = start(lab, Some("data/own.json"), 1).unwrap();
    match finish(&job).1 {
        JobEnd::Failed(failure) => assert_eq!(failure.code, error.code(), "{failure}"),
        other => panic!("{other:?} within {JOB_LIMIT:?}"),
    }
    (error.code().to_owned(), error.to_string())
}

#[test]
fn a_run_computes_the_steps_a_template_is_checked_with() {
    for id in ["tiny-mlp", "signal-classifier"] {
        let lab = lab_of(id);
        let job = start(&lab, None, 3).unwrap();
        let (events, end) = finish(&job);
        assert_eq!(end, JobEnd::Cancelled, "{id}: {events:?}");

        let template = Library::builtin().unwrap().template(id).unwrap();
        let recipe = template.recipe();
        let registry = standard_registry().unwrap();
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        let mut session = BurnEngine::new()
            .compile(&CompileRequest {
                graph: template.graph(),
                registry: &registry,
                limits: &limits,
                batch: &batch_types(),
                loss: &recipe.loss,
                optimizer: &recipe.optimizer,
                schedule: &recipe.schedule,
                total_steps: recipe.steps,
                device: recipe.device,
                seed: recipe.seed,
            })
            .unwrap();
        let data = template.sample_data("train").unwrap();
        let batches = Batches::new(&data, recipe.batch as usize, recipe.seed).unwrap();
        let expected: Vec<(u64, f64)> = (0..3)
            .map(|step| {
                let report = session.train_step(&batches.batch(step).unwrap()).unwrap();
                (step + 1, f64::from(report.loss))
            })
            .collect();
        let found: Vec<(u64, f64)> = steps(&events)
            .into_iter()
            .map(|(step, loss, _)| (step, loss))
            .collect();
        assert_eq!(found, expected, "{id}");
    }
}

#[test]
fn a_resumed_run_goes_on_with_the_numbers_of_a_run_in_one_piece() {
    let lab = lab_of("tiny-mlp");
    let whole = start(&lab, None, 4).unwrap();
    let whole = steps(&finish(&whole).0);
    assert_eq!(whole.len(), 4);
    let parts = start(&lab, None, 2).unwrap();
    let mut pieces = steps(&finish(&parts).0);
    let options = RunOptions {
        stop_after: Some(4),
        ..RunOptions::default()
    };
    let resumed = lab
        .core
        .resume_run(&lab.project, parts.run_id(), options)
        .unwrap();
    pieces.extend(steps(&finish(&resumed).0));
    assert_eq!(pieces, whole);
}

#[test]
fn an_evaluation_takes_every_example_in_batches_of_the_recipe() {
    let lab = lab_of("tiny-mlp");
    let job = start(&lab, None, 1).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let options = EvaluateOptions::split("validation");
    let report = lab
        .core
        .evaluate_run(&lab.project, job.run_id(), &options)
        .unwrap();
    let template = Library::builtin().unwrap().template("tiny-mlp").unwrap();
    let held_back = template.sample_data("validation").unwrap();
    assert_eq!(report.sequences, held_back.len() as u64);
    assert_eq!(report.sequence_length, held_back.positions() as u64);
    let batch = u64::from(template.recipe().batch);
    assert_eq!(report.batches, report.sequences.div_ceil(batch));
    assert!(report.loss.is_finite() && report.loss > 0.0);
    assert!(report.accuracy().is_some());
    assert!(!report.trained_on);
    let again = lab
        .core
        .evaluate_run(&lab.project, job.run_id(), &options)
        .unwrap();
    assert_eq!(again.loss.to_bits(), report.loss.to_bits());
}

#[test]
fn a_check_reports_the_size_and_the_length_of_the_examples() {
    let lab = lab_of("moe-experts");
    let recipe = lab.recipe("recipes/default.json");
    let report = lab.core.check(&lab.project, &recipe).unwrap();
    let file = lab.project.folder.join("data/train.jsonl");
    assert_eq!(report.data_bytes, Some(fs::metadata(file).unwrap().len()));
    assert_eq!(report.sequence_length, Some(3));
}

#[test]
fn data_the_model_cannot_read_is_refused_with_its_reason() {
    // tiny-mlp knows 29 tokens and reads 16 at once.
    let lab = lab_of("tiny-mlp");
    let mut beyond = "{\"ids\":[1,2],\"target\":[2,3]}\n".repeat(20);
    beyond.push_str("{\"ids\":[1,29],\"target\":[2,3]}\n");
    own_data(&lab, DatasetFormat::JsonLines, beyond.as_bytes());
    let (code, message) = refused(&lab);
    assert_eq!(code, "EL-WORKER-004");
    assert!(message.contains("line 21 holds the id 29"), "{message}");
    assert!(message.contains("data/own/train.txt"), "{message}");

    own_data(&lab, DatasetFormat::JsonLines, b"{\"text\":\"a story\"}\n");
    let (code, message) = refused(&lab);
    assert_eq!(code, "EL-WORKER-004");
    assert!(message.contains("line 1"), "{message}");

    let ids = vec!["1"; 17].join(",");
    let long = format!("{{\"ids\":[{ids}],\"target\":[{ids}]}}\n");
    own_data(&lab, DatasetFormat::JsonLines, long.as_bytes());
    let (code, message) = refused(&lab);
    assert_eq!(code, "EL-WORKER-004");
    assert!(message.contains("17 positions"), "{message}");

    // Plain text needs a model that knows every byte.
    own_data(
        &lab,
        DatasetFormat::Text,
        &b"any text of your own ".repeat(20),
    );
    let (code, message) = refused(&lab);
    assert_eq!(code, "EL-WORKER-006");
    assert!(message.contains("byte by byte"), "{message}");
}

#[test]
fn the_byte_model_trains_on_any_text() {
    let lab = Lab::new("examples-own-text");
    let text = "Grüße, 你好 and 👋: every text is a row of bytes. ".repeat(8);
    own_data(&lab, DatasetFormat::Text, text.as_bytes());
    let job = start(&lab, Some("data/own.json"), 3).unwrap();
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    assert!(steps(&events).iter().all(|(_, loss, _)| loss.is_finite()));
}
