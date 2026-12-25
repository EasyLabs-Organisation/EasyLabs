//! Weights from outside EasyLabs: a model written out the way published models store their
//! weights comes back bit for bit, and every plan that does not fit the model or the
//! source is refused before the session changes.

mod common;

use common::{Setup, Task, bits, parameters_of, train};
use easylabs_api::{
    EngineError, Session, WeightBinding, WeightDType, WeightInfo, WeightLayout, WeightMap,
    WeightPlan, WeightSource,
};
use easylabs_ir::Graph;
use std::collections::BTreeMap;

/// A small model whose two inner matrices are square, `[8, 8]`: a missing transposition
/// would fit their shape.
fn square() -> Setup {
    let graph = br#"{
      "schema_version": 1,
      "name": "square",
      "nodes": [
        { "id": "ids", "block": "std.input_ids", "params": { "vocab": 32, "context": 16 } },
        { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
          "params": { "vocab": 32, "width": 8 } },
        { "id": "l1", "block": "std.linear", "inputs": { "x": { "node": "emb", "port": "out" } },
          "params": { "width": 8 } },
        { "id": "act", "block": "std.gelu", "inputs": { "x": { "node": "l1", "port": "out" } } },
        { "id": "l2", "block": "std.linear", "inputs": { "x": { "node": "act", "port": "out" } },
          "params": { "width": 8 } },
        { "id": "out", "block": "std.head", "inputs": { "x": { "node": "l2", "port": "out" } },
          "params": { "vocab": 32 } }
      ],
      "outputs": [ { "node": "out", "port": "out" } ]
    }"#;
    Setup::new(Graph::from_json(graph).unwrap())
}

/// The same setup with another seed: other starting values.
fn reseeded(seed: u64) -> Setup {
    let mut setup = square();
    setup.seed = seed;
    setup
}

/// The name a published model would give the trainable tensor `name`.
fn published(name: &str) -> String {
    format!("model.{}", name.replace('/', "."))
}

/// Whether the trainable tensor `name` is a matrix of a linear layer, which published
/// models store as `[outputs, inputs]`.
fn is_linear_matrix(name: &str) -> bool {
    name.ends_with("/weight") && name != "emb/weight"
}

/// The trainable tensors of `session` as a published model stores them: under its names,
/// every matrix of a linear layer as `[outputs, inputs]`; and the plan that puts them back.
fn export(session: &dyn Session) -> (WeightMap, WeightPlan) {
    let mut map = WeightMap::new();
    let mut plan = WeightPlan::default();
    for (name, (shape, values)) in parameters_of(session) {
        let source = published(&name);
        let layout = if is_linear_matrix(&name) {
            let (rows, columns) = (shape[0], shape[1]);
            let mut stored = Vec::with_capacity(values.len());
            for column in 0..columns {
                stored.extend((0..rows).map(|row| values[row * columns + column]));
            }
            map.insert_f32(&source, &[columns, rows], &stored).unwrap();
            WeightLayout::Transposed
        } else {
            map.insert_f32(&source, &shape, &values).unwrap();
            WeightLayout::Model
        };
        plan.bindings
            .push(WeightBinding::new(&source, &name, layout));
    }
    (map, plan)
}

/// A trained session, whose values differ from any starting values.
fn trained() -> Box<dyn Session> {
    let mut session = square().cpu();
    train(session.as_mut(), &mut Task::new(8), 3);
    session
}

/// Requires `error` to be a refusal with the code `code` of the engine.
fn refused_with(error: &EngineError, code: &str) {
    assert_eq!(error.code(), "EL-API-408", "{error}");
    assert!(error.to_string().ends_with(&format!("({code})")), "{error}");
}

/// Requires `plan` with `source` to be refused with `code`, and the session to be as it
/// was; returns the message.
fn refused(source: &mut dyn WeightSource, plan: &WeightPlan, code: &str) -> String {
    let mut session = reseeded(29).cpu();
    let before = parameters_of(session.as_ref());
    let error = session.load_weights(source, plan).unwrap_err();
    refused_with(&error, code);
    assert_eq!(parameters_of(session.as_ref()), before);
    assert_eq!(session.steps_done(), 0);
    error.to_string()
}

#[test]
fn a_model_written_out_and_loaded_again_computes_the_same_to_the_bit() {
    let mut original = trained();
    let (mut map, plan) = export(original.as_ref());
    let mut loaded = reseeded(99).cpu();
    let batch = Task::new(11).next_batch();
    assert_ne!(loaded.eval(&batch).unwrap(), original.eval(&batch).unwrap());
    loaded.load_weights(&mut map, &plan).unwrap();
    assert_eq!(
        parameters_of(loaded.as_ref()),
        parameters_of(original.as_ref())
    );
    assert_eq!(loaded.eval(&batch).unwrap(), original.eval(&batch).unwrap());
    // The loaded session trains on from there like any other.
    let report = loaded.train_step(&batch).unwrap();
    assert!(report.loss.is_finite());
}

#[test]
fn a_square_matrix_stored_untransposed_fits_its_shape_but_not_the_model() {
    // The shape cannot tell the two orders of a square matrix apart; the layout of the
    // binding decides, and only the transposition brings the model back.
    let original = trained();
    let (mut map, mut plan) = export(original.as_ref());
    for binding in &mut plan.bindings {
        if binding.parameter == "l1/weight" {
            binding.layout = WeightLayout::Model;
        }
    }
    let mut loaded = reseeded(99).cpu();
    loaded.load_weights(&mut map, &plan).unwrap();
    let (loaded, original) = (
        parameters_of(loaded.as_ref()),
        parameters_of(original.as_ref()),
    );
    assert_ne!(loaded["l1/weight"], original["l1/weight"]);
    assert_eq!(loaded["l2/weight"], original["l2/weight"]);
    // What arrived is the transpose of the original.
    let values = &original["l1/weight"].1;
    let transpose: Vec<f32> = (0..8)
        .flat_map(|column| (0..8).map(move |row| values[row * 8 + column]))
        .collect();
    assert_eq!(bits(&loaded["l1/weight"].1), bits(&transpose));
}

#[test]
fn numbers_of_half_precision_and_brain_floats_are_read() {
    // Every number a half or a brain float can hold exactly arrives as that number.
    let mut session = square().cpu();
    let mut map = WeightMap::new();
    let mut plan = WeightPlan::default();
    let parameters = parameters_of(session.as_ref());
    for (index, (name, (shape, values))) in parameters.iter().enumerate() {
        let count = values.len();
        // Multiples of 1/64 between -2 and 2: exact as halves and as brain floats.
        let wanted: Vec<f32> = (0..count)
            .map(|position| ((position * 7 + index) % 257) as f32 / 64.0 - 2.0)
            .collect();
        let (dtype, bytes): (WeightDType, Vec<u8>) = if index % 2 == 0 {
            let bytes = wanted
                .iter()
                .flat_map(|value| ((value.to_bits() >> 16) as u16).to_le_bytes())
                .collect();
            (WeightDType::BF16, bytes)
        } else {
            (
                WeightDType::F16,
                wanted
                    .iter()
                    .flat_map(|value| to_half(*value).to_le_bytes())
                    .collect(),
            )
        };
        let source = published(name);
        map.insert(
            &source,
            WeightInfo {
                dtype,
                shape: shape.clone(),
            },
            bytes,
        )
        .unwrap();
        plan.bindings
            .push(WeightBinding::new(&source, name, WeightLayout::Model));
        assert_eq!(wanted.len(), count);
    }
    session.load_weights(&mut map, &plan).unwrap();
    for (index, (name, (_, values))) in parameters_of(session.as_ref()).iter().enumerate() {
        let wanted: Vec<f32> = (0..values.len())
            .map(|position| ((position * 7 + index) % 257) as f32 / 64.0 - 2.0)
            .collect();
        assert_eq!(bits(values), bits(&wanted), "{name}");
    }
}

/// The half that holds `value` exactly, for multiples of 1/64 of magnitude at most 2.
fn to_half(value: f32) -> u16 {
    if value == 0.0 {
        return 0;
    }
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let fraction = ((bits >> 13) & 0x3ff) as u16;
    assert!(
        exponent > 0 && exponent < 31 && bits & 0x1fff == 0,
        "{value}"
    );
    sign | ((exponent as u16) << 10) | fraction
}

#[test]
fn one_tensor_of_the_source_may_fill_several_trainable_tensors() {
    let original = trained();
    let (mut map, mut plan) = export(original.as_ref());
    // The second matrix takes the numbers of the first; its own tensor leaves the source.
    map.remove(&published("l2/weight"));
    for binding in &mut plan.bindings {
        if binding.parameter == "l2/weight" {
            binding.source = published("l1/weight");
        }
    }
    let mut loaded = reseeded(99).cpu();
    loaded.load_weights(&mut map, &plan).unwrap();
    let loaded = parameters_of(loaded.as_ref());
    assert_eq!(
        loaded["l2/weight"],
        parameters_of(original.as_ref())["l1/weight"]
    );
    assert_eq!(loaded["l1/weight"], loaded["l2/weight"]);
}

#[test]
fn tensors_listed_to_keep_their_starting_values_keep_them() {
    let original = trained();
    let (mut map, mut plan) = export(original.as_ref());
    map.remove(&published("out/weight"));
    plan.bindings
        .retain(|binding| binding.parameter != "out/weight");
    plan.keep_initial.push("out/weight".to_owned());
    let mut loaded = reseeded(99).cpu();
    let starting = parameters_of(loaded.as_ref());
    loaded.load_weights(&mut map, &plan).unwrap();
    let loaded = parameters_of(loaded.as_ref());
    assert_eq!(loaded["out/weight"], starting["out/weight"]);
    assert_eq!(
        loaded["l1/weight"],
        parameters_of(original.as_ref())["l1/weight"]
    );
}

#[test]
fn a_tensor_of_the_wrong_shape_is_refused() {
    let original = trained();
    let (mut map, mut plan) = export(original.as_ref());
    // The head stored in the order of the model while the plan says it is transposed.
    let head = published("out/weight");
    let (shape, values) = parameters_of(original.as_ref())["out/weight"].clone();
    map.insert_f32(&head, &shape, &values).unwrap();
    let message = refused(&mut map, &plan, "EL-ENGINE-307");
    assert!(
        message.contains("[8, 32]") && message.contains("[32, 8]"),
        "{message}"
    );
    // A tensor that is no matrix cannot be stored transposed.
    let (mut map, _) = export(original.as_ref());
    for binding in &mut plan.bindings {
        if binding.parameter == "out/weight" {
            binding.layout = WeightLayout::Transposed;
        }
        if binding.parameter == "l1/bias" {
            binding.layout = WeightLayout::Transposed;
        }
    }
    refused(&mut map, &plan, "EL-ENGINE-308");
}

#[test]
fn a_missing_or_superfluous_tensor_is_refused() {
    let original = trained();
    let (map, plan) = export(original.as_ref());

    // The source lacks a tensor the plan names.
    let mut missing = map.clone();
    missing.remove(&published("l2/bias"));
    let message = refused(&mut missing, &plan, "EL-ENGINE-305");
    assert!(message.contains("model.l2.bias"), "{message}");

    // A trainable tensor the plan does not cover.
    let mut uncovered = plan.clone();
    uncovered
        .bindings
        .retain(|binding| binding.parameter != "l2/bias");
    let mut smaller = map.clone();
    smaller.remove(&published("l2/bias"));
    let message = refused(&mut smaller, &uncovered, "EL-ENGINE-304");
    assert!(message.contains("\"l2/bias\""), "{message}");

    // A tensor of the source that goes nowhere.
    let mut larger = map.clone();
    larger.insert_f32("model.extra", &[2], &[1.0, 2.0]).unwrap();
    let message = refused(&mut larger, &plan, "EL-ENGINE-306");
    assert!(message.contains("model.extra"), "{message}");

    // A trainable tensor the model does not have.
    let mut unknown = plan.clone();
    unknown.bindings.push(WeightBinding::new(
        "model.extra",
        "l9/weight",
        WeightLayout::Model,
    ));
    refused(&mut larger.clone(), &unknown, "EL-ENGINE-302");

    // The same trainable tensor named twice, by two bindings or by a binding and the
    // list of those that keep their starting values.
    let mut twice = plan.clone();
    twice.keep_initial.push("l1/bias".to_owned());
    refused(&mut map.clone(), &twice, "EL-ENGINE-303");
    let mut doubled = plan.clone();
    let first = doubled.bindings[0].clone();
    doubled.bindings.push(first);
    refused(&mut map.clone(), &doubled, "EL-ENGINE-303");
}

#[test]
fn a_number_that_is_not_finite_is_refused_and_named() {
    let original = trained();
    let (mut map, plan) = export(original.as_ref());
    // The last tensor the plan reads: every other one was read before the refusal.
    let last = plan.bindings.last().unwrap().source.clone();
    let info = map.info(&last).unwrap();
    let mut bytes = vec![0; info.shape.iter().product::<usize>() * 4];
    map.read(&last, &mut bytes).unwrap();
    bytes[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
    map.insert(&last, info, bytes).unwrap();
    let message = refused(&mut map, &plan, "EL-ENGINE-311");
    assert!(message.contains("position 3"), "{message}");
}

/// A source that states a shape for one tensor it never holds, and counts the tensors
/// read from it.
struct Boastful {
    inner: WeightMap,
    name: String,
    shape: Vec<usize>,
    reads: usize,
    fail: bool,
}

impl WeightSource for Boastful {
    fn names(&self) -> Vec<String> {
        self.inner.names()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        let info = self.inner.info(name)?;
        Some(if name == self.name {
            WeightInfo {
                shape: self.shape.clone(),
                ..info
            }
        } else {
            info
        })
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        self.reads += 1;
        if self.fail && name == self.name {
            return Err("the disk went away".to_owned());
        }
        self.inner.read(name, into)
    }
}

#[test]
fn a_tensor_too_large_for_the_model_is_refused_before_anything_is_read() {
    let original = trained();
    let (map, plan) = export(original.as_ref());
    let mut source = Boastful {
        inner: map,
        name: published("emb/weight"),
        // 2^40 numbers: more than any memory holds.
        shape: vec![1 << 20, 1 << 20],
        reads: 0,
        fail: false,
    };
    refused(&mut source, &plan, "EL-ENGINE-307");
    assert_eq!(source.reads, 0);
}

#[test]
fn a_source_that_cannot_read_is_refused() {
    let original = trained();
    let (map, plan) = export(original.as_ref());
    let name = plan.bindings.last().unwrap().source.clone();
    let shape = map.info(&name).unwrap().shape;
    let mut source = Boastful {
        inner: map,
        name,
        shape,
        reads: 0,
        fail: true,
    };
    let message = refused(&mut source, &plan, "EL-ENGINE-310");
    assert!(message.contains("the disk went away"), "{message}");
    assert_eq!(source.reads, plan.bindings.len());
}

#[test]
fn weights_are_loaded_before_the_first_step() {
    let original = trained();
    let (mut map, plan) = export(original.as_ref());
    let mut session = trained();
    let before: BTreeMap<_, _> = parameters_of(session.as_ref());
    let error = session.load_weights(&mut map, &plan).unwrap_err();
    refused_with(&error, "EL-ENGINE-301");
    assert_eq!(parameters_of(session.as_ref()), before);
}

/// A source whose list of names breaks its own word: `listed` is what it lists, while it
/// answers for and reads every tensor of `inner`. It counts the tensors read from it.
struct Miscounted {
    inner: WeightMap,
    listed: Vec<String>,
    reads: usize,
}

impl WeightSource for Miscounted {
    fn names(&self) -> Vec<String> {
        self.listed.clone()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        self.inner.info(name)
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        self.reads += 1;
        self.inner.read(name, into)
    }
}

/// A small generator for the cases: the same seed gives the same cases.
fn next(state: &mut u64) -> usize {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 33) as usize
}

#[test]
fn a_source_that_lists_a_tensor_twice_or_not_at_all_is_refused_before_anything_is_read() {
    let original = trained();
    let (map, plan) = export(original.as_ref());
    let names = map.names();
    assert!(names.len() >= 6);

    // As the source lists them, in any order: accepted.
    let mut state = 17_u64;
    let mut shuffled = names.clone();
    for i in (1..shuffled.len()).rev() {
        shuffled.swap(i, next(&mut state) % (i + 1));
    }
    let mut honest = Miscounted {
        inner: map.clone(),
        listed: shuffled,
        reads: 0,
    };
    let mut session = reseeded(29).cpu();
    session.load_weights(&mut honest, &plan).unwrap();
    assert_eq!(honest.reads, plan.bindings.len());

    for seed in 0..40_u64 {
        let mut state = seed;
        // Some names once more, at random places: the list names a tensor twice.
        let mut listed = names.clone();
        let extra = 1 + next(&mut state) % 3;
        for _ in 0..extra {
            let name = names[next(&mut state) % names.len()].clone();
            let place = next(&mut state) % (listed.len() + 1);
            listed.insert(place, name);
        }
        // The first of them in the order of names is the one named.
        let mut sorted = listed.clone();
        sorted.sort();
        let twice = sorted.windows(2).find(|pair| pair[0] == pair[1]).unwrap()[0].clone();
        let mut source = Miscounted {
            inner: map.clone(),
            listed,
            reads: 0,
        };
        let message = refused(&mut source, &plan, "EL-ENGINE-314");
        assert!(message.contains(&format!("\"{twice}\"")), "{message}");
        assert_eq!(source.reads, 0, "seed {seed}");

        // A name the plan binds, left out of the list, while the source answers for it.
        let mut listed = names.clone();
        let left_out = listed.remove(next(&mut state) % listed.len());
        let mut source = Miscounted {
            inner: map.clone(),
            listed,
            reads: 0,
        };
        let message = refused(&mut source, &plan, "EL-ENGINE-315");
        assert!(message.contains(&format!("\"{left_out}\"")), "{message}");
        assert_eq!(source.reads, 0, "seed {seed}");
    }
}
