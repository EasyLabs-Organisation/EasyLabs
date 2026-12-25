//! Evaluating a run with the real worker through the core: the loss of a checkpoint on a
//! split of a dataset, equal to what training reported for the same data, the same bits each
//! time, and a run folder that stays as it was.

mod common;

use common::{KeptRun, Lab, config, finish, kept_run, steps};
use easylabs_api::{BlockSpec, Generator, InputSource, ParamKind, Source};
use easylabs_core::{
    Core, CoreError, EvaluateOptions, EvaluationProgress, EvaluationReport, JobEnd, JobHandle,
    JobMessage, TryOutOptions, TryOutOutput,
};
use easylabs_engine::standard_registry;
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Graph, JsonFile, Recipe, SCHEMA_VERSION,
    fingerprint, fingerprint_json,
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// Text the template's model never saw in training.
const HELD_OUT: &str = "\
A dog and a cat sat on a log by the pond. The bird saw the fish, and the fish swam on. \
When the run goes on, it starts from its checkpoint and computes the same numbers again. \
Look at the loss of data the model has not seen: it tells how well the model learned, \
not how well it remembers. The cat ran to the mat, and the dog ran after the cat.\n";

/// Writes the dataset manifest `manifest` with the splits `splits` (name, file, text).
fn write_dataset(lab: &Lab, manifest: &str, splits: &[(&str, &str, &[u8])]) {
    let mut listed = Vec::new();
    for (name, file, bytes) in splits {
        lab.write(file, bytes);
        listed.push(DatasetSplit {
            name: (*name).to_owned(),
            file: (*file).to_owned(),
            sha256: fingerprint(bytes),
            bytes: bytes.len() as u64,
        });
    }
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "held".to_owned(),
        title: None,
        format: DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: listed,
    };
    lab.write(manifest, &dataset.to_json().unwrap());
}

/// A lab with a finished run of the template recipe (30 steps, checkpoints after 10, 20 and
/// 30), the same in every lab, and a dataset `data/held.json` with a validation split.
fn trained_lab(name: &str) -> (Lab, String) {
    static RUN: OnceLock<KeptRun> = OnceLock::new();
    let lab = Lab::new(name);
    let run = kept_run(&RUN, &lab, &lab.recipe("recipes/default.json"));
    write_dataset(
        &lab,
        "data/held.json",
        &[(
            "validation",
            "data/held/validation.txt",
            HELD_OUT.as_bytes(),
        )],
    );
    (lab, run)
}

fn held(split: &str) -> EvaluateOptions {
    EvaluateOptions {
        step: None,
        dataset: Some("data/held.json".to_owned()),
        split: split.to_owned(),
    }
}

/// The part of the run's own dataset held back from training.
fn held_back() -> EvaluateOptions {
    EvaluateOptions::split("validation")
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

fn evaluate(
    lab: &Lab,
    run: &str,
    options: &EvaluateOptions,
) -> Result<EvaluationReport, CoreError> {
    lab.core.evaluate_run(&lab.project, run, options)
}

/// The training text of the template, as the run read it.
fn training_text(lab: &Lab) -> Vec<u8> {
    fs::read(lab.project.folder.join("data/tiny/train.txt")).unwrap()
}

/// The sequences of the batch training computed after `steps_done` steps of a run with the
/// seed `seed`, `rows` sequences of `length` bytes, each with the byte after it: drawn as the
/// worker draws them.
fn training_batch(text: &[u8], seed: u64, steps_done: u64, rows: usize, length: usize) -> Vec<u8> {
    let offsets = (text.len() - length) as u64;
    let mut generator = Generator::for_name(seed, &format!("data/{steps_done}"));
    let mut pieces = Vec::new();
    for _ in 0..rows {
        let offset = (generator.next_u64() % offsets) as usize;
        pieces.extend_from_slice(&text[offset..=offset + length]);
    }
    pieces
}

#[test]
fn an_evaluation_gives_the_loss_training_reported_for_the_same_state_and_data() {
    let (lab, run) = trained_lab("eval-training");
    let text = training_text(&lab);
    // The batches of steps 11 and 21, written as splits: training computed their loss with
    // the state of the checkpoints after steps 10 and 20.
    let eleven = training_batch(&text, 7, 10, 8, 16);
    let twenty_one = training_batch(&text, 7, 20, 8, 16);
    write_dataset(
        &lab,
        "data/replay.json",
        &[
            ("step11", "data/replay/step11.txt", &eleven),
            ("step21", "data/replay/step21.txt", &twenty_one),
        ],
    );
    let logged = steps(&lab.log(&run).events);
    for (checkpoint, split, step) in [(10, "step11", 11), (20, "step21", 21)] {
        let report = evaluate(
            &lab,
            &run,
            &EvaluateOptions {
                step: Some(checkpoint),
                dataset: Some("data/replay.json".to_owned()),
                split: split.to_owned(),
            },
        )
        .unwrap();
        assert_eq!(report.step, checkpoint);
        assert_eq!((report.sequences, report.batches), (8, 1));
        assert_eq!(report.positions, 8 * 16);
        let trained = logged[step - 1];
        assert_eq!(trained.0, step as u64);
        // Training reports the loss of a step as a 32-bit number widened to 64 bits; a
        // single batch is the mean of itself.
        assert_eq!(
            report.loss.to_bits(),
            trained.1.to_bits(),
            "step {step}: evaluated {}, trained {}",
            report.loss,
            trained.1
        );
        assert!(!report.trained_on);
    }
}

#[test]
fn the_same_state_and_data_give_the_same_bits_and_the_run_folder_stays_as_it_was() {
    let (lab, run) = trained_lab("eval-same");
    let before = files(&lab.run_path(&run));
    let first = evaluate(&lab, &run, &held("validation")).unwrap();
    let second = evaluate(&lab, &run, &held("validation")).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.loss.to_bits(), second.loss.to_bits());
    assert_eq!(files(&lab.run_path(&run)), before);
    // The last checkpoint, after step 30, on all pieces of 17 bytes of the text, in batches
    // of 8 and a smaller last one.
    assert_eq!(first.step, 30);
    assert_eq!(first.sequence_length, 16);
    assert_eq!(first.sequences, (HELD_OUT.len() / 17) as u64);
    assert_ne!(first.sequences % 8, 0);
    assert_eq!(first.batches, first.sequences.div_ceil(8));
    assert_eq!(first.positions, first.sequences * 16);
    assert_eq!(first.split, "validation");
    assert_eq!(first.split_sha256, fingerprint(HELD_OUT.as_bytes()));
    assert_eq!(first.dataset_file, "data/held.json");
    assert!(first.loss.is_finite() && first.loss > 0.0);
    let accuracy = first.accuracy().unwrap();
    assert!((0.0..=1.0).contains(&accuracy));
    assert!(!first.trained_on);
    // An earlier checkpoint is another state, with another loss.
    let early = evaluate(
        &lab,
        &run,
        &EvaluateOptions {
            step: Some(10),
            ..held("validation")
        },
    )
    .unwrap();
    assert_eq!(early.step, 10);
    assert_ne!(early.loss.to_bits(), first.loss.to_bits());
    assert_eq!(files(&lab.run_path(&run)), before);
}

/// An evaluation is no short order: the time for the answer to one does not end it, however
/// little that is, and the worker says how far it is.
#[test]
fn an_evaluation_reports_its_progress_and_is_not_held_to_the_time_of_a_short_order() {
    let (lab, run) = trained_lab("eval-progress");
    let long = HELD_OUT.repeat(40);
    write_dataset(
        &lab,
        "data/long.json",
        &[("validation", "data/long/v.txt", long.as_bytes())],
    );
    let options = EvaluateOptions {
        dataset: Some("data/long.json".to_owned()),
        ..EvaluateOptions::split("validation")
    };
    let mut hasty = config(&lab.scratch.path("settings"), 16_384);
    hasty.times.answer = Duration::ZERO;
    let core = Core::new(hasty);
    let mut reports = Vec::new();
    let report = core
        .evaluate_run_cancellable(
            &lab.project,
            &run,
            &options,
            &mut |progress| reports.push(progress),
            &|| false,
        )
        .unwrap();
    let at = |done_batches| EvaluationProgress {
        done_batches,
        total_batches: report.batches,
    };
    assert_eq!(report.batches, (long.len() / 17).div_ceil(8) as u64);
    assert_eq!(reports.first(), Some(&at(0)));
    assert_eq!(reports.last(), Some(&at(report.batches)));
    assert!(
        reports
            .windows(2)
            .all(|pair| pair[0].done_batches < pair[1].done_batches),
        "{reports:?}"
    );
    // Following the progress changes nothing of the result.
    assert_eq!(report, evaluate(&lab, &run, &options).unwrap());
}

#[test]
fn a_cancelled_evaluation_ends_at_once_and_leaves_the_run_as_it_was() {
    let (lab, run) = trained_lab("eval-cancelled");
    let before = files(&lab.run_path(&run));
    let cancelled = Cell::new(None);
    let error = lab
        .core
        .evaluate_run_cancellable(
            &lab.project,
            &run,
            &held("validation"),
            &mut |_| cancelled.set(Some(Instant::now())),
            &|| cancelled.get().is_some(),
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-011", "{error}");
    let since = cancelled.get().unwrap().elapsed();
    assert!(since < Duration::from_secs(20), "{since:?}");
    assert_eq!(files(&lab.run_path(&run)), before);
}

/// What decides how the block of `spec` computes, as the identity of a request states it.
fn block_identity(spec: &BlockSpec) -> Value {
    assert_eq!(
        spec.source,
        Source::Native,
        "the template uses built-in blocks"
    );
    let params: Vec<Value> = spec
        .params
        .iter()
        .map(|param| {
            let kind = match param.kind {
                ParamKind::Int => "int",
                ParamKind::Float => "float",
                ParamKind::Bool => "bool",
                ParamKind::Text => "text",
            };
            json!({ "name": param.name, "kind": kind, "default": param.default })
        })
        .collect();
    let inputs: Vec<Value> = spec
        .inputs
        .iter()
        .map(|input| json!({ "name": input.name, "batch": input.source == InputSource::Batch }))
        .collect();
    let outputs: Vec<&str> = spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    json!({
        "kind": spec.kind.to_string(),
        "params": params,
        "inputs": inputs,
        "outputs": outputs,
        "source": { "native": null },
        "origin": spec.origin,
    })
}

/// The identity a checkpoint of `recipe` on `graph` carries when the built-in blocks of
/// `revision` wrote it, with sequences of `length` tokens.
fn identity(recipe: &Recipe, graph: &Graph, length: usize, revision: u32) -> String {
    let registry = standard_registry().unwrap();
    let uses = [&recipe.loss.id, &recipe.optimizer.id, &recipe.schedule.id];
    let blocks: BTreeMap<String, Value> = graph
        .nodes
        .iter()
        .map(|node| &node.block)
        .chain(uses)
        .map(|id| {
            let block = registry.get(id).unwrap();
            (id.to_string(), block_identity(&block.spec))
        })
        .collect();
    let tokens = easylabs_ir::TensorType {
        dtype: easylabs_ir::DType::I64,
        shape: vec![
            easylabs_ir::Dim::Fixed(recipe.batch as usize),
            easylabs_ir::Dim::Fixed(length),
        ],
    };
    let batch = BTreeMap::from([("ids", &tokens), (easylabs_api::TARGET, &tokens)]);
    fingerprint_json(&json!({
        "graph": graph.fingerprint().unwrap(),
        "batch": batch,
        "loss": recipe.loss,
        "optimizer": recipe.optimizer,
        "schedule": recipe.schedule,
        "seed": recipe.seed,
        "blocks": blocks,
        "standard_blocks": revision,
    }))
}

/// `bytes` with every `old` in it replaced by `new`, which is as long.
fn replaced(bytes: &[u8], old: &str, new: &str) -> Vec<u8> {
    assert_eq!(old.len(), new.len());
    let mut changed = bytes.to_vec();
    let places: Vec<usize> = bytes
        .windows(old.len())
        .enumerate()
        .filter(|(_, window)| *window == old.as_bytes())
        .map(|(place, _)| place)
        .collect();
    assert!(!places.is_empty(), "{old} is not there");
    for place in places {
        changed[place..place + new.len()].copy_from_slice(new.as_bytes());
    }
    changed
}

/// A number computed with other built-in blocks than those that trained the model is not that
/// of the model, and nobody would see it in a comparison: a checkpoint of an earlier revision
/// of them is refused with the same code when it is evaluated and when its run goes on. Tried
/// out it answers, and says so first.
#[test]
fn a_checkpoint_of_an_earlier_revision_of_the_built_in_blocks_is_only_tried_out() {
    let lab = Lab::new("eval-revision");
    let recipe = lab.recipe("recipes/default.json");
    let stopped = lab.start(&recipe, Some(10));
    assert_eq!(finish(&stopped).1, JobEnd::Cancelled);
    let run = stopped.run_id().to_owned();
    assert_eq!(evaluate(&lab, &run, &held_back()).unwrap().step, 10);

    // The same checkpoint, as the revision before would have written it, and a log that
    // records that file.
    let graph = fs::read(lab.run_path(&run).join("graph.json")).unwrap();
    let graph = Graph::from_json(&graph).unwrap();
    let (_, file, recorded) = common::last_checkpoint(&lab.log(&run).events);
    let checkpoint = lab.run_path(&run).join(&file);
    let bytes = fs::read(&checkpoint).unwrap();
    let carries = |identity: &str| {
        let mut windows = bytes.windows(identity.len());
        windows.any(|window| window == identity.as_bytes())
    };
    let revision = (2..100)
        .find(|revision| carries(&identity(&recipe, &graph, 16, *revision)))
        .expect("the checkpoint carries the identity of its request");
    let older = replaced(
        &bytes,
        &identity(&recipe, &graph, 16, revision),
        &identity(&recipe, &graph, 16, revision - 1),
    );
    fs::write(&checkpoint, &older).unwrap();
    let log = lab.run_path(&run).join("events.jsonl");
    let events = replaced(&fs::read(&log).unwrap(), &recorded, &fingerprint(&older));
    fs::write(&log, events).unwrap();

    let refused = evaluate(&lab, &run, &held_back()).unwrap_err();
    assert_eq!(refused.code(), "EL-ENGINE-029", "{refused}");
    let failed = |job: &JobHandle| match finish(job).1 {
        JobEnd::Failed(failure) => {
            assert_eq!(failure.code, "EL-ENGINE-029", "{}", failure.message);
            failure.message
        }
        other => panic!("the checkpoint was used: {other:?}"),
    };
    let asked = lab
        .core
        .try_out(&lab.project, &run, &TryOutOptions::input("a"))
        .unwrap();
    let mut pieces = Vec::new();
    let end = asked.wait_with(&mut |message| {
        if let JobMessage::Output(piece) = message {
            pieces.push(piece.clone());
        }
    });
    assert_eq!(end, JobEnd::Finished, "{pieces:?}");
    let note = TryOutOutput::EarlierBlocks {
        written: revision - 1,
        current: revision,
    };
    assert_eq!(pieces.first(), Some(&note), "{pieces:?}");
    let resumed = failed(&lab.resume(&run));
    for message in [refused.to_string(), resumed] {
        assert!(message.contains("(EL-ENGINE-029)"), "{message}");
        assert!(
            message.contains(&format!("revision {}", revision - 1)),
            "{message}"
        );
    }
}

#[test]
fn an_evaluation_on_the_data_the_run_trained_on_says_so() {
    let (lab, run) = trained_lab("eval-trained-on");
    let own = evaluate(&lab, &run, &EvaluateOptions::split("train")).unwrap();
    assert!(own.trained_on);
    assert_eq!(own.dataset_file, format!("runs/{run}/dataset.json"));
    // The same text under another name and manifest is still the training text.
    write_dataset(
        &lab,
        "data/again.json",
        &[("validation", "data/again/text.txt", &training_text(&lab))],
    );
    let again = evaluate(
        &lab,
        &run,
        &EvaluateOptions {
            step: None,
            dataset: Some("data/again.json".to_owned()),
            split: "validation".to_owned(),
        },
    )
    .unwrap();
    assert!(again.trained_on);
    assert_eq!(again.loss.to_bits(), own.loss.to_bits());
}

#[test]
fn an_evaluation_without_a_proven_state_or_usable_data_is_refused() {
    let (lab, run) = trained_lab("eval-refused");
    let code =
        |options: &EvaluateOptions| evaluate(&lab, &run, options).unwrap_err().code().to_owned();
    assert_eq!(code(&held("test")), "EL-CORE-121");
    assert_eq!(
        code(&EvaluateOptions {
            step: Some(15),
            ..held("validation")
        }),
        "EL-CORE-122"
    );
    // Seven sequences of 17 bytes and 16 bytes more, but no batch of 8: one smaller batch.
    write_dataset(
        &lab,
        "data/small.json",
        &[("validation", "data/small/v.txt", &[b'a'; 135])],
    );
    let small = EvaluateOptions {
        step: None,
        dataset: Some("data/small.json".to_owned()),
        split: "validation".to_owned(),
    };
    let short = evaluate(&lab, &run, &small).unwrap();
    assert_eq!((short.batches, short.sequences), (1, 7));
    assert_eq!(short.positions, 7 * 16);
    // Not even one sequence.
    write_dataset(
        &lab,
        "data/small.json",
        &[("validation", "data/small/v.txt", &[b'a'; 16])],
    );
    assert_eq!(code(&small), "EL-WORKER-012");
    // Exactly one batch.
    write_dataset(
        &lab,
        "data/small.json",
        &[("validation", "data/small/v.txt", &[b'a'; 136])],
    );
    let whole = evaluate(&lab, &run, &small).unwrap();
    assert_eq!((whole.batches, whole.sequences), (1, 8));
    // A split file that is not the file of its manifest.
    lab.write("data/held/validation.txt", b"another text altogether, long enough to be cut into many sequences of the model, and more of it, and more again, and still more text to make it long enough");
    let changed = evaluate(&lab, &run, &held("validation")).unwrap_err();
    assert!(changed.code().starts_with("EL-IR-"), "{changed}");
    // A checkpoint that is not the file the log records.
    let log = lab.log(&run);
    let (_, file, _) = common::last_checkpoint(&log.events);
    let checkpoint = lab.run_path(&run).join(&file);
    let mut bytes = fs::read(&checkpoint).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    fs::write(&checkpoint, &bytes).unwrap();
    let damaged = evaluate(&lab, &run, &EvaluateOptions::split("train")).unwrap_err();
    assert!(
        damaged.code().starts_with("EL-IR-") || damaged.code().starts_with("EL-CORE-"),
        "{damaged}"
    );
    // A run that never wrote a checkpoint.
    let stopped = lab.start(&lab.recipe("recipes/default.json"), Some(0));
    assert_eq!(finish(&stopped).1, JobEnd::Cancelled);
    let none = evaluate(&lab, stopped.run_id(), &EvaluateOptions::split("train")).unwrap_err();
    assert_eq!(none.code(), "EL-CORE-122");
}
