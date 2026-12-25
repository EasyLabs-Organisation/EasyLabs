//! Exporting the model of a run of the real worker, and reading it back: the model that
//! comes back computes the same bits as the one the run trained.

mod common;

use common::{Lab, Scratch, finish, words_of};
use easylabs_api::{
    Batch, CompileRequest, Engine, EvalReport, HostTensor, HostValues, PortTypes, Session, TARGET,
    WeightSource,
};
use easylabs_core::{Core, CoreError, ExportOptions, ExportReport, JobEnd, JobMessage, Project};
use easylabs_engine::{BurnEngine, LlamaShape, standard_registry};
use easylabs_ir::{
    DType, Dim, Event, Graph, Hardware, JsonFile, Recipe, RunManifest, SafetyProfile, TensorType,
    verify_file,
};
use easylabs_weights::{
    CONFIG_FILE, DESCRIPTION_FILE, ExportedModel, LlamaFacts, Naming, WEIGHTS_FILE, recognise_llama,
};
use easylabs_weights::{WeightLimits, WeightsReader};
use std::{collections::BTreeMap, fs, path::Path, time::Duration};

/// The field of a batch the token input reads.
const IDS: &str = "ids";

/// The type of a batch field of token ids.
fn tokens(rows: usize, length: usize) -> TensorType {
    TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Fixed(rows), Dim::Fixed(length)],
    }
}

/// The whole number the parameter `name` of the first node of the block `block` gives.
fn number_of(graph: &Graph, block: &str, name: &str) -> Option<i64> {
    let node = graph
        .nodes
        .iter()
        .find(|node| node.block.as_str() == block)?;
    node.params.get(name)?.as_int()
}

/// The context of the token input of `graph`.
fn context_of(graph: &Graph) -> usize {
    number_of(graph, "std.input_ids", "context").unwrap() as usize
}

/// A session for `graph` prepared as the worker prepares one for `recipe`, with `seed`.
fn compile(graph: &Graph, recipe: &Recipe, seed: u64) -> Box<dyn Session> {
    let engine = BurnEngine::new();
    let registry = standard_registry().unwrap();
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let (rows, context) = (recipe.batch as usize, context_of(graph));
    let batch = PortTypes::from([
        (IDS.to_owned(), tokens(rows, context)),
        (TARGET.to_owned(), tokens(rows, context)),
    ]);
    engine
        .compile(&CompileRequest {
            graph,
            registry: &registry,
            limits: &limits,
            batch: &batch,
            loss: &recipe.loss,
            optimizer: &recipe.optimizer,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed,
        })
        .unwrap()
}

/// A batch of text that is not the training text, with every byte folded into the tokens the
/// model knows and the answers it can give; a model that reads bytes gets the text itself.
fn probe(graph: &Graph, recipe: &Recipe) -> Batch {
    let (rows, context) = (recipe.batch as usize, context_of(graph));
    let text = b"An exported model reads this sentence the way it read it before. ";
    let vocab = number_of(graph, "std.input_ids", "vocab").unwrap();
    let answers = number_of(graph, "std.head", "vocab").unwrap_or(vocab);
    let ids: Vec<i64> = (0..rows * context)
        .map(|index| i64::from(text[index % text.len()]) % vocab)
        .collect();
    let target: Vec<i64> = (0..rows * context)
        .map(|index| i64::from(text[(index + 1) % text.len()]) % answers)
        .collect();
    Batch::from([
        (
            IDS.to_owned(),
            HostTensor::i64(vec![rows, context], ids).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(vec![rows, context], target).unwrap(),
        ),
    ])
}

/// The bits of every number a model gave, and of its loss.
fn bits(report: &EvalReport) -> (Option<u32>, Vec<Vec<u32>>) {
    let outputs = report
        .outputs
        .iter()
        .map(|output| match output.values() {
            HostValues::F32(values) => values.iter().map(|value| value.to_bits()).collect(),
            HostValues::I64(values) => values.iter().map(|value| *value as u32).collect(),
        })
        .collect();
    (report.loss.map(f32::to_bits), outputs)
}

/// The bits of every trainable tensor of `session`, read from a checkpoint it writes into
/// `folder`.
fn parameters_of(session: &dyn Session, folder: &Path) -> BTreeMap<String, Vec<u32>> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let path = folder.join(format!(
        "parameters-{}.safetensors",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    session.save(&path).unwrap();
    let mut reader = WeightsReader::open(&path, &WeightLimits::unbounded()).unwrap();
    let names: Vec<String> = reader
        .header()
        .tensors()
        .iter()
        .map(|tensor| tensor.name().to_owned())
        .filter(|name| !name.starts_with("state:"))
        .collect();
    let parameters = names
        .into_iter()
        .map(|name| {
            let bits = reader
                .read_f32(&name)
                .unwrap()
                .iter()
                .map(|value| value.to_bits())
                .collect();
            (name, bits)
        })
        .collect();
    drop(reader);
    fs::remove_file(&path).unwrap();
    parameters
}

/// The run `run_id` of `project` as it was trained: its graph and recipe, and a session
/// that continued from its checkpoint after `step`.
fn trained(project: &Project, run_id: &str, step: u64) -> (Graph, Recipe, Box<dyn Session>) {
    let folder = project.folder.join("runs").join(run_id);
    let graph = Graph::from_json(&fs::read(folder.join("graph.json")).unwrap()).unwrap();
    let recipe = Recipe::from_json(&fs::read(folder.join("recipe.json")).unwrap()).unwrap();
    let events = easylabs_ir::EventLog::load(&folder.join("events.jsonl"), 1 << 24).unwrap();
    let (file, sha256) = events
        .events
        .iter()
        .find_map(|event| match event {
            Event::Checkpoint {
                step: at,
                file,
                sha256,
            } if *at == step => Some((file.clone(), sha256.clone())),
            _ => None,
        })
        .unwrap();
    let mut session = compile(&graph, &recipe, recipe.seed);
    session
        .load(verify_file(&folder.join(file), &sha256, None, u64::MAX).unwrap())
        .unwrap();
    assert_eq!(session.steps_done(), step);
    (graph, recipe, session)
}

/// Runs the default recipe of `project` to its end and returns the name of the run.
fn run_to_end(core: &Core, project: &Project) -> String {
    let recipe = core.load_recipe(project, "recipes/default.json").unwrap();
    train(core, project, &recipe)
}

/// Runs `recipe` in `project` to its end and returns the name of the run.
fn train(core: &Core, project: &Project, recipe: &Recipe) -> String {
    let job = core
        .start_run(project, recipe, easylabs_core::RunOptions::default())
        .unwrap();
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    job.run_id().to_owned()
}

/// Exports the run `run_id` of `project` to `target`.
fn export(
    core: &Core,
    project: &Project,
    run_id: &str,
    target: &Path,
    options: ExportOptions,
) -> Result<ExportReport, CoreError> {
    core.export_run(project, run_id, target, &options)
}

/// Requires the export in `folder` to read back into a fresh session that computes the
/// same bits as `original` on a probe; returns the model.
fn reads_back_to_the_same_bits(
    folder: &Path,
    project: &Project,
    graph: &Graph,
    recipe: &Recipe,
    original: &mut dyn Session,
) -> ExportedModel {
    let mut model = ExportedModel::open(folder, &project.limits).unwrap();
    assert_eq!(model.graph(), graph);
    let batch = probe(graph, recipe);
    let mut imported = compile(model.graph(), recipe, recipe.seed + 99);
    let expected = original.eval(&batch).unwrap();
    assert_ne!(
        bits(&imported.eval(&batch).unwrap()),
        bits(&expected),
        "a fresh session already computes what the trained one does"
    );
    let plan = model.plan();
    imported.load_weights(&mut model, &plan).unwrap();
    assert_eq!(bits(&imported.eval(&batch).unwrap()), bits(&expected));
    let scratch = folder.parent().unwrap();
    assert_eq!(
        parameters_of(imported.as_ref(), scratch),
        parameters_of(original, scratch)
    );
    model
}

/// The steps every template is trained for before its model is exported, and how many lie
/// between two checkpoints. An export takes the last checkpoint of a finished run, whatever
/// the number of its steps; that every recipe trains to its own end is tested in
/// `easylabs-std`. The schedules need more steps than their warm-up, which takes up to 20.
const STEPS: u64 = 30;
const CHECKPOINT_EVERY: u64 = 10;

#[test]
fn the_model_of_every_template_comes_back_to_the_bit() {
    let lab = Lab::new("export-templates");
    let templates = lab.core.templates().unwrap();
    assert!(!templates.is_empty());
    for template in templates {
        let project = lab
            .core
            .create_project(&lab.scratch.path(template.id), template.id, template.id)
            .unwrap();
        let default = lab
            .core
            .load_recipe(&project, "recipes/default.json")
            .unwrap();
        let recipe = Recipe {
            steps: STEPS,
            checkpoint_every: CHECKPOINT_EVERY,
            ..default
        };
        let run_id = train(&lab.core, &project, &recipe);
        let target = lab.scratch.path(&format!("export-{}", template.id));
        let report = export(
            &lab.core,
            &project,
            &run_id,
            &target,
            ExportOptions::default(),
        )
        .unwrap();
        let training = &report.description.training;
        assert!(training.finished);
        assert_eq!(training.step, training.planned_steps);
        let (graph, recipe, mut original) = trained(&project, &run_id, training.step);
        let model =
            reads_back_to_the_same_bits(&target, &project, &graph, &recipe, original.as_mut());
        assert_eq!(model.description().weights.naming, Naming::Easylabs);
        assert!(!target.join(CONFIG_FILE).exists());
    }
}

/// A small model built like Llama that reads bytes.
fn small_llama(tied: bool, attention_bias: bool) -> LlamaShape {
    LlamaShape {
        vocab: 256,
        width: 16,
        layers: 2,
        heads: 4,
        kv_heads: 2,
        hidden: 24,
        context: 16,
        theta: 10_000.0,
        epsilon: 1e-5,
        tied,
        attention_bias,
    }
}

#[test]
fn a_model_built_like_llama_comes_back_through_the_path_of_a_published_model() {
    for (tied, bias) in [(true, false), (false, true)] {
        let lab = Lab::new("export-llama");
        let shape = small_llama(tied, bias);
        lab.write(
            "graphs/main.json",
            &shape.graph().unwrap().to_json().unwrap(),
        );
        let run_id = run_to_end(&lab.core, &lab.project);
        let target = lab.scratch.path("export");
        export(
            &lab.core,
            &lab.project,
            &run_id,
            &target,
            ExportOptions::default(),
        )
        .unwrap();
        let (graph, recipe, mut original) = trained(&lab.project, &run_id, recipe_steps(&lab));

        // The way of any published model: config.json gives the shape, the shape gives the
        // graph and the plan of names, and the weights come in by that plan.
        let mut model = ExportedModel::open(&target, &lab.project.limits).unwrap();
        assert_eq!(model.description().weights.naming, Naming::Transformers);
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(target.join(CONFIG_FILE)).unwrap()).unwrap();
        let read_shape = LlamaShape::from_config(&config).unwrap();
        assert_eq!(read_shape, shape);
        let rebuilt = read_shape.graph().unwrap();
        assert_eq!(rebuilt.fingerprint().unwrap(), graph.fingerprint().unwrap());
        let batch = probe(&graph, &recipe);
        let expected = original.eval(&batch).unwrap();
        let mut imported = compile(&rebuilt, &recipe, recipe.seed + 99);
        assert_ne!(bits(&imported.eval(&batch).unwrap()), bits(&expected));
        imported
            .load_weights(&mut model, &read_shape.weight_plan())
            .unwrap();
        assert_eq!(bits(&imported.eval(&batch).unwrap()), bits(&expected));
        assert_eq!(
            parameters_of(imported.as_ref(), &lab.scratch.root),
            parameters_of(original.as_ref(), &lab.scratch.root)
        );

        // A table the head shares with the embedding is stored once.
        let names = model.names();
        assert_eq!(names.contains(&"lm_head.weight".to_owned()), !tied);
        assert_eq!(
            names
                .iter()
                .filter(|name| name.as_str() == "model.embed_tokens.weight")
                .count(),
            1
        );
        // The plan of the export is the plan of the engine.
        let mut ours: Vec<_> = model
            .plan()
            .bindings
            .into_iter()
            .map(|binding| (binding.source, binding.parameter, binding.layout))
            .collect();
        let mut engine: Vec<_> = read_shape
            .weight_plan()
            .bindings
            .into_iter()
            .map(|binding| (binding.source, binding.parameter, binding.layout))
            .collect();
        ours.sort_by(|a, b| a.0.cmp(&b.0));
        engine.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(ours, engine);
    }
}

/// The steps the default recipe of `lab` plans.
fn recipe_steps(lab: &Lab) -> u64 {
    lab.recipe("recipes/default.json").steps
}

#[test]
fn the_names_of_the_export_are_the_names_the_engine_loads_by() {
    let mut shapes = vec![LlamaShape::smollm2_135m()];
    for (tied, bias) in [(true, false), (false, true), (false, false), (true, true)] {
        shapes.push(small_llama(tied, bias));
        let mut wide = small_llama(tied, bias);
        wide.kv_heads = 1;
        wide.layers = 3;
        wide.theta = 1_000_000.0;
        wide.epsilon = 1e-6;
        shapes.push(wide);
    }
    for shape in shapes {
        let graph = shape.graph().unwrap();
        let facts: LlamaFacts = recognise_llama(&graph).unwrap();
        let engine: Vec<_> = shape
            .weight_plan()
            .bindings
            .into_iter()
            .map(|binding| (binding.source, binding.parameter, binding.layout))
            .collect();
        assert_eq!(facts.bindings(), engine, "{shape:?}");
        assert_eq!(LlamaShape::from_config(&facts.config()).unwrap(), shape);
        assert_eq!(
            facts.graph().unwrap().fingerprint().unwrap(),
            graph.fingerprint().unwrap()
        );
    }
    let lab = Lab::new("export-not-llama");
    let tiny =
        Graph::from_json(&fs::read(lab.project.folder.join("graphs/main.json")).unwrap()).unwrap();
    assert_eq!(recognise_llama(&tiny), None);
}

#[test]
fn an_earlier_checkpoint_is_exported_on_request() {
    let lab = Lab::new("export-step");
    let run_id = run_to_end(&lab.core, &lab.project);
    let options = ExportOptions {
        step: Some(10),
        record_time: false,
    };
    let target = lab.scratch.path("step10");
    let report = export(&lab.core, &lab.project, &run_id, &target, options).unwrap();
    assert_eq!(report.description.training.step, 10);
    assert!(!report.description.training.finished);
    let (graph, recipe, mut original) = trained(&lab.project, &run_id, 10);
    reads_back_to_the_same_bits(&target, &lab.project, &graph, &recipe, original.as_mut());
    let last = lab.scratch.path("last");
    export(
        &lab.core,
        &lab.project,
        &run_id,
        &last,
        ExportOptions::default(),
    )
    .unwrap();
    assert_ne!(
        fs::read(target.join(WEIGHTS_FILE)).unwrap(),
        fs::read(last.join(WEIGHTS_FILE)).unwrap()
    );
    let options = ExportOptions {
        step: Some(7),
        record_time: false,
    };
    let error = export(
        &lab.core,
        &lab.project,
        &run_id,
        &lab.scratch.path("seven"),
        options,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-037", "{error}");
    assert!(!lab.scratch.path("seven").exists());
}

/// Freeing the space of a finished run deletes its older checkpoints, and its log goes on naming
/// them.
#[test]
fn a_checkpoint_that_was_deleted_to_free_its_space_is_none_of_the_run() {
    let lab = Lab::new("export-freed");
    let run_id = run_to_end(&lab.core, &lab.project);
    let at = |step: u64, name: &str| {
        let options = ExportOptions {
            step: Some(step),
            record_time: false,
        };
        let target = lab.scratch.path(name);
        export(&lab.core, &lab.project, &run_id, &target, options)
    };
    at(10, "before").unwrap();
    let (core, project) = (&lab.core, &lab.project);
    let spare = core.spare_checkpoints(project, &run_id, None).unwrap();
    let removal = core.remove_spare_checkpoints(project, &run_id, &spare.files);
    assert_eq!(removal.unwrap().left, Vec::<String>::new());
    let error = at(10, "after").unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-037", "{error}");
    assert!(!lab.scratch.path("after").exists());
    // The last one is still there.
    let report = at(30, "last").unwrap();
    assert!(report.description.training.finished);
}

#[test]
fn only_a_state_the_run_proves_is_exported() {
    let lab = Lab::new("export-proof");
    let run_id = run_to_end(&lab.core, &lab.project);
    let checkpoints = lab.run_path(&run_id).join("checkpoints").join("part1");
    let at = |step: u64| ExportOptions {
        step: Some(step),
        record_time: false,
    };
    // A checkpoint with another checksum than the log records.
    let path = checkpoints.join("step10.safetensors");
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, &bytes).unwrap();
    let error = export(
        &lab.core,
        &lab.project,
        &run_id,
        &lab.scratch.path("a"),
        at(10),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-IR-314", "{error}");
    // A missing checkpoint: the run has none after that step any more.
    fs::remove_file(checkpoints.join("step20.safetensors")).unwrap();
    let error = export(
        &lab.core,
        &lab.project,
        &run_id,
        &lab.scratch.path("b"),
        at(20),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-037", "{error}");
    // The last checkpoint changed: the finish of the run is no longer proven.
    let path = checkpoints.join("step30.safetensors");
    let mut bytes = fs::read(&path).unwrap();
    bytes[last] ^= 0x01;
    fs::write(&path, &bytes).unwrap();
    let error = export(
        &lab.core,
        &lab.project,
        &run_id,
        &lab.scratch.path("c"),
        ExportOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-025", "{error}");
    for name in ["a", "b", "c"] {
        assert!(!lab.scratch.path(name).exists(), "{name}");
    }
    // A changed copy of the graph.
    let lab = Lab::new("export-copy");
    let run_id = run_to_end(&lab.core, &lab.project);
    let graph = lab.run_path(&run_id).join("graph.json");
    let text = fs::read_to_string(&graph).unwrap();
    fs::write(&graph, text.replace("\"width\": 64", "\"width\": 65")).unwrap();
    let error = export(
        &lab.core,
        &lab.project,
        &run_id,
        &lab.scratch.path("d"),
        ExportOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
    assert!(!lab.scratch.path("d").exists());
}

#[test]
fn a_run_that_is_computing_is_not_exported() {
    let lab = Lab::new("export-running");
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.steps = 2_000;
    recipe.checkpoint_every = 1_000;
    let job = lab.start(&recipe, None);
    loop {
        match job.next(Duration::from_secs(120)) {
            Some(JobMessage::Event(Event::Step { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("the run did not take a step: {other:?}"),
        }
    }
    let target = lab.scratch.path("running");
    let error = export(
        &lab.core,
        &lab.project,
        job.run_id(),
        &target,
        ExportOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-005", "{error}");
    assert!(!target.exists());
    job.cancel();
    let (_, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    // Stopped, the run is exported from the checkpoint it wrote when it stopped.
    let report = export(
        &lab.core,
        &lab.project,
        job.run_id(),
        &target,
        ExportOptions::default(),
    )
    .unwrap();
    assert!(!report.description.training.finished);
    assert!(report.description.training.step < 2_000);
}

#[test]
fn an_export_goes_to_a_new_folder_outside_the_project_and_the_settings() {
    let lab = Lab::new("export-places");
    let run_id = run_to_end(&lab.core, &lab.project);
    let refused = |target: &Path, code: &str| {
        let error = export(
            &lab.core,
            &lab.project,
            &run_id,
            target,
            ExportOptions::default(),
        )
        .unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        let message = error.to_string();
        let root = lab.scratch.root.display().to_string();
        assert!(!message.contains(&root), "{message}");
        if let Ok(user) = std::env::var("USERNAME") {
            assert!(!message.contains(&user), "{message}");
        }
    };
    refused(&lab.project.folder.join("exports"), "EL-WEIGHTS-033");
    refused(&lab.project.folder.join("runs").join("x"), "EL-WEIGHTS-033");
    fs::create_dir_all(lab.scratch.path("settings")).unwrap();
    refused(&lab.scratch.path("settings").join("x"), "EL-WEIGHTS-034");
    let full = lab.scratch.path("full");
    fs::create_dir(&full).unwrap();
    fs::write(full.join("mine.txt"), b"mine").unwrap();
    refused(&full, "EL-WEIGHTS-030");
    assert_eq!(fs::read(full.join("mine.txt")).unwrap(), b"mine");
    refused(&lab.scratch.path("con"), "EL-WEIGHTS-031");
}

#[test]
fn nothing_in_an_export_names_the_machine_the_person_or_the_run() {
    let keyword = "QZXKENNWORT7731";
    let scratch = Scratch::new(&format!("export-private-{keyword}"));
    let core = Core::new(common::config(&scratch.path("settings"), 16_384));
    let project = core
        .create_project(&scratch.path(&format!("lab-{keyword}")), "", "tiny-bytes")
        .unwrap();
    assert!(project.file.name.contains(keyword));
    let run_id = run_to_end(&core, &project);
    let manifest = RunManifest::from_json(
        &fs::read(
            project
                .folder
                .join("runs")
                .join(&run_id)
                .join("manifest.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut forbidden = vec![
        keyword.to_owned(),
        run_id.clone(),
        manifest.created_utc.clone(),
        manifest.device.clone(),
        scratch.root.display().to_string(),
        project.folder.display().to_string(),
    ];
    for variable in [
        "USERNAME",
        "USER",
        "COMPUTERNAME",
        "HOSTNAME",
        "USERPROFILE",
        "HOME",
    ] {
        if let Ok(value) = std::env::var(variable)
            && value.len() >= 3
        {
            forbidden.push(value);
        }
    }
    for record_time in [false, true] {
        let target = scratch.path(&format!("export-{keyword}-{record_time}"));
        let options = ExportOptions {
            step: None,
            record_time,
        };
        let report = core
            .export_run(&project, &run_id, &target, &options)
            .unwrap();
        assert_eq!(report.description.exported_utc.is_some(), record_time);
        // On a fast machine the export is made in the second the run was created in.
        let exported = report.description.exported_utc.clone().unwrap_or_default();
        let mut times = 0;
        for entry in fs::read_dir(&target).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let text = words_of(&name, &fs::read(entry.path()).unwrap());
            for word in forbidden.iter().filter(|word| **word != exported) {
                assert!(
                    !text.contains(&word.to_lowercase()),
                    "{name} holds \"{word}\""
                );
            }
            assert!(
                !text.contains(":\\") && !text.contains("/users/"),
                "{name} holds a path"
            );
            times += text.matches("exported_utc").count();
        }
        assert_eq!(times, usize::from(record_time));
        if record_time {
            let description = fs::read_to_string(target.join(DESCRIPTION_FILE)).unwrap();
            assert_eq!(
                description.matches(&exported[..10]).count(),
                1,
                "{description}"
            );
        }
    }
}
