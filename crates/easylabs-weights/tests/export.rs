//! Exporting the model of a checkpoint: the folder, its rules, and reading it back.
//!
//! The weight file of an export is checked here by a small reader written after the
//! published description of the safetensors format, which shares no code with the reader
//! and writer of this crate, so that a fault both make the same way still shows.

use easylabs_api::{WeightDType, WeightLayout, WeightSource};
use easylabs_ir::{
    EngineInfo, Graph, Hardware, JsonFile, Limits, Recipe, SafetyProfile, VerifiedFile,
    WriteOptions, verify_file,
};
use easylabs_weights::{
    ADAPTER_FILE, CONFIG_FILE, DESCRIPTION_FILE, ExportError, ExportPlaces, ExportReport,
    ExportRequest, ExportedModel, GRAPH_FILE, Layout, LlamaFacts, MergedModel, Naming, README_FILE,
    WEIGHTS_FILE, WeightLimits, WeightsBuilder, export_merged_model, export_model,
};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

// ---------------------------------------------------------------------------------------
// The independent reader.

/// A JSON object whose keys are collected in order, and refused if one appears twice.
struct Keys(Vec<String>);

impl<'de> Deserialize<'de> for Keys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Seen;
        impl<'de> Visitor<'de> for Seen {
            type Value = Keys;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                let mut keys = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if keys.contains(&key) {
                        return Err(serde::de::Error::custom(format!("the key {key} twice")));
                    }
                    map.next_value::<IgnoredAny>()?;
                    keys.push(key);
                }
                Ok(Keys(keys))
            }
        }
        deserializer.deserialize_map(Seen)
    }
}

/// A tensor as the independent reader finds it.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    shape: Vec<u64>,
    values: Vec<f32>,
}

/// Reads `bytes` as a safetensors file of F32 tensors by the published description of the
/// format, and fails on any rule it breaks: an 8-byte little-endian header length N; N
/// bytes of a UTF-8 JSON object that starts with `{`, padded at its end with spaces only,
/// so that the data starts at a multiple of 8; no key twice; per tensor `dtype`, `shape`
/// and `data_offsets` and nothing else; offsets relative to the data, each range as long as
/// its shape demands, the ranges in the order of the names, without a gap or an overlap,
/// together exactly the rest of the file. Returns the tensors and `__metadata__`.
fn independent_read(bytes: &[u8]) -> (BTreeMap<String, Found>, BTreeMap<String, String>) {
    assert!(bytes.len() >= 8, "shorter than the length of the header");
    let length = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
    assert!(8 + length <= bytes.len(), "the header runs past the end");
    assert_eq!(
        (8 + length) % 8,
        0,
        "the data does not start at a multiple of 8"
    );
    let header = std::str::from_utf8(&bytes[8..8 + length]).expect("the header is not UTF-8");
    assert!(header.starts_with('{'), "the header does not start with {{");
    let text = header.trim_end_matches(' ');
    assert!(
        text.ends_with('}'),
        "the header is padded with something else than spaces"
    );
    let keys: Keys = serde_json::from_str(text).expect("a key appears twice");
    let value: Value = serde_json::from_str(text).unwrap();
    let object = value.as_object().unwrap();
    assert_eq!(keys.0.len(), object.len());
    let data = &bytes[8 + length..];
    let mut metadata = BTreeMap::new();
    let mut ranges = Vec::new();
    for (name, entry) in object {
        if name == "__metadata__" {
            for (key, value) in entry.as_object().unwrap() {
                metadata.insert(key.clone(), value.as_str().unwrap().to_owned());
            }
            continue;
        }
        let entry = entry.as_object().unwrap();
        let fields: BTreeSet<&str> = entry.keys().map(String::as_str).collect();
        assert_eq!(
            fields,
            BTreeSet::from(["data_offsets", "dtype", "shape"]),
            "{name}"
        );
        assert_eq!(entry["dtype"], "F32", "{name}");
        let shape: Vec<u64> = entry["shape"]
            .as_array()
            .unwrap()
            .iter()
            .map(|length| length.as_u64().unwrap())
            .collect();
        let offsets = entry["data_offsets"].as_array().unwrap();
        let (begin, end) = (
            offsets[0].as_u64().unwrap() as usize,
            offsets[1].as_u64().unwrap() as usize,
        );
        let count: u64 = shape.iter().product();
        assert_eq!(
            (end - begin) as u64,
            count * 4,
            "{name}: the range is not its shape"
        );
        assert_eq!(begin % 4, 0, "{name}: not aligned");
        ranges.push((begin, end, name.clone(), shape));
    }
    ranges.sort();
    let mut names: Vec<&String> = ranges.iter().map(|(_, _, name, _)| name).collect();
    let in_order = names.clone();
    names.sort();
    assert_eq!(in_order, names, "the data is not in the order of the names");
    let mut at = 0;
    let mut tensors = BTreeMap::new();
    for (begin, end, name, shape) in ranges {
        assert_eq!(begin, at, "{name}: a gap or an overlap before it");
        let values = data[begin..end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        tensors.insert(name, Found { shape, values });
        at = end;
    }
    assert_eq!(at, data.len(), "bytes after the last tensor");
    (tensors, metadata)
}

// ---------------------------------------------------------------------------------------
// Fixtures.

/// A folder of its own for one test, removed when the test ends in any way.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-export-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const TINY_GRAPH: &str = r#"{
  "schema_version": 1,
  "name": "tiny",
  "nodes": [
    { "id": "ids", "block": "std.input_ids", "params": { "vocab": 4, "context": 2 } },
    { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
      "params": { "vocab": 4, "width": 2 } },
    { "id": "out", "block": "std.head", "inputs": { "x": { "node": "emb", "port": "out" } },
      "params": { "vocab": 4 } }
  ],
  "outputs": [{ "node": "out", "port": "out" }]
}"#;

const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/main.json",
  "data": "data/tiny.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw" },
  "schedule": { "id": "std.constant", "params": { "lr": 0.02 } },
  "steps": 3,
  "batch": 2,
  "seed": 7,
  "device": "cpu",
  "checkpoint_every": 1
}"#;

fn limits() -> Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// Distinct values for a tensor of `count` numbers, different for every `salt`.
fn values(count: u64, salt: u64) -> Vec<f32> {
    (0..count)
        .map(|index| ((index * 7 + salt * 13) % 101) as f32 / 8.0 - 6.0)
        .collect()
}

/// A checkpoint as the engine writes one: trainable tensors, a kept state and the entry
/// `easylabs` in the header.
struct Checkpoint {
    tensors: Vec<(String, Vec<u64>, Vec<f32>)>,
    steps_done: u64,
    metadata: Option<String>,
}

impl Checkpoint {
    /// A checkpoint after 3 of 3 steps that holds `parameters` with distinct values.
    fn of(parameters: &[(String, Vec<u64>)]) -> Self {
        let tensors = parameters
            .iter()
            .enumerate()
            .map(|(salt, (name, shape))| {
                let count = shape.iter().product();
                (name.clone(), shape.clone(), values(count, salt as u64))
            })
            .collect();
        Self {
            tensors,
            steps_done: 3,
            metadata: None,
        }
    }

    /// Writes it to `path` and opens it as a checked file.
    fn write(&self, path: &Path) -> VerifiedFile {
        let mut builder = WeightsBuilder::new();
        for (name, shape, values) in &self.tensors {
            builder
                .add_f32(name.clone(), shape.clone(), values)
                .unwrap();
        }
        builder
            .add_f32("state:optimizer:moment", vec![2], &[9.0, 9.0])
            .unwrap();
        let entry = self.metadata.clone().unwrap_or_else(|| {
            format!(
                r#"{{"format":"easylabs-checkpoint","schema_version":1,"fingerprint":"f","total_steps":3,"steps_done":{},"generators":{{}}}}"#,
                self.steps_done
            )
        });
        builder.insert_metadata("easylabs", entry).unwrap();
        builder
            .write_file(
                path,
                WriteOptions { overwrite: false },
                &WeightLimits::unbounded(),
            )
            .unwrap();
        let sha256 = format!("{:x}", Sha256::digest(fs::read(path).unwrap()));
        verify_file(path, &sha256, None, u64::MAX).unwrap()
    }
}

/// The trainable tensors of the tiny graph.
fn tiny_parameters() -> Vec<(String, Vec<u64>)> {
    vec![
        ("emb/weight".to_owned(), vec![4, 2]),
        ("out/weight".to_owned(), vec![2, 4]),
        ("out/bias".to_owned(), vec![4]),
    ]
}

/// The trainable tensors of a model built like Llama, as the engine names them.
fn llama_parameters(facts: &LlamaFacts) -> Vec<(String, Vec<u64>)> {
    let (width, hidden) = (facts.width, facts.hidden);
    let shared = width / facts.heads * facts.kv_heads;
    let mut parameters = vec![("embed/weight".to_owned(), vec![facts.vocab, width])];
    for layer in 0..facts.layers {
        let mut add = |name: &str, shape: Vec<u64>| {
            parameters.push((format!("l{layer}_{name}"), shape));
        };
        add("norm1/gain", vec![width]);
        add("norm2/gain", vec![width]);
        add("attn/query", vec![width, width]);
        add("attn/key", vec![width, shared]);
        add("attn/value", vec![width, shared]);
        add("attn/out", vec![width, width]);
        if facts.attention_bias {
            add("attn/query_bias", vec![width]);
            add("attn/key_bias", vec![shared]);
            add("attn/value_bias", vec![shared]);
        }
        add("mlp/gate", vec![width, hidden]);
        add("mlp/up", vec![width, hidden]);
        add("mlp/down", vec![hidden, width]);
    }
    parameters.push(("norm/gain".to_owned(), vec![width]));
    if !facts.tied {
        parameters.push(("head/weight".to_owned(), vec![width, facts.vocab]));
    }
    parameters
}

fn llama(tied: bool, attention_bias: bool) -> LlamaFacts {
    LlamaFacts {
        vocab: 11,
        width: 8,
        layers: 2,
        heads: 4,
        kv_heads: 2,
        hidden: 12,
        context: 16,
        theta: 10_000.0,
        epsilon: 1e-5,
        tied,
        attention_bias,
    }
}

/// What an export is made from in a test.
struct Setup {
    graph: Graph,
    recipe: Recipe,
    engine: EngineInfo,
    limits: Limits,
    checkpoint: Checkpoint,
    time: Option<String>,
}

impl Setup {
    fn tiny() -> Self {
        Self::with(
            Graph::from_json(TINY_GRAPH.as_bytes()).unwrap(),
            Checkpoint::of(&tiny_parameters()),
        )
    }

    fn llama(facts: &LlamaFacts) -> Self {
        Self::with(
            facts.graph().unwrap(),
            Checkpoint::of(&llama_parameters(facts)),
        )
    }

    fn with(graph: Graph, checkpoint: Checkpoint) -> Self {
        Self {
            graph,
            recipe: Recipe::from_json(RECIPE.as_bytes()).unwrap(),
            engine: EngineInfo {
                name: "burn".to_owned(),
                version: "0.22.1".to_owned(),
            },
            limits: limits(),
            checkpoint,
            time: None,
        }
    }

    /// Exports into `target` with the checkpoint written into `scratch`.
    fn export_to(
        &self,
        scratch: &Scratch,
        target: &Path,
        places: &ExportPlaces,
    ) -> Result<(), ExportError> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = scratch.path(&format!(
            "checkpoint-{}.safetensors",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let recipe_fingerprint = self.recipe.fingerprint().unwrap();
        let request = ExportRequest {
            checkpoint: self.checkpoint.write(&path),
            step: 3,
            planned_steps: 3,
            finished: true,
            graph: &self.graph,
            recipe: &self.recipe,
            recipe_fingerprint: &recipe_fingerprint,
            dataset_fingerprint: "d",
            engine: &self.engine,
            exported_utc: self.time.clone(),
            limits: &self.limits,
        };
        export_model(target, "the export", places, request).map(drop)
    }

    /// Exports into `export` inside `scratch`.
    fn export(&self, scratch: &Scratch) -> Result<PathBuf, ExportError> {
        let target = scratch.path("export");
        self.export_to(scratch, &target, &ExportPlaces::default())?;
        Ok(target)
    }

    /// The trainable tensors the checkpoint holds, by name.
    fn parameters(&self) -> BTreeMap<String, Found> {
        self.checkpoint
            .tensors
            .iter()
            .map(|(name, shape, values)| {
                (
                    name.clone(),
                    Found {
                        shape: shape.clone(),
                        values: values.clone(),
                    },
                )
            })
            .collect()
    }
}

/// The `[rows, columns]` matrix `values` as `[columns, rows]`.
fn transposed(values: &[f32], rows: usize, columns: usize) -> Vec<f32> {
    (0..columns)
        .flat_map(|column| (0..rows).map(move |row| values[row * columns + column]))
        .collect()
}

/// The names of the entries of `folder`.
fn entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Reads every tensor of `model` through its interface as a source of weights.
fn read_all(model: &mut ExportedModel) -> BTreeMap<String, Found> {
    let mut found = BTreeMap::new();
    for name in model.names() {
        let info = model.info(&name).unwrap();
        assert_eq!(info.dtype, WeightDType::F32);
        let count: usize = info.shape.iter().product();
        let mut bytes = vec![0; count * 4];
        model.read(&name, &mut bytes).unwrap();
        let values = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        let shape = info.shape.iter().map(|length| *length as u64).collect();
        found.insert(name, Found { shape, values });
    }
    found
}

// ---------------------------------------------------------------------------------------
// The folder and the format.

#[test]
fn an_export_holds_its_files_and_the_weights_are_valid_safetensors() {
    let scratch = Scratch::new("files");
    let setup = Setup::tiny();
    let folder = setup.export(&scratch).unwrap();
    assert_eq!(
        entries(&folder),
        [README_FILE, DESCRIPTION_FILE, GRAPH_FILE, WEIGHTS_FILE]
    );
    let (tensors, metadata) = independent_read(&fs::read(folder.join(WEIGHTS_FILE)).unwrap());
    assert_eq!(
        tensors,
        setup.parameters(),
        "every trainable tensor, nothing else"
    );
    assert_eq!(metadata, BTreeMap::from([("format".into(), "pt".into())]));
    let graph = Graph::from_json(&fs::read(folder.join(GRAPH_FILE)).unwrap()).unwrap();
    assert_eq!(graph, setup.graph);
}

#[test]
fn the_description_records_every_file_with_its_checksum() {
    let scratch = Scratch::new("description");
    let setup = Setup::tiny();
    let folder = setup.export(&scratch).unwrap();
    let description: Value =
        serde_json::from_slice(&fs::read(folder.join(DESCRIPTION_FILE)).unwrap()).unwrap();
    assert_eq!(description["format"], "easylabs-export");
    assert_eq!(description["schema_version"], 1);
    assert_eq!(description["easylabs_version"], env!("CARGO_PKG_VERSION"));
    let files = description["files"].as_array().unwrap();
    let mut named = BTreeSet::new();
    for file in files {
        let name = file["name"].as_str().unwrap();
        let bytes = fs::read(folder.join(name)).unwrap();
        assert_eq!(file["bytes"], bytes.len() as u64, "{name}");
        assert_eq!(
            file["sha256"],
            format!("{:x}", Sha256::digest(&bytes)),
            "{name}"
        );
        named.insert(name.to_owned());
    }
    assert_eq!(
        named,
        BTreeSet::from([GRAPH_FILE.into(), README_FILE.into(), WEIGHTS_FILE.into()])
    );
    let weights = &description["weights"];
    assert_eq!(weights["naming"], "easylabs");
    assert_eq!(weights["dtype"], "F32");
    assert_eq!(weights["parameter_count"], 8 + 8 + 4);
    let names: Vec<&str> = weights["tensors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tensor| tensor["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["emb/weight", "out/bias", "out/weight"]);
    assert_eq!(
        description["model"]["graph_fingerprint"],
        setup.graph.fingerprint().unwrap()
    );
    let training = &description["training"];
    assert_eq!(training["step"], 3);
    assert_eq!(training["finished"], true);
    assert_eq!(training["optimizer"]["id"], "std.adamw");
    assert_eq!(training["seed"], 7);
    assert!(description.get("exported_utc").is_none());
}

#[test]
fn the_same_checkpoint_gives_the_same_bytes_and_the_time_is_recorded_only_when_asked() {
    let scratch = Scratch::new("same");
    let mut setup = Setup::tiny();
    let first = setup.export(&scratch).unwrap();
    let second = scratch.path("second");
    setup
        .export_to(&scratch, &second, &ExportPlaces::default())
        .unwrap();
    for name in entries(&first) {
        assert_eq!(
            fs::read(first.join(&name)).unwrap(),
            fs::read(second.join(&name)).unwrap(),
            "{name}"
        );
    }
    setup.time = Some("2026-12-20T10:11:12Z".to_owned());
    let timed = scratch.path("timed");
    setup
        .export_to(&scratch, &timed, &ExportPlaces::default())
        .unwrap();
    let text = fs::read_to_string(timed.join(DESCRIPTION_FILE)).unwrap();
    assert!(
        text.contains("\"exported_utc\": \"2026-12-20T10:11:12Z\""),
        "{text}"
    );
    for name in entries(&first) {
        let bytes = fs::read(first.join(&name)).unwrap();
        assert!(
            !String::from_utf8_lossy(&bytes).contains("2026-"),
            "{name} holds a date"
        );
    }
}

#[test]
fn the_readme_says_what_the_folder_holds() {
    let scratch = Scratch::new("readme");
    let folder = Setup::tiny().export(&scratch).unwrap();
    let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
    for part in [
        WEIGHTS_FILE,
        GRAPH_FILE,
        DESCRIPTION_FILE,
        "F32",
        "<block>/<name>",
    ] {
        assert!(readme.contains(part), "{part}: {readme}");
    }
    let scratch = Scratch::new("readme-llama");
    let folder = Setup::llama(&llama(true, false)).export(&scratch).unwrap();
    let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
    for part in [
        CONFIG_FILE,
        "transformers",
        "lm_head.weight",
        "[outputs, inputs]",
    ] {
        assert!(readme.contains(part), "{part}: {readme}");
    }
}

// ---------------------------------------------------------------------------------------
// Reading it back.

#[test]
fn an_export_reads_back_to_the_same_bits() {
    let scratch = Scratch::new("back");
    let setup = Setup::tiny();
    let folder = setup.export(&scratch).unwrap();
    let mut model = ExportedModel::open(&folder, &setup.limits).unwrap();
    assert_eq!(model.graph(), &setup.graph);
    assert!(model.config().is_none());
    let read = read_all(&mut model);
    let bits = |tensors: &BTreeMap<String, Found>| -> BTreeMap<String, Vec<u32>> {
        tensors
            .iter()
            .map(|(name, found)| {
                (
                    name.clone(),
                    found.values.iter().map(|v| v.to_bits()).collect(),
                )
            })
            .collect()
    };
    assert_eq!(bits(&read), bits(&setup.parameters()));
    let plan = model.plan();
    assert!(plan.keep_initial.is_empty());
    for binding in &plan.bindings {
        assert_eq!(binding.source, binding.parameter);
        assert_eq!(binding.layout, WeightLayout::Model);
    }
    assert_eq!(plan.bindings.len(), 3);
}

#[test]
fn a_model_built_like_llama_is_written_under_the_names_of_the_transformers_library() {
    for (tied, bias) in [(true, false), (false, true)] {
        let scratch = Scratch::new("llama");
        let facts = llama(tied, bias);
        let setup = Setup::llama(&facts);
        let folder = setup.export(&scratch).unwrap();
        let mut expected_files = vec![
            CONFIG_FILE,
            DESCRIPTION_FILE,
            GRAPH_FILE,
            README_FILE,
            WEIGHTS_FILE,
        ];
        expected_files.sort_unstable();
        assert_eq!(entries(&folder), expected_files);
        let (tensors, _) = independent_read(&fs::read(folder.join(WEIGHTS_FILE)).unwrap());
        let parameters = setup.parameters();
        let bindings = facts.bindings();
        assert_eq!(tensors.len(), bindings.len());
        for (name, parameter, layout) in &bindings {
            let stored = &tensors[name];
            let held = &parameters[parameter];
            match layout {
                WeightLayout::Model => assert_eq!(stored, held, "{name}"),
                WeightLayout::Transposed => {
                    let (rows, columns) = (held.shape[0] as usize, held.shape[1] as usize);
                    assert_eq!(stored.shape, [held.shape[1], held.shape[0]], "{name}");
                    assert_eq!(
                        stored.values,
                        transposed(&held.values, rows, columns),
                        "{name}"
                    );
                }
            }
        }
        // The table the head shares with the embedding is stored once.
        assert_eq!(tensors.contains_key("lm_head.weight"), !tied);
        assert_eq!(
            tensors
                .keys()
                .filter(|name| name.contains("embed_tokens"))
                .count(),
            1
        );
        let config: Value =
            serde_json::from_slice(&fs::read(folder.join(CONFIG_FILE)).unwrap()).unwrap();
        assert_eq!(config["tie_word_embeddings"], tied);
        assert_eq!(config["model_type"], if bias { "qwen2" } else { "llama" });
        assert_eq!(config["num_hidden_layers"], 2);
        assert_eq!(config["num_key_value_heads"], 2);
        assert_eq!(config["rms_norm_eps"], 1e-5);

        let mut model = ExportedModel::open(&folder, &setup.limits).unwrap();
        assert_eq!(model.description().weights.naming, Naming::Transformers);
        assert_eq!(model.description().model.llama.as_ref(), Some(&facts));
        let plan = model.plan();
        let mut planned: Vec<(String, String, WeightLayout)> = plan
            .bindings
            .iter()
            .map(|binding| {
                (
                    binding.source.clone(),
                    binding.parameter.clone(),
                    binding.layout,
                )
            })
            .collect();
        let mut expected = bindings.clone();
        planned.sort_by(|a, b| a.0.cmp(&b.0));
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(planned, expected);
        let read = read_all(&mut model);
        assert_eq!(read, tensors);
        for tensor in &model.description().weights.tensors {
            let layout = bindings
                .iter()
                .find(|(name, ..)| *name == tensor.name)
                .map(|(_, _, layout)| *layout)
                .unwrap();
            assert_eq!(
                tensor.layout == Layout::Transposed,
                layout == WeightLayout::Transposed
            );
        }
    }
}

#[test]
fn a_changed_file_of_an_export_is_refused() {
    for name in [WEIGHTS_FILE, GRAPH_FILE, README_FILE, CONFIG_FILE] {
        let scratch = Scratch::new("changed");
        let setup = Setup::llama(&llama(true, false));
        let folder = setup.export(&scratch).unwrap();
        let path = folder.join(name);
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 2;
        bytes[last] ^= 0x01;
        fs::write(&path, &bytes).unwrap();
        let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-046", "{name}: {error}");
        assert_eq!(
            error,
            ExportError::Changed {
                file: name.to_owned()
            }
        );
        // Longer by one byte is a change too.
        bytes[last] ^= 0x01;
        bytes.push(b' ');
        fs::write(&path, &bytes).unwrap();
        let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-046", "{name}: {error}");
    }
}

#[test]
fn an_export_with_a_missing_or_broken_part_is_refused() {
    let scratch = Scratch::new("broken");
    let setup = Setup::tiny();
    let folder = setup.export(&scratch).unwrap();
    let description = fs::read(folder.join(DESCRIPTION_FILE)).unwrap();

    fs::remove_file(folder.join(README_FILE)).unwrap();
    let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
    assert_eq!(error.code(), "EL-IR-311", "{error}");

    fs::write(folder.join(DESCRIPTION_FILE), b"{ not json").unwrap();
    let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-045", "{error}");

    // A description that names another weight file, or lists a file twice.
    let text = String::from_utf8(description).unwrap();
    for broken in [
        text.replacen("\"model.safetensors\"", "\"other.safetensors\"", 1),
        text.replacen("\"README.md\"", "\"graph.json\"", 1),
        text.replacen("\"easylabs-export\"", "\"something-else\"", 1),
        text.replacen(
            "\"naming\": \"easylabs\"",
            "\"naming\": \"transformers\"",
            1,
        ),
        text.replacen(
            "\"format\"",
            "\"format\": \"easylabs-export\", \"format\"",
            1,
        ),
    ] {
        assert_ne!(broken, text);
        fs::write(folder.join(DESCRIPTION_FILE), &broken).unwrap();
        let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-045", "{error}");
    }
    fs::remove_file(folder.join(DESCRIPTION_FILE)).unwrap();
    let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-045", "{error}");
}

// ---------------------------------------------------------------------------------------
// What is exported, and what not.

#[test]
fn a_number_that_is_not_finite_is_refused_and_nothing_is_left() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let scratch = Scratch::new("finite");
        let mut setup = Setup::tiny();
        setup.checkpoint.tensors[1].2[5] = bad;
        let error = setup.export(&scratch).unwrap_err();
        assert_eq!(
            error,
            ExportError::NotFinite {
                name: "out/weight".to_owned(),
                index: 5
            }
        );
        assert_eq!(error.code(), "EL-WEIGHTS-041");
        assert!(
            entries(&scratch.0)
                .iter()
                .all(|name| name.starts_with("checkpoint")),
            "{:?}",
            entries(&scratch.0)
        );
    }
}

#[test]
fn a_checkpoint_that_is_not_the_one_the_log_records_is_refused() {
    let scratch = Scratch::new("step");
    let mut setup = Setup::tiny();
    setup.checkpoint.steps_done = 2;
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(
        error,
        ExportError::CheckpointStep {
            recorded: 3,
            found: 2
        }
    );

    for entry in [
        "not json",
        r#"{"format":"other","schema_version":1,"fingerprint":"f","total_steps":3,"steps_done":3}"#,
        r#"{"format":"easylabs-checkpoint","schema_version":2,"fingerprint":"f","total_steps":3,"steps_done":3}"#,
        r#"{"format":"easylabs-checkpoint","schema_version":1,"fingerprint":"f","total_steps":4,"steps_done":3}"#,
        r#"{"format":"easylabs-checkpoint","schema_version":1,"total_steps":3,"steps_done":3}"#,
    ] {
        let scratch = Scratch::new("entry");
        let mut setup = Setup::tiny();
        setup.checkpoint.metadata = Some(entry.to_owned());
        let error = setup.export(&scratch).unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-038", "{entry}: {error}");
    }
}

#[test]
fn trainable_tensors_have_to_be_f32_and_within_the_profile() {
    // A tensor of another type.
    let scratch = Scratch::new("type");
    let setup = Setup::tiny();
    let path = scratch.path("i64.safetensors");
    let mut builder = WeightsBuilder::new();
    builder.add_i64("emb/weight", vec![2], &[1, 2]).unwrap();
    builder
        .insert_metadata(
            "easylabs",
            r#"{"format":"easylabs-checkpoint","schema_version":1,"fingerprint":"f","total_steps":3,"steps_done":3}"#,
        )
        .unwrap();
    builder
        .write_file(
            &path,
            WriteOptions { overwrite: false },
            &WeightLimits::unbounded(),
        )
        .unwrap();
    let sha256 = format!("{:x}", Sha256::digest(fs::read(&path).unwrap()));
    let recipe_fingerprint = setup.recipe.fingerprint().unwrap();
    let request = ExportRequest {
        checkpoint: verify_file(&path, &sha256, None, u64::MAX).unwrap(),
        step: 3,
        planned_steps: 3,
        finished: true,
        graph: &setup.graph,
        recipe: &setup.recipe,
        recipe_fingerprint: &recipe_fingerprint,
        dataset_fingerprint: "d",
        engine: &setup.engine,
        exported_utc: None,
        limits: &setup.limits,
    };
    let error = export_model(
        &scratch.path("out"),
        "out",
        &ExportPlaces::default(),
        request,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-040", "{error}");

    // More trainable numbers than the profile allows.
    let scratch = Scratch::new("many");
    let mut setup = Setup::tiny();
    setup.limits.training.max_parameters = 19;
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(
        error,
        ExportError::TooManyParameters {
            count: 20,
            limit: 19
        }
    );
    setup.limits.training.max_parameters = 20;
    setup.export(&scratch).unwrap();

    // More tensors than the profile allows to read.
    let scratch = Scratch::new("tensors");
    let mut setup = Setup::tiny();
    setup.limits.graph.max_nodes = 0;
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-010", "{error}");

    // A model without a trainable tensor.
    let scratch = Scratch::new("none");
    let setup = Setup::with(
        Graph::from_json(TINY_GRAPH.as_bytes()).unwrap(),
        Checkpoint::of(&[]),
    );
    assert_eq!(
        setup.export(&scratch).unwrap_err(),
        ExportError::NoParameters
    );
}

#[test]
fn a_graph_like_llama_with_other_tensors_is_refused() {
    let facts = llama(true, false);
    let scratch = Scratch::new("arch");
    let mut parameters = llama_parameters(&facts);
    parameters.push(("l0_attn/extra".to_owned(), vec![2]));
    let setup = Setup::with(facts.graph().unwrap(), Checkpoint::of(&parameters));
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-044", "{error}");

    let scratch = Scratch::new("arch-missing");
    let mut parameters = llama_parameters(&facts);
    parameters.retain(|(name, _)| name != "l1_mlp/down");
    let setup = Setup::with(facts.graph().unwrap(), Checkpoint::of(&parameters));
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-044", "{error}");
}

// ---------------------------------------------------------------------------------------
// The export folder.

#[test]
fn an_export_never_replaces_or_adds_to_anything() {
    let scratch = Scratch::new("exists");
    let setup = Setup::tiny();
    // A folder with a file in it.
    let full = scratch.path("full");
    fs::create_dir(&full).unwrap();
    fs::write(full.join("mine.txt"), b"keep me").unwrap();
    let error = setup
        .export_to(&scratch, &full, &ExportPlaces::default())
        .unwrap_err();
    assert_eq!(
        error,
        ExportError::TargetExists {
            shown: "the export".to_owned()
        }
    );
    assert_eq!(entries(&full), ["mine.txt"]);
    assert_eq!(fs::read(full.join("mine.txt")).unwrap(), b"keep me");
    // A file.
    let file = scratch.path("file");
    fs::write(&file, b"a file").unwrap();
    let error = setup
        .export_to(&scratch, &file, &ExportPlaces::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-030");
    assert_eq!(fs::read(&file).unwrap(), b"a file");
    // An earlier export.
    let first = setup.export(&scratch).unwrap();
    let before = fs::read(first.join(WEIGHTS_FILE)).unwrap();
    let error = setup.export(&scratch).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-030");
    assert_eq!(fs::read(first.join(WEIGHTS_FILE)).unwrap(), before);
    // An empty folder is taken.
    let empty = scratch.path("empty");
    fs::create_dir(&empty).unwrap();
    setup
        .export_to(&scratch, &empty, &ExportPlaces::default())
        .unwrap();
    assert_eq!(entries(&empty).len(), 4);
    // Nothing but the checkpoints and the folders above is left in the scratch folder.
    let left: Vec<String> = entries(&scratch.0)
        .into_iter()
        .filter(|name| !name.starts_with("checkpoint"))
        .collect();
    assert_eq!(left, ["empty", "export", "file", "full"]);
}

#[test]
fn a_path_that_breaks_a_rule_of_the_project_is_refused() {
    let scratch = Scratch::new("names");
    let setup = Setup::tiny();
    fs::create_dir(scratch.path("inner")).unwrap();
    for relative in [
        "inner/../escape",
        "NUL",
        "inner/con.txt",
        "COM1/export",
        "name.",
        "name ",
        "na<me",
        "PROGRA~1",
    ] {
        let error = setup
            .export_to(&scratch, &scratch.path(relative), &ExportPlaces::default())
            .unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-031", "{relative}: {error}");
    }
    let error = setup
        .export_to(
            &scratch,
            &scratch.path("missing/export"),
            &ExportPlaces::default(),
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-035", "{error}");
    #[cfg(windows)]
    {
        let error = setup
            .export_to(
                &scratch,
                Path::new(r"\\.\PhysicalDrive0"),
                &ExportPlaces::default(),
            )
            .unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-031", "{error}");
    }
    // Nothing was made.
    let left: Vec<String> = entries(&scratch.0)
        .into_iter()
        .filter(|name| !name.starts_with("checkpoint"))
        .collect();
    assert_eq!(left, ["inner"]);
    assert!(entries(&scratch.path("inner")).is_empty());
}

#[test]
fn an_export_goes_neither_into_the_project_nor_into_the_settings() {
    let scratch = Scratch::new("places");
    let setup = Setup::tiny();
    fs::create_dir_all(scratch.path("project/runs")).unwrap();
    fs::create_dir_all(scratch.path("settings")).unwrap();
    let places = ExportPlaces {
        project: Some(scratch.path("project")),
        settings: Some(scratch.path("settings")),
    };
    for (relative, code) in [
        ("project/export", "EL-WEIGHTS-033"),
        ("project/runs/export", "EL-WEIGHTS-033"),
        ("settings/export", "EL-WEIGHTS-034"),
    ] {
        let error = setup
            .export_to(&scratch, &scratch.path(relative), &places)
            .unwrap_err();
        assert_eq!(error.code(), code, "{relative}: {error}");
    }
    setup
        .export_to(&scratch, &scratch.path("beside"), &places)
        .unwrap();
}

#[test]
fn an_export_does_not_follow_a_link() {
    use easylabs_ir::test_links::{Link, link_folder, not_checked, remove_link};
    let scratch = Scratch::new("junction");
    let setup = Setup::tiny();
    fs::create_dir(scratch.path("elsewhere")).unwrap();
    // The export folder itself is a link: refused without going through it, so this runs the
    // same in a session that may not go through a link.
    link_folder(&scratch.path("link"), &scratch.path("elsewhere"));
    let error = setup
        .export_to(&scratch, &scratch.path("link"), &ExportPlaces::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-032", "{error}");
    assert!(entries(&scratch.path("elsewhere")).is_empty());
    // A link inside the project that leads elsewhere does not take an export into it.
    fs::create_dir_all(scratch.path("project")).unwrap();
    let out = link_folder(
        &scratch.0.join("project").join("out"),
        &scratch.path("project"),
    );
    let places = ExportPlaces {
        project: Some(scratch.path("project")),
        settings: None,
    };
    let error = setup
        .export_to(&scratch, &scratch.path("project/out/export"), &places)
        .unwrap_err();
    if out == Link::Followed {
        assert_eq!(error.code(), "EL-WEIGHTS-033", "{error}");
    } else {
        // The folder above the export cannot be reached at all here; the export is refused
        // all the same, but not for being inside the project.
        not_checked(
            "this session may not go through a link to a folder, so that an export reached \
             through one is refused for being inside the project is not shown; that it is \
             refused is checked",
        );
    }
    assert_eq!(entries(&scratch.path("project")), ["out"]);
    remove_link(&scratch.path("link"));
    remove_link(&scratch.0.join("project").join("out"));
}

/// What the file `name` of an export says in words, in lower case: all of it, or the header of a
/// file of numbers. The numbers themselves can spell anything by chance.
fn words_of(name: &str, bytes: &[u8]) -> String {
    let words = if name.ends_with(".safetensors") {
        let (length, rest) = bytes.split_first_chunk().unwrap();
        &rest[..usize::try_from(u64::from_le_bytes(*length)).unwrap()]
    } else {
        bytes
    };
    std::str::from_utf8(words).unwrap().to_lowercase()
}

#[test]
fn nothing_in_an_export_names_the_machine_or_the_person() {
    let keyword = "QZXKENNWORT7731";
    let scratch = Scratch::new(&format!("private-{keyword}"));
    for setup in [Setup::tiny(), Setup::llama(&llama(false, true))] {
        let target = scratch.path(&format!("export-{keyword}-{}", setup.graph.nodes.len()));
        setup
            .export_to(&scratch, &target, &ExportPlaces::default())
            .unwrap();
        let mut forbidden = vec![
            keyword.to_owned(),
            scratch.0.display().to_string(),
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
        for name in entries(&target) {
            let text = words_of(&name, &fs::read(target.join(&name)).unwrap());
            for word in &forbidden {
                assert!(
                    !text.contains(&word.to_lowercase()),
                    "{name} holds \"{word}\""
                );
            }
            assert!(
                !text.contains(":\\") && !text.contains("/users/"),
                "{name} holds a path"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------
// The bytes of an export without an adapter.

/// The SHA-256 checksum of every file of the export in `folder`, by name. The version of
/// EasyLabs, which the README and the description state, is left out of both, and so are the
/// size and checksum of the README in the description, which follow from it.
fn checksums_without_the_version(folder: &Path) -> BTreeMap<String, String> {
    let version = env!("CARGO_PKG_VERSION");
    let readme = fs::read(folder.join(README_FILE)).unwrap();
    let readme_sha256 = format!("{:x}", Sha256::digest(&readme));
    entries(folder)
        .into_iter()
        .map(|name| {
            let mut bytes = fs::read(folder.join(&name)).unwrap();
            if name == README_FILE || name == DESCRIPTION_FILE {
                bytes = String::from_utf8(bytes)
                    .unwrap()
                    .replace(&format!("EasyLabs {version}"), "EasyLabs <version>")
                    .replace(
                        &format!("\"easylabs_version\": \"{version}\""),
                        "\"easylabs_version\": \"<version>\"",
                    )
                    .replace(&readme_sha256, "<checksum>")
                    .replace(
                        &format!("\"bytes\": {},", readme.len()),
                        "\"bytes\": <size>,",
                    )
                    .into_bytes();
            }
            (name, format!("{:x}", Sha256::digest(&bytes)))
        })
        .collect()
}

/// The checksums of three exports, measured before exports knew adapters.
const BYTES_WITHOUT_AN_ADAPTER: [(&str, &str, &str); 14] = [
    (
        "tiny",
        "README.md",
        "b17e696ff2896bd618d84b4a894ca5f20032eb1c22f256d0ee13745ce8eb5119",
    ),
    (
        "tiny",
        "easylabs-export.json",
        "96af6b18bd854e3101f61a370ea8fca74fd96ea00576038d197ad2fea91d32b0",
    ),
    (
        "tiny",
        "graph.json",
        "e51e9836ce76b4cc1486fe159dcd4f120c9df606d1c1336d2e4a9487b615cefa",
    ),
    (
        "tiny",
        "model.safetensors",
        "9985cb3a6dd71369bf65f5503c798a71c1e13d954c53760d243542a8f3609224",
    ),
    (
        "llama",
        "README.md",
        "c689cca2eac71982ae59082ced1bcfb962e4df02403ba48baa2fb817c0df4bce",
    ),
    (
        "llama",
        "config.json",
        "3d6f75dca178f3196dcab4f90ebb34b4e30ff96f20486a61f181e942796b4f55",
    ),
    (
        "llama",
        "easylabs-export.json",
        "411eaaeaa888f5724e0a4aea7fa731403d25f3f55ba14c755ff82ef35a57a76c",
    ),
    (
        "llama",
        "graph.json",
        "cf32c7b538b15cd0104ec1799213cdaec10290ed698a790705e77c8352d38bf4",
    ),
    (
        "llama",
        "model.safetensors",
        "dcce15270748f6479a463cc023f1efdc38281f7e11e64bc216c73773b692816a",
    ),
    (
        "llama-bias",
        "README.md",
        "5fb39858700c76feeac9a5e6c222c2a724e63ab77c8eddab48944d56643ace38",
    ),
    (
        "llama-bias",
        "config.json",
        "330f772276bfd4ca91670267324ebe7a8cff125c9ef1e58faacc2c425adb4aef",
    ),
    (
        "llama-bias",
        "easylabs-export.json",
        "85687b0b38f6123267631176ed56c812df78bd00f79f47524a89415d7dfa4218",
    ),
    (
        "llama-bias",
        "graph.json",
        "71d76228fa2b56e447f3f71272971d0b2d506562dcb7042728c82390de16dec0",
    ),
    (
        "llama-bias",
        "model.safetensors",
        "b10346b69fba1eadfb93bc20be0d4edd851e5e826ce335a06e8f40a9552086b5",
    ),
];

#[test]
fn an_export_without_an_adapter_keeps_its_bytes() {
    let scratch = Scratch::new("bytes");
    let mut found = Vec::new();
    for (name, setup) in [
        ("tiny", Setup::tiny()),
        ("llama", Setup::llama(&llama(true, false))),
        ("llama-bias", Setup::llama(&llama(false, true))),
    ] {
        let target = scratch.path(name);
        setup
            .export_to(&scratch, &target, &ExportPlaces::default())
            .unwrap();
        for (file, sum) in checksums_without_the_version(&target) {
            found.push((name, file, sum));
        }
    }
    let found: Vec<(&str, &str, &str)> = found
        .iter()
        .map(|(name, file, sum)| (*name, file.as_str(), sum.as_str()))
        .collect();
    assert_eq!(found, BYTES_WITHOUT_AN_ADAPTER);
}

// ---------------------------------------------------------------------------------------
// A model that was trained through an adapter.

/// The adapter of the tiny model as its recipe asks for it: rank 1, alpha 2.
const ADAPTER: &str = r#"{"rank":1,"alpha":2.0,"targets":[{"tensor":"out/weight"}]}"#;

/// The tiny model with a checkpoint that holds an adapter of the matrix of its head.
fn adapted_tiny() -> Setup {
    let mut setup = Setup::tiny();
    setup.recipe.adapter = Some(serde_json::from_str(ADAPTER).unwrap());
    setup.checkpoint.tensors.extend([
        ("lora:out/weight:a".to_owned(), vec![2, 1], vec![0.5, -1.25]),
        (
            "lora:out/weight:b".to_owned(),
            vec![1, 4],
            vec![0.1, -0.2, 0.3, 0.7],
        ),
    ]);
    setup
}

/// A tied model like Llama with an adapter of rank 1, alpha 0.5, of one query matrix.
fn adapted_llama() -> Setup {
    let mut setup = Setup::llama(&llama(true, false));
    setup.recipe.adapter = Some(
        serde_json::from_str(r#"{"rank":1,"alpha":0.5,"targets":[{"tensor":"l0_attn/query"}]}"#)
            .unwrap(),
    );
    setup.checkpoint.tensors.extend([
        ("lora:l0_attn/query:a".to_owned(), vec![8, 1], values(8, 1)),
        ("lora:l0_attn/query:b".to_owned(), vec![1, 8], values(8, 2)),
    ]);
    setup
}

#[test]
fn a_checkpoint_with_an_adapter_is_not_exported_as_if_it_had_none() {
    // Whether the recipe names the adapter or not makes no difference.
    let mut unnamed = adapted_tiny();
    unnamed.recipe.adapter = None;
    for (name, setup) in [
        ("tiny", adapted_tiny()),
        ("unnamed", unnamed),
        ("llama", adapted_llama()),
    ] {
        let scratch = Scratch::new("adapter-alone");
        let code = setup.export(&scratch).map_err(|error| error.code());
        assert_eq!(code, Err("EL-WEIGHTS-049"), "{name}");
        assert!(!scratch.path("export").exists());
    }
}

/// The weights of a model as the engine gives them with the adapter merged in, and the
/// adapter file of the same checkpoint.
struct Merged {
    tensors: Vec<(String, Vec<u64>, Vec<f32>)>,
    file: Vec<(String, Vec<u64>, Vec<f32>)>,
    entry: Value,
    /// Another entry in the header of the adapter file.
    extra: Option<(String, String)>,
}

/// Any tensor of `tensors` by its name.
fn tensor_mut<'a>(
    tensors: &'a mut [(String, Vec<u64>, Vec<f32>)],
    name: &str,
) -> &'a mut (String, Vec<u64>, Vec<f32>) {
    tensors.iter_mut().find(|tensor| tensor.0 == name).unwrap()
}

impl Merged {
    /// What the engine gives for the checkpoint of `setup`.
    fn of(setup: &Setup) -> Self {
        let spec = setup.recipe.adapter.clone().unwrap();
        let scale = (spec.alpha / f64::from(spec.rank)) as f32;
        let (file, mut tensors): (Vec<_>, Vec<_>) = setup
            .checkpoint
            .tensors
            .iter()
            .cloned()
            .partition(|(name, _, _)| name.starts_with("lora:"));
        let mut adapted = Vec::new();
        for (name, shape, values) in &mut tensors {
            let part = |end: &str| {
                file.iter()
                    .find(|(part, _, _)| *part == format!("lora:{name}:{end}"))
                    .map(|(_, _, values)| values)
            };
            let (Some(down), Some(up)) = (part("a"), part("b")) else {
                continue;
            };
            let columns = shape[1] as usize;
            for (index, value) in values.iter_mut().enumerate() {
                *value += scale * (down[index / columns] * up[index % columns]);
            }
            adapted.push(serde_json::json!({ "tensor": name, "shape": shape }));
        }
        let entry = serde_json::json!({
            "format": "easylabs-adapter",
            "schema_version": 2,
            "adapter": spec,
            "adapted": adapted,
            "graph": "1".repeat(64),
            "base": "2".repeat(64),
        });
        Self {
            tensors,
            file,
            entry,
            extra: None,
        }
    }

    /// Writes both files into `scratch` and opens them checked.
    fn write(&self, scratch: &Scratch, with_file: bool) -> MergedModel {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let write =
            |name: &str, tensors: &[(String, Vec<u64>, Vec<f32>)], entries: &[(String, String)]| {
                let mut builder = WeightsBuilder::new();
                for (name, shape, values) in tensors {
                    builder
                        .add_f32(name.clone(), shape.clone(), values)
                        .unwrap();
                }
                for (key, value) in entries {
                    builder.insert_metadata(key.clone(), value.clone()).unwrap();
                }
                let path = scratch.path(&format!("{name}-{number}.safetensors"));
                builder
                    .write_file(
                        &path,
                        WriteOptions { overwrite: false },
                        &WeightLimits::unbounded(),
                    )
                    .unwrap();
                let sha256 = format!("{:x}", Sha256::digest(fs::read(&path).unwrap()));
                verify_file(&path, &sha256, None, u64::MAX).unwrap()
            };
        // What the worker may note in the header of its own file stays out of the export.
        let note = [("note".to_owned(), "kept-out-of-the-export".to_owned())];
        let mut entries = vec![("easylabs".to_owned(), self.entry.to_string())];
        entries.extend(self.extra.clone());
        MergedModel {
            weights: write("merged", &self.tensors, &note),
            adapter: with_file.then(|| write("adapter", &self.file, &entries)),
        }
    }

    /// Exports `setup` with these weights into the folder `name` of `scratch`.
    fn export(
        &self,
        setup: &Setup,
        scratch: &Scratch,
        name: &str,
        with_file: bool,
    ) -> Result<(PathBuf, ExportReport), ExportError> {
        let target = scratch.path(name);
        let recipe_fingerprint = setup.recipe.fingerprint().unwrap();
        let request = ExportRequest {
            checkpoint: setup
                .checkpoint
                .write(&scratch.path(&format!("{name}-checkpoint.safetensors"))),
            step: 3,
            planned_steps: 3,
            finished: true,
            graph: &setup.graph,
            recipe: &setup.recipe,
            recipe_fingerprint: &recipe_fingerprint,
            dataset_fingerprint: "d",
            engine: &setup.engine,
            exported_utc: None,
            limits: &setup.limits,
        };
        let report = export_merged_model(
            &target,
            "the export",
            &ExportPlaces::default(),
            request,
            self.write(scratch, with_file),
        )?;
        Ok((target, report))
    }
}

#[test]
fn an_export_with_an_adapter_holds_the_merged_model_and_the_adapter_file() {
    for (setup, matrix, numbers) in [
        (adapted_tiny(), "out/weight", 2 + 4),
        (adapted_llama(), "l0_attn/query", 8 + 8),
    ] {
        let scratch = Scratch::new("adapter");
        let merged = Merged::of(&setup);
        let (folder, report) = merged.export(&setup, &scratch, "export", true).unwrap();
        let mut expected = vec![README_FILE, ADAPTER_FILE];
        let llama = report.description.model.llama.is_some();
        if llama {
            expected.push(CONFIG_FILE);
        }
        expected.extend([DESCRIPTION_FILE, GRAPH_FILE, WEIGHTS_FILE]);
        assert_eq!(entries(&folder), expected);

        // The adapter file is a copy, byte for byte, and its checksum is in the report.
        let copy = fs::read(folder.join(ADAPTER_FILE)).unwrap();
        let sha256 = format!("{:x}", Sha256::digest(&copy));
        let original = merged.write(&scratch, true).adapter.unwrap();
        assert_eq!(sha256, original.sha256());
        let recorded = report
            .description
            .files
            .iter()
            .find(|file| file.name == ADAPTER_FILE)
            .unwrap();
        assert_eq!(recorded.sha256, sha256);
        assert_eq!(recorded.bytes, copy.len() as u64);

        // The description says what was merged in.
        let adapter = report.description.adapter.as_ref().unwrap();
        let spec = setup.recipe.adapter.as_ref().unwrap();
        assert_eq!(adapter.file.as_deref(), Some(ADAPTER_FILE));
        assert_eq!((adapter.rank, adapter.alpha), (spec.rank, spec.alpha));
        assert_eq!(adapter.targets, spec.targets);
        assert_eq!(adapter.matrices.len(), 1);
        assert_eq!(adapter.matrices[0].tensor, matrix);
        assert_eq!(adapter.parameter_count, numbers);
        let before: Vec<Value> = setup
            .parameters()
            .iter()
            .filter(|(name, _)| !name.starts_with("lora:"))
            .map(|(name, found)| {
                let bytes: Vec<u8> = found.values.iter().flat_map(|v| v.to_le_bytes()).collect();
                let sha256 = format!("{:x}", Sha256::digest(&bytes));
                serde_json::json!({ "name": name, "shape": found.shape, "sha256": sha256 })
            })
            .collect();
        assert_eq!(
            adapter.base_sha256,
            easylabs_ir::fingerprint_json(&Value::Array(before))
        );

        // The weights are the merged ones and nothing else, and read back so.
        let bytes = fs::read(folder.join(WEIGHTS_FILE)).unwrap();
        let (tensors, metadata) = independent_read(&bytes);
        assert_eq!(metadata, BTreeMap::from([("format".into(), "pt".into())]));
        assert_eq!(tensors.len(), merged.tensors.len());
        for listed in &report.description.weights.tensors {
            let (_, shape, values) = merged
                .tensors
                .iter()
                .find(|tensor| tensor.0 == listed.parameter)
                .unwrap();
            let values = match listed.layout {
                Layout::Model => values.clone(),
                Layout::Transposed => transposed(values, shape[0] as usize, shape[1] as usize),
            };
            assert_eq!(tensors[&listed.name].values, values, "{}", listed.name);
        }
        let model = ExportedModel::open(&folder, &setup.limits).unwrap();
        assert_eq!(model.description(), &report.description);
        assert_eq!(model.names().len(), merged.tensors.len());
    }
}

#[test]
fn an_export_with_an_adapter_can_leave_the_adapter_file_out() {
    let scratch = Scratch::new("adapter-without-file");
    let setup = adapted_tiny();
    let (folder, report) = Merged::of(&setup)
        .export(&setup, &scratch, "export", false)
        .unwrap();
    assert_eq!(
        entries(&folder),
        [README_FILE, DESCRIPTION_FILE, GRAPH_FILE, WEIGHTS_FILE]
    );
    let adapter = report.description.adapter.as_ref().unwrap();
    assert_eq!((adapter.file.as_ref(), adapter.rank), (None, 1));
    let model = ExportedModel::open(&folder, &setup.limits).unwrap();
    assert_eq!(model.description(), &report.description);
    let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
    assert!(!readme.contains(ADAPTER_FILE), "{readme}");
    assert!(readme.contains("is not part of this folder"), "{readme}");
    assert!(readme.contains("liegt diesem Ordner nicht bei"), "{readme}");
}

#[test]
fn the_readme_of_an_export_with_an_adapter_explains_it_in_both_languages() {
    for setup in [adapted_tiny(), adapted_llama()] {
        let scratch = Scratch::new("adapter-readme");
        let (folder, report) = Merged::of(&setup)
            .export(&setup, &scratch, "export", true)
            .unwrap();
        let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
        let (english, german) = readme.split_once("\n---\n").unwrap();
        assert!(english.starts_with("# Model exported from EasyLabs\n"));
        assert!(german.contains("# Aus EasyLabs exportiertes Modell\n"));
        assert!(english.contains("would count twice"), "{english}");
        assert!(german.contains("doppelt zählen"), "{german}");
        let adapter = report.description.adapter.as_ref().unwrap();
        let alpha = format!("alpha = {}.", adapter.alpha);
        for text in [english, german] {
            // Every file of the folder is explained, and the adapter with its numbers.
            for name in entries(&folder) {
                assert!(text.contains(&format!("- `{name}`: ")), "{name}: {text}");
            }
            for part in ["LoRA", "A · B", &alpha, &adapter.base_sha256] {
                assert!(text.contains(part), "{part}: {text}");
            }
            assert_eq!(text.matches("\n## ").count(), 4, "{text}");
            assert!(!text.contains("\n\n\n"), "{text}");
        }
    }
}

#[test]
fn weights_that_are_not_the_merged_model_of_the_checkpoint_are_refused() {
    type Change = fn(&mut Merged);
    let changes: [(&str, Change, &str); 7] = [
        (
            "not merged at all",
            |merged| {
                let before = Merged::of(&adapted_tiny());
                let (down, up) = (&before.file[0].2, &before.file[1].2);
                let weight = &mut tensor_mut(&mut merged.tensors, "out/weight").2;
                for (index, value) in weight.iter_mut().enumerate() {
                    *value -= 2.0 * down[index / 4] * up[index % 4];
                }
            },
            "EL-WEIGHTS-051",
        ),
        (
            "one adapted number off",
            |merged| tensor_mut(&mut merged.tensors, "out/weight").2[5] += 1e-3,
            "EL-WEIGHTS-051",
        ),
        (
            "a tensor changed the adapter leaves alone",
            |merged| {
                let value = &mut tensor_mut(&mut merged.tensors, "emb/weight").2[3];
                *value = f32::from_bits(value.to_bits() + 1);
            },
            "EL-WEIGHTS-051",
        ),
        (
            "a tensor missing",
            |merged| merged.tensors.retain(|tensor| tensor.0 != "out/bias"),
            "EL-WEIGHTS-051",
        ),
        (
            "the adapter next to the weights",
            |merged| merged.tensors.extend(merged.file.clone()),
            "EL-WEIGHTS-051",
        ),
        (
            "another shape",
            |merged| tensor_mut(&mut merged.tensors, "emb/weight").1 = vec![2, 4],
            "EL-WEIGHTS-051",
        ),
        (
            "a number that is not finite",
            |merged| tensor_mut(&mut merged.tensors, "out/weight").2[2] = f32::NAN,
            "EL-WEIGHTS-041",
        ),
    ];
    let setup = adapted_tiny();
    for (what, change, code) in changes {
        let scratch = Scratch::new("adapter-weights");
        let mut merged = Merged::of(&setup);
        change(&mut merged);
        let result = merged.export(&setup, &scratch, "export", true);
        assert_eq!(result.map_err(|e| e.code()).err(), Some(code), "{what}");
        assert!(!scratch.path("export").exists(), "{what}");
    }
}

#[test]
fn merged_weights_need_an_adapter_in_the_recipe_and_in_the_checkpoint() {
    let merged = Merged::of(&adapted_tiny());
    let mut asked = Setup::tiny();
    asked.recipe.adapter = adapted_tiny().recipe.adapter;
    let mut not_asked = adapted_tiny();
    not_asked.recipe.adapter = None;
    let mut half = adapted_tiny();
    half.checkpoint.tensors.pop();
    let mut other_rank = adapted_tiny();
    other_rank.recipe.adapter.as_mut().unwrap().rank = 2;
    let mut elsewhere = adapted_tiny();
    for tensor in &mut elsewhere.checkpoint.tensors {
        tensor.0 = tensor.0.replace("lora:out/", "lora:gone/");
    }
    for (what, setup, code) in [
        ("no adapter at all", Setup::tiny(), "EL-WEIGHTS-050"),
        ("only in the recipe", asked, "EL-WEIGHTS-050"),
        ("only in the checkpoint", not_asked, "EL-WEIGHTS-038"),
        ("half an adapter", half, "EL-WEIGHTS-038"),
        ("another rank", other_rank, "EL-WEIGHTS-038"),
        ("of a matrix that is not there", elsewhere, "EL-WEIGHTS-038"),
    ] {
        let scratch = Scratch::new("adapter-needed");
        let result = merged.export(&setup, &scratch, "export", false);
        assert_eq!(result.map_err(|e| e.code()).err(), Some(code), "{what}");
        assert!(!scratch.path("export").exists(), "{what}");
    }
}

#[test]
fn an_adapter_file_of_another_adapter_is_refused() {
    type Change = fn(&mut Merged);
    let changes: [(&str, Change); 10] = [
        ("other numbers", |merged| merged.file[0].2[1] += 1.0),
        ("a tensor missing", |merged| {
            merged.file.pop();
        }),
        ("the model as well", |merged| {
            merged.file.push(merged.tensors[0].clone());
        }),
        ("a checkpoint", |merged| {
            merged.entry["format"] = "easylabs-checkpoint".into();
        }),
        ("an older version", |merged| {
            merged.entry["schema_version"] = 1.into();
        }),
        ("another scale", |merged| {
            merged.entry["adapter"]["alpha"] = 3.0.into();
        }),
        ("other targets", |merged| {
            merged.entry["adapter"]["targets"][0]["tensor"] = "*/weight".into();
        }),
        ("another matrix", |merged| {
            merged.entry["adapted"][0]["tensor"] = "emb/weight".into();
        }),
        ("no model named", |merged| {
            merged.entry["base"] = "C:\\Users\\someone".into();
        }),
        ("a note in the header", |merged| {
            merged.extra = Some(("note".to_owned(), "C:\\Users\\someone".to_owned()));
        }),
    ];
    let setup = adapted_tiny();
    for (what, change) in changes {
        let scratch = Scratch::new("adapter-file");
        let mut merged = Merged::of(&setup);
        change(&mut merged);
        let error = merged.export(&setup, &scratch, "export", true).unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-052", "{what}: {error}");
        assert!(!error.to_string().contains("someone"), "{what}: {error}");
        assert!(!scratch.path("export").exists(), "{what}");
    }
}

/// Changes the description of the export in `folder`.
fn change_description(folder: &Path, change: impl FnOnce(&mut Value)) {
    let path = folder.join(DESCRIPTION_FILE);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

#[test]
fn an_export_whose_adapter_does_not_fit_is_not_read_back() {
    type Change = fn(&Path);
    let changes: [(&str, Change, &str); 8] = [
        (
            "the file changed",
            |folder| {
                let path = folder.join(ADAPTER_FILE);
                let mut bytes = fs::read(&path).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                fs::write(&path, bytes).unwrap();
            },
            "EL-WEIGHTS-046",
        ),
        (
            "the file missing",
            |folder| fs::remove_file(folder.join(ADAPTER_FILE)).unwrap(),
            "EL-IR-311",
        ),
        (
            "a file not recorded",
            |folder| {
                change_description(folder, |value| {
                    value["adapter"].as_object_mut().unwrap().remove("file");
                });
            },
            "EL-WEIGHTS-045",
        ),
        (
            "another file named",
            |folder| {
                change_description(folder, |value| value["adapter"]["file"] = "../a".into());
            },
            "EL-WEIGHTS-045",
        ),
        (
            "no adapter described",
            |folder| {
                change_description(folder, |value| {
                    value.as_object_mut().unwrap().remove("adapter");
                });
            },
            "EL-WEIGHTS-045",
        ),
        (
            "a matrix the model does not have",
            |folder| {
                change_description(folder, |value| {
                    value["adapter"]["matrices"][0]["tensor"] = "gone/weight".into();
                });
            },
            "EL-WEIGHTS-045",
        ),
        (
            "another count",
            |folder| {
                change_description(folder, |value| {
                    value["adapter"]["parameter_count"] = 7.into();
                });
            },
            "EL-WEIGHTS-045",
        ),
        (
            "another scale than the file has",
            |folder| {
                change_description(folder, |value| value["adapter"]["alpha"] = 9.0.into());
            },
            "EL-WEIGHTS-047",
        ),
    ];
    let scratch = Scratch::new("adapter-back");
    let setup = adapted_tiny();
    for (index, (what, change, code)) in changes.into_iter().enumerate() {
        let (folder, _) = Merged::of(&setup)
            .export(&setup, &scratch, &format!("export-{index}"), true)
            .unwrap();
        change(&folder);
        let error = ExportedModel::open(&folder, &setup.limits).unwrap_err();
        assert_eq!(error.code(), code, "{what}: {error}");
    }
}

#[test]
fn the_same_adapted_model_gives_the_same_bytes() {
    let scratch = Scratch::new("adapter-same");
    let setup = adapted_llama();
    let merged = Merged::of(&setup);
    let (first, _) = merged.export(&setup, &scratch, "first", true).unwrap();
    let (second, _) = merged.export(&setup, &scratch, "second", true).unwrap();
    for name in entries(&first) {
        assert_eq!(
            fs::read(first.join(&name)).unwrap(),
            fs::read(second.join(&name)).unwrap(),
            "{name}"
        );
    }
}
