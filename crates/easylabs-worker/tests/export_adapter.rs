//! Exporting a model that was trained through a low-rank adapter, with the real engine: the
//! merged model that is read back computes the same bits as the session with the adapter.

mod common;

use common::{Lab, Scratch, words_of};
use easylabs_api::{
    Batch, CompileRequest, Engine, HostTensor, HostValues, PortTypes, Session, TARGET, WeightSource,
};
use easylabs_engine::{BurnEngine, LlamaShape, standard_registry};
use easylabs_ir::{
    DType, Dim, EngineInfo, Graph, Hardware, JsonFile, Limits, LoraSpec, LoraTarget, Recipe,
    SafetyProfile, TensorType, VerifiedFile, WriteOptions, verify_file,
};
use easylabs_weights::{
    ADAPTER_FILE, ExportError, ExportPlaces, ExportReport, ExportRequest, ExportedModel,
    MergedModel, Naming, WEIGHTS_FILE, WeightLimits, WeightsBuilder, export_merged_model,
    export_model,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The field of a batch the token input reads.
const IDS: &str = "ids";
/// The steps an adapter is trained for.
const STEPS: u64 = 4;

fn limits() -> Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// The rows and the context of a batch of `graph` under `recipe`.
fn sizes(graph: &Graph, recipe: &Recipe) -> (usize, usize) {
    let mut nodes = graph.nodes.iter();
    let input = nodes
        .find(|node| node.block.as_str() == "std.input_ids")
        .unwrap();
    let context = input.params["context"].as_int().unwrap() as usize;
    (recipe.batch as usize, context)
}

/// A new session for `graph` and `recipe`; the seed gives its first weights.
fn compile(graph: &Graph, recipe: &Recipe, seed: u64) -> Box<dyn Session> {
    let (rows, context) = sizes(graph, recipe);
    let tokens = TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Fixed(rows), Dim::Fixed(context)],
    };
    let batch = PortTypes::from([
        (IDS.to_owned(), tokens.clone()),
        (TARGET.to_owned(), tokens),
    ]);
    BurnEngine::new()
        .compile(&CompileRequest {
            graph,
            registry: &standard_registry().unwrap(),
            limits: &limits(),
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

/// A batch of text, read from `offset` on.
fn text(graph: &Graph, recipe: &Recipe, offset: usize) -> Batch {
    let (rows, context) = sizes(graph, recipe);
    let text = b"A small addition can teach a trained model something new. ";
    let field = |shift: usize| {
        let ids = (0..rows * context)
            .map(|index| i64::from(text[(index + shift) % text.len()]))
            .collect();
        HostTensor::i64(vec![rows, context], ids).unwrap()
    };
    Batch::from([
        (IDS.to_owned(), field(offset)),
        (TARGET.to_owned(), field(offset + 1)),
    ])
}

/// The bits of every number `session` gives for a batch it was not trained on.
fn answer(session: &mut dyn Session, graph: &Graph, recipe: &Recipe) -> Vec<u32> {
    let report = session.eval(&text(graph, recipe, 7)).unwrap();
    let mut bits = vec![report.loss.unwrap().to_bits()];
    for output in &report.outputs {
        let HostValues::F32(values) = output.values() else {
            panic!("the model gives numbers");
        };
        bits.extend(values.iter().map(|value| value.to_bits()));
    }
    bits
}

/// Opens `path` as a file whose checksum was checked.
fn checked(path: &Path) -> VerifiedFile {
    let sha256 = format!("{:x}", Sha256::digest(fs::read(path).unwrap()));
    verify_file(path, &sha256, None, u64::MAX).unwrap()
}

/// A model with an adapter that was trained for [`STEPS`] steps, and what it wrote.
struct Adapted {
    graph: Graph,
    recipe: Recipe,
    session: Box<dyn Session>,
    checkpoint: PathBuf,
    adapter: PathBuf,
    merged: PathBuf,
    /// The merged weights of the step before the last.
    merged_before: PathBuf,
}

impl Adapted {
    /// Trains an adapter for the tensors `targets` of `graph` and writes its files into
    /// `folder`.
    fn train(folder: &Path, graph: Graph, mut recipe: Recipe, targets: &[&str]) -> Self {
        recipe.steps = STEPS;
        let targets = targets.iter().map(|tensor| LoraTarget {
            tensor: (*tensor).to_owned(),
            block: None,
        });
        let spec = LoraSpec {
            rank: 3,
            alpha: 5.0,
            targets: targets.collect(),
        };
        let mut session = compile(&graph, &recipe, recipe.seed);
        session.adapt(&spec).unwrap();
        recipe.adapter = Some(spec);
        let merged_before = folder.join("merged-before.safetensors");
        for step in 0..STEPS {
            if step + 1 == STEPS {
                write_merged(session.as_ref(), &merged_before);
            }
            let batch = text(&graph, &recipe, step as usize);
            session.train_step(&batch).unwrap();
        }
        let checkpoint = folder.join("checkpoint.safetensors");
        session.save(&checkpoint).unwrap();
        let adapter = folder.join("staged-adapter.safetensors");
        session.save_adapter(&adapter).unwrap();
        let merged = folder.join("merged.safetensors");
        write_merged(session.as_ref(), &merged);
        Self {
            graph,
            recipe,
            session,
            checkpoint,
            adapter,
            merged,
            merged_before,
        }
    }

    /// Exports to `target`: with the merged weights `merged` and the adapter file, or from
    /// the checkpoint alone.
    fn export(&self, target: &Path, merged: Option<&Path>) -> Result<ExportReport, ExportError> {
        let request = ExportRequest {
            checkpoint: checked(&self.checkpoint),
            step: STEPS,
            planned_steps: STEPS,
            finished: true,
            graph: &self.graph,
            recipe: &self.recipe,
            recipe_fingerprint: &self.recipe.fingerprint().unwrap(),
            dataset_fingerprint: "d",
            engine: &EngineInfo {
                name: "burn".to_owned(),
                version: "1".to_owned(),
            },
            exported_utc: None,
            limits: &limits(),
        };
        let places = ExportPlaces::default();
        match merged {
            None => export_model(target, "export", &places, request),
            Some(merged) => {
                let merged = MergedModel {
                    weights: checked(merged),
                    adapter: Some(checked(&self.adapter)),
                };
                export_merged_model(target, "export", &places, request, merged)
            }
        }
    }
}

/// Writes the merged weights of `session` to `path`, as a safetensors file of F32 tensors
/// under the names of the model.
fn write_merged(session: &dyn Session, path: &Path) {
    let mut weights = session.merged_weights().unwrap();
    let mut builder = WeightsBuilder::new();
    for name in weights.names() {
        let shape = weights.info(&name).unwrap().shape;
        let mut bytes = vec![0; shape.iter().product::<usize>() * 4];
        weights.read(&name, &mut bytes).unwrap();
        let (values, _) = bytes.as_chunks::<4>();
        let values: Vec<f32> = values.iter().map(|v| f32::from_le_bytes(*v)).collect();
        let shape = shape.iter().map(|length| *length as u64).collect();
        builder.add_f32(name, shape, &values).unwrap();
    }
    builder
        .write_file(
            path,
            WriteOptions { overwrite: false },
            &WeightLimits::unbounded(),
        )
        .unwrap();
}

/// The graph of a small model built like Llama that reads bytes.
fn small_llama(tied: bool) -> Graph {
    let shape = LlamaShape {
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
        attention_bias: false,
    };
    shape.graph().unwrap()
}

/// The names of the entries of `folder` that belong to an export or to one begun.
fn exports_in(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("export") || name.ends_with(".tmp"))
        .collect()
}

/// Requires the export of `adapted` to compute what its session computes, both as the
/// merged model and as the exported adapter on the model from before.
fn computes_the_same(adapted: &mut Adapted, folder: &Path, naming: Naming) {
    let target = folder.join("export");
    let report = adapted.export(&target, Some(&adapted.merged)).unwrap();
    assert_eq!(report.description.weights.naming, naming);
    let (graph, recipe) = (&adapted.graph, &adapted.recipe);
    let expected = answer(adapted.session.as_mut(), graph, recipe);

    let mut model = ExportedModel::open(&target, &limits()).unwrap();
    assert_eq!(model.graph(), graph);
    let mut plain = compile(model.graph(), recipe, recipe.seed + 99);
    let plan = model.plan();
    plain.load_weights(&mut model, &plan).unwrap();
    assert_eq!(answer(plain.as_mut(), graph, recipe), expected);

    let mut before = compile(graph, recipe, recipe.seed);
    assert_ne!(
        answer(before.as_mut(), graph, recipe),
        expected,
        "the adapter changed nothing"
    );
    let spec = recipe.adapter.as_ref().unwrap();
    before
        .load_adapter(checked(&target.join(ADAPTER_FILE)), spec)
        .unwrap();
    assert_eq!(answer(before.as_mut(), graph, recipe), expected);
    assert_eq!(
        fs::read(target.join(ADAPTER_FILE)).unwrap(),
        fs::read(&adapted.adapter).unwrap()
    );
    let facts = report.description.adapter.unwrap();
    let trained = adapted.session.parameter_count().unwrap().trainable;
    assert_eq!(facts.parameter_count, trained);
}

#[test]
fn the_merged_model_of_an_export_computes_like_the_session_with_the_adapter() {
    let lab = Lab::new("export-adapter");
    let recipe = lab.recipe("recipes/default.json");
    let bytes = fs::read(lab.project.folder.join("graphs/main.json")).unwrap();
    let graph: Graph = Graph::from_json(&bytes).unwrap();
    let mut adapted = Adapted::train(&lab.scratch.root, graph, recipe, &["*/weight"]);
    computes_the_same(&mut adapted, &lab.scratch.root, Naming::Easylabs);
}

#[test]
fn an_adapted_model_built_like_llama_computes_the_same_after_its_export() {
    let lab = Lab::new("export-adapter-llama");
    for (name, tied, targets) in [
        ("tied", true, ["l*_attn/*", "embed/weight"]),
        ("untied", false, ["l*_mlp/down", "head/weight"]),
    ] {
        let folder = lab.scratch.path(name);
        fs::create_dir(&folder).unwrap();
        let recipe = lab.recipe("recipes/default.json");
        let mut adapted = Adapted::train(&folder, small_llama(tied), recipe, &targets);
        computes_the_same(&mut adapted, &folder, Naming::Transformers);
    }
}

#[test]
fn a_refused_export_of_an_adapted_model_leaves_nothing_behind() {
    let lab = Lab::new("adapter-refused");
    let folder = lab.scratch.path("work");
    fs::create_dir(&folder).unwrap();
    let recipe = lab.recipe("recipes/default.json");
    let adapted = Adapted::train(&folder, small_llama(true), recipe, &["l*_attn/query"]);
    let target = folder.join("export");
    // The checkpoint alone is not the model that was trained.
    let error = adapted.export(&target, None).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-049", "{error}");
    // Weights merged one step earlier belong to another state of the model.
    let earlier = Some(adapted.merged_before.as_path());
    let error = adapted.export(&target, earlier).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-051", "{error}");
    assert_eq!(exports_in(&folder), Vec::<String>::new());
}

#[test]
fn nothing_in_the_export_of_an_adapted_model_names_the_machine_the_person_or_a_path() {
    let keyword = "QZXKENNWORT7731";
    let lab = Lab::new("adapter-private");
    let scratch = Scratch::new(&format!("adapter-{keyword}"));
    let recipe = lab.recipe("recipes/default.json");
    let adapted = Adapted::train(&scratch.root, small_llama(true), recipe, &["l*_attn/query"]);
    let target = scratch.path(&format!("export-{keyword}"));
    adapted.export(&target, Some(&adapted.merged)).unwrap();
    let mut forbidden = vec![
        keyword.to_owned(),
        "staged-adapter".to_owned(),
        std::env::temp_dir().display().to_string(),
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
    let mut names = Vec::new();
    for entry in fs::read_dir(&target).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let text = words_of(&name, &fs::read(entry.path()).unwrap());
        for word in &forbidden {
            assert!(!text.contains(&word.to_lowercase()), "{name}: \"{word}\"");
        }
        assert!(!text.contains(":\\") && !text.contains("/users/"), "{name}");
        names.push(name);
    }
    assert!(names.contains(&ADAPTER_FILE.to_owned()) && names.contains(&WEIGHTS_FILE.to_owned()));
}
