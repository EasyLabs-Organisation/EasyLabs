//! Helpers shared by the integration tests.
#![allow(dead_code)]

pub mod generators;

use easylabs_api::{CompileRequest, Engine, EngineError, Registry, Session, StepReport};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{DatasetFormat, Hardware, Language, Limits, ParamValue, SafetyProfile};
use easylabs_std::{
    Batches, Library, SampleData, Template, batch_types, register_example_formulas,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// The limits of the learning profile, the profile of a new project, on a machine with
/// 8 GiB of memory. Every template has to fit them.
pub fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 })
}

/// The library of this crate.
pub fn library() -> Library {
    Library::load().unwrap()
}

/// The whole number `param` of the first node of the block `block` in the graph of
/// `template`.
pub fn graph_number(template: &Template, block: &str, param: &str) -> i64 {
    let id = template.id();
    let node = template
        .graph()
        .nodes
        .iter()
        .find(|node| node.block.as_str() == block)
        .unwrap_or_else(|| panic!("{id} has no {block}"));
    match node.params.get(param) {
        Some(ParamValue::Int(value)) => *value,
        other => panic!("{id}: {block}.{param} is {other:?}"),
    }
}

/// Every template with English, and with German as well if a project in German gets other files
/// than one in English: whoever goes through this list has seen every file that is built in.
pub fn in_each_language(library: &Library) -> Vec<(&Template, Language)> {
    library
        .templates()
        .iter()
        .flat_map(|template| {
            let other = template.files(Language::De) != template.files(Language::En);
            std::iter::once(Language::En)
                .chain(other.then_some(Language::De))
                .map(move |language| (template, language))
        })
        .collect()
}

/// The bytes of the split `split` of `template`, as a project in `language` gets them.
pub fn split_bytes(template: &Template, language: Language, split: &str) -> &'static [u8] {
    let path = &template
        .dataset(language)
        .splits
        .iter()
        .find(|candidate| candidate.name == split)
        .unwrap_or_else(|| panic!("{} has no split {split}", template.id()))
        .file;
    template
        .files(language)
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{}: {path} is missing", template.id()))
        .bytes
}

/// The examples of the split `split` of any template, as a project in `language` gets them.
/// Plain text is cut from its start into pieces as long as the context of the model and the
/// byte that follows: every byte is an id, and the target is the byte after it.
pub fn examples(template: &Template, language: Language, split: &str) -> SampleData {
    if template.dataset(language).format != DatasetFormat::Text {
        return template.sample_data(split).unwrap();
    }
    let context = graph_number(template, "std.input_ids", "context") as usize;
    let lines: String = split_bytes(template, language, split)
        .chunks_exact(context + 1)
        .map(|piece| {
            let (ids, target) = (&piece[..context], &piece[1..]);
            format!("{{\"ids\":{ids:?},\"target\":{target:?}}}\n")
        })
        .collect();
    SampleData::from_json_lines(lines.as_bytes()).unwrap()
}

/// The standard blocks of the engine and the example formulas of this crate.
pub fn registry() -> Registry {
    let mut registry = standard_registry().unwrap();
    register_example_formulas(&mut registry, &limits().formula).unwrap();
    registry
}

/// Prepares a session on the processor for the recipe of `template`, as it is written.
pub fn compile(template: &Template, registry: &Registry) -> Result<Box<dyn Session>, EngineError> {
    let recipe = template.recipe();
    let limits = limits();
    BurnEngine::new().compile(&CompileRequest {
        graph: template.graph(),
        registry,
        limits: &limits,
        batch: &batch_types(),
        loss: &recipe.loss,
        optimizer: &recipe.optimizer,
        schedule: &recipe.schedule,
        total_steps: recipe.steps,
        device: recipe.device,
        seed: recipe.seed,
    })
}

/// The first `steps` steps of the recipe of `template` on the training data of a project in
/// `language`.
pub fn train(
    template: &Template,
    language: Language,
    registry: &Registry,
    steps: u64,
) -> Vec<StepReport> {
    let mut session = compile(template, registry).unwrap();
    let data = examples(template, language, "train");
    let recipe = template.recipe();
    let batches = Batches::new(&data, recipe.batch as usize, recipe.seed).unwrap();
    (0..steps)
        .map(|step| {
            let batch = batches.batch(step).unwrap();
            session
                .train_step(&batch)
                .unwrap_or_else(|error| panic!("{}: step {step}: {error}", template.id()))
        })
        .collect()
}

/// A fresh, empty folder for one test; it is removed when the value is dropped.
pub struct Scratch {
    folder: PathBuf,
}

impl Scratch {
    /// A folder for the test called `test`.
    pub fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-std-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    /// The path of `name` inside the folder.
    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// The names of everything directly inside the folder, sorted.
    pub fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}
