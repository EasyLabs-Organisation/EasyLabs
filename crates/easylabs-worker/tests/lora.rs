//! Runs that train a low-rank adapter (LoRA) on the model of another run, computed by the
//! real worker through the core: the model under the adapter stays bit for bit, a run that
//! stops goes on as if it had not, and what was trained is what an evaluation, a try-out and
//! an export compute with.

mod common;

use common::{
    KeptRun, Lab, checkpoint_of, config, finish, finished, from_run, kept_run, pieces, plain_steps,
    steps, weights,
};
use easylabs_api::{
    Batch, CompileRequest, Engine, HostTensor, HostValues, Session, WeightBinding, WeightLayout,
    WeightPlan, WeightSource,
};
use easylabs_caps::is_kept_awake;
use easylabs_core::{
    Core, EvaluateOptions, ExportOptions, JobEnd, RunOptions, RunState, TryOutOptions,
    TryOutOutput, protocol::AdapterMatrix,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    Event, Graph, Hardware, LoraSpec, LoraTarget, Recipe, RunFileKind, RunFileRecord,
    SafetyProfile, fingerprint, verify_file,
};
use easylabs_std::batch_types;
use easylabs_weights::{ADAPTER_FILE, ExportedModel, WeightFile, WeightLimits, WeightsReader};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

/// A lab with a run of the transformer template and a recipe that trains an adapter on it:
/// rank 2 on the queries and the values of the attention, six steps, a checkpoint every
/// three. The optimizer is the one of the template, which keeps state between the steps. The
/// run of the template is the same in every lab.
fn adapting(name: &str) -> (Lab, Recipe, String) {
    static RUN: OnceLock<KeptRun> = OnceLock::new();
    let lab = Lab::from_template(name, "tiny-transformer");
    let template = lab.recipe("recipes/default.json");
    let mut recipe = Recipe {
        optimizer: template.optimizer.clone(),
        ..plain_steps(&template, 0.01)
    };
    recipe.steps = 6;
    recipe.checkpoint_every = 3;
    let first = kept_run(&RUN, &lab, &recipe);
    let mut recipe = from_run(&recipe, &first, None);
    recipe.seed += 1;
    recipe.adapter = Some(LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: ["attn*/query", "attn*/value"]
            .map(|tensor| LoraTarget {
                tensor: tensor.to_owned(),
                block: None,
            })
            .into(),
    });
    (lab, recipe, first)
}

/// The tensors of the model in the weight file `path`, and those of an adapter.
fn parts(path: &Path) -> (BTreeMap<String, Vec<u32>>, BTreeMap<String, Vec<u32>>) {
    weights(path)
        .into_iter()
        .partition(|(name, _)| !name.starts_with("lora:"))
}

/// The file of the trained adapter the log of `run` records, and its bytes.
fn adapter_of(lab: &Lab, run: &str) -> (RunFileRecord, Vec<u8>) {
    let detail = lab.core.run_detail(&lab.project, run).unwrap();
    let record = detail.log.adapter.unwrap();
    let bytes = fs::read(lab.run_path(run).join(&record.file)).unwrap();
    (record, bytes)
}

/// A session for the graph of `recipe` that takes inputs of any length.
fn session(lab: &Lab, recipe: &Recipe) -> Box<dyn Session> {
    let graph = fs::read(lab.project.folder.join(&recipe.graph)).unwrap();
    BurnEngine::new()
        .compile(&CompileRequest {
            graph: &Graph::from_json(&graph).unwrap(),
            registry: &standard_registry().unwrap(),
            limits: &SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
            batch: &batch_types(),
            loss: &recipe.loss,
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed: recipe.seed,
        })
        .unwrap()
}

/// The bits of everything `session` gives for one short input.
fn answer(session: &mut dyn Session) -> Vec<u32> {
    let ids = HostTensor::i64(vec![1, 5], vec![3, 1, 4, 1, 5]).unwrap();
    let report = session
        .eval(&Batch::from([("ids".to_owned(), ids)]))
        .unwrap();
    let HostValues::F32(values) = report.outputs[0].values() else {
        panic!("the model gives numbers");
    };
    values.iter().map(|value| value.to_bits()).collect()
}

/// A session with the model of the checkpoint `model` and the adapter in the file `adapter`.
fn adapted(lab: &Lab, recipe: &Recipe, model: &Path, adapter: &Path) -> Box<dyn Session> {
    let mut session = session(lab, recipe);
    let reader = WeightsReader::open(model, &WeightLimits::unbounded()).unwrap();
    let mut source = WeightFile::new(reader, |name| !name.starts_with("state:")).unwrap();
    let plan = WeightPlan {
        bindings: source
            .names()
            .iter()
            .map(|name| WeightBinding::new(name, name, WeightLayout::Model))
            .collect(),
        keep_initial: Vec::new(),
    };
    session.load_weights(&mut source, &plan).unwrap();
    let sha256 = fingerprint(&fs::read(adapter).unwrap());
    let file = verify_file(adapter, &sha256, None, u64::MAX).unwrap();
    session
        .load_adapter(file, recipe.adapter.as_ref().unwrap())
        .unwrap();
    session
}

#[test]
fn an_adapter_trains_and_the_model_under_it_stays_bit_for_bit() {
    let (lab, recipe, first) = adapting("lora-train");
    let plain = Recipe {
        adapter: None,
        ..recipe.clone()
    };
    let whole = lab.core.check(&lab.project, &plain).unwrap();
    assert_eq!(whole.frozen_parameter_count, Some(0));
    assert!(whole.adapter_matrices.is_empty(), "{whole:?}");
    // The template has a width of 32: two matrices of 32 by 32, each with 2 * (32 + 32).
    let report = lab.core.check(&lab.project, &recipe).unwrap();
    let matrix = |name: &str| AdapterMatrix {
        parameter: name.to_owned(),
        rows: 32,
        cols: 32,
    };
    assert_eq!(
        report.adapter_matrices,
        [matrix("attn/query"), matrix("attn/value")]
    );
    assert_eq!(report.parameter_count, 256);
    assert_eq!(report.frozen_parameter_count, Some(whole.parameter_count));
    // Every node holds what it holds without the adapter: together, the numbers that stay.
    assert_eq!(report.nodes, whole.nodes);
    let held: u64 = report.nodes.iter().map(|node| node.parameter_count).sum();
    assert_eq!(report.frozen_parameter_count, Some(held));

    let (run, events) = finished(&lab, &recipe);
    assert_eq!(steps(&events).len(), 6);
    assert_eq!(
        events[1],
        Event::Parameters {
            step: 0,
            trainable: 256,
            frozen: whole.parameter_count,
        }
    );
    let (under, _) = parts(&checkpoint_of(&lab, &first));
    let (model, adapter) = parts(&checkpoint_of(&lab, &run));
    assert_eq!(model, under);
    let names: Vec<&str> = adapter.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "lora:attn/query:a",
            "lora:attn/query:b",
            "lora:attn/value:a",
            "lora:attn/value:b",
        ]
    );
    // `B` starts as zeros, so a number in it was trained.
    assert!(
        adapter["lora:attn/value:b"]
            .iter()
            .any(|bits| f32::from_bits(*bits) != 0.0)
    );

    // The adapter alone is recorded after the last checkpoint and before the finish.
    let (record, bytes) = adapter_of(&lab, &run);
    let expected = Event::File {
        step: 6,
        kind: RunFileKind::Adapter,
        file: "files/part1/adapter.safetensors".to_owned(),
        sha256: fingerprint(&bytes),
        bytes: bytes.len() as u64,
    };
    assert_eq!(events[events.len() - 2], expected, "{record:?}");
    let path = lab.run_path(&run).join(&record.file);
    let (none, alone) = parts(&path);
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(alone, adapter);
    // It goes onto the model of the first run, and says nothing about this machine.
    let session = adapted(&lab, &recipe, &checkpoint_of(&lab, &first), &path);
    let again = lab.scratch.path("again.safetensors");
    session.save_adapter(&again).unwrap();
    assert_eq!(fs::read(again).unwrap(), bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let folder = lab.scratch.root.file_name().unwrap().to_string_lossy();
    assert!(!text.contains(&*folder) && !text.contains(&run), "{folder}");
    // A run cannot start from it yet: the model it trained is in two parts.
    let next = lab
        .core
        .start_run(
            &lab.project,
            &from_run(&plain, &run, None),
            RunOptions::default(),
        )
        .map(|_| ());
    assert_eq!(next.unwrap_err().code(), "EL-CORE-133");
}

#[test]
fn a_stopped_run_with_an_adapter_continues_bit_for_bit() {
    let (lab, recipe, first) = adapting("lora-resume");
    let (whole, events) = finished(&lab, &recipe);
    let wanted = steps(&events);
    let trained = weights(&checkpoint_of(&lab, &whole));
    let (_, file) = adapter_of(&lab, &whole);
    let stopped = |after: u64| {
        let job = lab.start(&recipe, Some(after));
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        job.run_id().to_owned()
    };
    let goes_on = |run: &str, from: usize| {
        let (events, end) = finish(&lab.resume(run));
        assert_eq!(end, JobEnd::Finished, "{events:?}");
        assert_eq!(steps(&events), wanted[from..]);
        assert_eq!(weights(&checkpoint_of(&lab, run)), trained);
        assert_eq!(adapter_of(&lab, run).1, file);
    };
    // Before its first step it begins once more: the model of the first run, a new adapter.
    goes_on(&stopped(0), 0);
    let (early, late) = (stopped(3), stopped(5));
    goes_on(&early, 3);
    // Its checkpoint holds the model under the adapter: the first run may be gone.
    fs::remove_dir_all(lab.run_path(&first)).unwrap();
    goes_on(&late, 5);
}

#[test]
fn an_adapter_that_learned_nothing_computes_as_the_model_under_it() {
    let (lab, mut recipe, first) = adapting("lora-still");
    // Steps of the size 0 leave `B` at zero.
    recipe = plain_steps(&recipe, 0.0);
    recipe.steps = 2;
    let (run, _) = finished(&lab, &recipe);
    assert_eq!(loss(&lab, &run), loss(&lab, &first));
    assert_eq!(tried(&lab, &run), tried(&lab, &first));
}

/// The bits of the loss of `run` on data it was not trained on.
fn loss(lab: &Lab, run: &str) -> u64 {
    lab.core
        .evaluate_run(&lab.project, run, &EvaluateOptions::split("validation"))
        .unwrap()
        .loss
        .to_bits()
}

/// What `run` answers to an example of its dataset.
fn tried(lab: &Lab, run: &str) -> Vec<TryOutOutput> {
    let model = lab.core.try_out_model(&lab.project, run).unwrap();
    let input = model.examples[0].input.clone();
    let job = lab
        .core
        .try_out(&lab.project, run, &TryOutOptions::input(&input))
        .unwrap();
    pieces(&job)
}

#[test]
fn what_an_adapter_learned_is_evaluated_tried_out_and_exported() {
    let (lab, mut recipe, first) = adapting("lora-used");
    // Large steps, so that the adapter shows in every answer.
    recipe = Recipe {
        optimizer: recipe.optimizer.clone(),
        ..plain_steps(&recipe, 0.1)
    };
    let (run, _) = finished(&lab, &recipe);
    assert_ne!(loss(&lab, &run), loss(&lab, &first));
    let answered = tried(&lab, &run);
    assert_ne!(answered, tried(&lab, &first));
    // This version wrote the checkpoint, so nothing is said about its blocks.
    assert!(
        !answered.iter().any(|piece| matches!(
            piece,
            TryOutOutput::UnknownBlocks { .. } | TryOutOutput::EarlierBlocks { .. }
        )),
        "{answered:?}"
    );

    let (record, last) = adapter_of(&lab, &run);
    let under = checkpoint_of(&lab, &first);
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let mut adapters = Vec::new();
    for step in [3, 6] {
        let target = lab.scratch.path(&format!("export-{step}"));
        let options = ExportOptions {
            step: Some(step),
            ..ExportOptions::default()
        };
        // Asked to stop, it writes nothing.
        let stopped = lab.core.export_run_cancellable(
            &lab.project,
            &run,
            &target,
            &options,
            &mut |_| {},
            &|| true,
        );
        assert!(stopped.is_err());
        assert!(!target.exists());
        let mut told = Vec::new();
        let mut kept_awake = Vec::new();
        let report = lab
            .core
            .export_run_cancellable(
                &lab.project,
                &run,
                &target,
                &options,
                &mut |progress| {
                    told.push((progress.done, progress.total));
                    kept_awake.push(is_kept_awake());
                },
                &|| false,
            )
            .unwrap();
        assert_eq!(told, [(0, 4), (1, 4), (2, 4), (3, 4), (4, 4)]);
        // The computer does not go to sleep over it, where EasyLabs can ask for that.
        assert_eq!(kept_awake, [cfg!(windows); 5]);
        assert!(!is_kept_awake(), "after the export");
        let facts = report.description.adapter.unwrap();
        assert_eq!((facts.rank, facts.parameter_count), (2, 256));
        let adapter = target.join(ADAPTER_FILE);
        // The exported model alone computes what the model and the adapter compute together.
        let mut expected = adapted(&lab, &recipe, &under, &adapter);
        let mut model = ExportedModel::open(&target, &limits).unwrap();
        let mut merged = session(&lab, &recipe);
        let plan = model.plan();
        merged.load_weights(&mut model, &plan).unwrap();
        assert_eq!(answer(merged.as_mut()), answer(expected.as_mut()));
        adapters.push(fs::read(adapter).unwrap());
    }
    assert_ne!(adapters[0], adapters[1]);
    assert_eq!(adapters[1], last);
    // The model is computed inside the run folder: not in a project open for reading only.
    let other = Core::new(config(&lab.scratch.path("other-settings"), 16_384));
    let project = other.open_project(&lab.project.folder).unwrap();
    let target = lab.scratch.path("export-foreign");
    let error = other
        .export_run(&project, &run, &target, &ExportOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    assert!(!target.exists());
    // The run is as it was.
    assert!(!lab.run_path(&run).join("staging").exists());
    let detail = lab.core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    assert_eq!(detail.log.adapter, Some(record));
}

#[test]
fn an_adapter_that_cannot_be_trained_is_refused_before_a_run_is_made() {
    let (lab, recipe, _) = adapting("lora-refused");
    let runs = || lab.core.runs(&lab.project).unwrap().len();
    let before = runs();
    let with = |change: &dyn Fn(&mut LoraSpec)| {
        let mut changed = recipe.clone();
        change(changed.adapter.as_mut().unwrap());
        changed
    };
    let without_start = Recipe {
        start: None,
        ..recipe.clone()
    };
    for (refused, code) in [
        (without_start, "EL-IR-"),
        (with(&|adapter| adapter.rank = 17), "EL-CORE-149"),
    ] {
        let checked = lab.core.check(&lab.project, &refused).unwrap_err();
        assert!(checked.code().starts_with(code), "{checked}");
        let options = RunOptions::default();
        let started = lab.core.start_run(&lab.project, &refused, options);
        assert_eq!(started.map(|_| ()).unwrap_err().code(), checked.code());
    }
    // Whether the adapter fits the model is for the engine to say.
    let nowhere = with(&|adapter| adapter.targets[0].tensor = "nowhere/*".to_owned());
    let checked = lab.core.check(&lab.project, &nowhere).unwrap_err();
    assert_eq!(checked.code(), "EL-ENGINE-405", "{checked}");
    let job = lab.start(&nowhere, None);
    let (events, end) = finish(&job);
    assert!(events.is_empty(), "{events:?}");
    let JobEnd::Failed(failure) = end else {
        panic!("{end:?}");
    };
    assert_eq!(failure.code, checked.code(), "{failure}");
    assert_eq!(runs(), before);
}
