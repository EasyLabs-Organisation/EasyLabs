//! A causal model keeps every position to itself in every chain of layers, not only in
//! each layer alone.
//!
//! For a chain, the outputs at the positions up to `t`, the gradients of a weighted sum of
//! those outputs with respect to the input at those positions, and the gradients with
//! respect to every trainable tensor of every layer are the same in every bit (a zero
//! counts as a zero of either sign) whatever the later positions hold: other ordinary
//! numbers, the largest ones, the smallest subnormal one, infinities or NaN.
//!
//! A single layer can keep this and a chain still break it: a later number that one layer
//! makes infinite meets a zero gradient in the next one on the way back, zero times
//! infinity is NaN, the mixing of attention carries it to earlier positions, and every
//! sum over positions carries it into the gradient of a shared tensor. So every chain of
//! two of the layers that keep positions apart runs here, and a selection of chains of
//! three, each with one and with two sequences and with sequences of one, two and five
//! positions. Layers written as formulas work element by element and join every standard
//! layer, before and after it.

mod common;

use common::{limits, tensor_ops::engine_ops, values};
use easylabs_api::{
    BlockKind, Forward, Generator, Layer, Ops, PortTypes, Registry, TensorHandle, Tensors,
};
use easylabs_engine::standard_registry;
use easylabs_ir::{DType, Dim, ParamValue, TensorType};

/// The width of the features between the layers of a chain.
const WIDTH: usize = 4;
/// The number of tokens of an embedding that starts a chain.
const VOCAB: usize = 5;

/// How a layer of a chain is wired.
#[derive(Clone, Copy, Debug)]
enum Wiring {
    /// It takes the features of the layer before.
    Plain,
    /// `std.add`: the features of the layer before plus the input of the chain.
    Residual,
    /// `std.moe_router` on the features of the layer before, and `std.moe_scale` of
    /// those features with the router's weights.
    Expert,
    /// `std.tied_head` with a table of its own, a trainable tensor of the chain.
    TiedHead,
}

/// A layer of a chain.
#[derive(Clone, Debug)]
struct Stage {
    id: &'static str,
    params: Vec<(&'static str, ParamValue)>,
    wiring: Wiring,
}

fn stage(id: &'static str, params: &[(&'static str, ParamValue)], wiring: Wiring) -> Stage {
    Stage {
        id,
        params: params.to_vec(),
        wiring,
    }
}

/// Every standard layer that takes features and keeps their positions, with parameters
/// that keep the width of the features at [`WIDTH`].
fn stages() -> Vec<Stage> {
    let int = |value: usize| ParamValue::Int(value as i64);
    vec![
        stage("std.linear", &[("width", int(WIDTH))], Wiring::Plain),
        stage("std.ffn", &[], Wiring::Plain),
        stage("std.swiglu", &[("hidden", int(6))], Wiring::Plain),
        stage("std.attention", &[("heads", int(2))], Wiring::Plain),
        stage(
            "std.grouped_attention",
            &[("heads", int(2)), ("kv_heads", int(1))],
            Wiring::Plain,
        ),
        stage("std.rope", &[("heads", int(2))], Wiring::Plain),
        stage("std.layernorm", &[], Wiring::Plain),
        stage("std.rmsnorm", &[], Wiring::Plain),
        stage("std.gelu", &[], Wiring::Plain),
        stage("std.position", &[("context", int(8))], Wiring::Plain),
        stage("std.head", &[("vocab", int(WIDTH))], Wiring::Plain),
        stage("std.add", &[], Wiring::Residual),
        stage("std.tied_head", &[], Wiring::TiedHead),
        stage(
            "std.moe_router",
            &[("experts", int(3)), ("top_k", int(2))],
            Wiring::Expert,
        ),
    ]
}

/// Layers written as formulas. Each meets, for the numbers of later positions, an
/// operation whose derivative multiplies the gradient by a factor that is infinite or NaN:
/// the result of `exp` beyond about 88, the reciprocal of a number that is 0 or below
/// about 3e-39, the root of 0, a product with an infinite number, the difference of two
/// infinities. For the ordinary numbers of the first run, zeros included, all of them are
/// finite. The last folds a trainable number and a constant with both reductions of the
/// language, which a layer may do; a layer may not fold its input (see
/// [`a_layer_formula_that_folds_its_input_never_joins_a_chain`]).
const FORMULAS: [(&str, &str); 8] = [
    ("formula.exp", "exp(x)"),
    ("formula.log", "log(exp(-x))"),
    ("formula.root", "sqrt(exp(-x))"),
    ("formula.softplus", "log(1 + exp(x))"),
    ("formula.product", "x * exp(x)"),
    (
        "formula.cancel",
        "tanh(exp(x) - exp(x)) + sigmoid(exp(x) - exp(x))",
    ),
    (
        "formula.quotient",
        "abs(exp(x) - exp(x)) / 3 + min(x, 1) * max(x, -1)",
    ),
    (
        "formula.folded",
        "param scale = 2\nexp(x) * mean(scale) + sum(1) - 1",
    ),
];

/// The standard blocks and the layers of [`FORMULAS`].
fn registry() -> Registry {
    let mut registry = standard_registry().unwrap();
    for (id, source) in FORMULAS {
        let block = easylabs_formula::compile(source, BlockKind::Layer, &limits().formula)
            .unwrap_or_else(|error| panic!("{source}: {error}"))
            .into_block(id, "Formula", "A layer written as a formula.");
        registry.register(block).unwrap();
    }
    registry
}

/// What a chain starts with.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// Features of [`WIDTH`] numbers per position.
    Features,
    /// Token ids, turned into features by the embedding `id`.
    Tokens(&'static str),
}

/// One layer of a built chain with its trainable tensors.
struct Part {
    layer: Box<dyn Layer>,
    weights: Vec<(String, Vec<usize>, Vec<f32>)>,
}

/// A built stage: one layer, or the router and the expert weight.
struct Built {
    wiring: Wiring,
    parts: Vec<Part>,
    /// The table of a tied head, `[WIDTH, WIDTH]`.
    table: Option<Vec<f32>>,
}

/// The type of features `[sequences, length, width]`.
fn features(sequences: usize, length: usize, width: usize) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Fixed(sequences), Dim::Fixed(length), Dim::Fixed(width)],
    }
}

/// Numbers from -1 to 1.
fn draw(generator: &mut Generator, count: usize) -> Vec<f32> {
    (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect()
}

/// The layer `id` built with `params` for the inputs `types`, with drawn trainable
/// tensors, and its output types.
fn part(
    registry: &Registry,
    id: &str,
    params: &[(&'static str, ParamValue)],
    types: &PortTypes,
    generator: &mut Generator,
) -> (Part, PortTypes) {
    let layer = registry
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    let outputs = layer
        .infer(types)
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    let weights = layer
        .declare_params(types)
        .unwrap()
        .into_iter()
        .map(|declared| {
            let count: usize = declared.shape.iter().product();
            (declared.name, declared.shape, draw(generator, count))
        })
        .collect();
    (Part { layer, weights }, outputs)
}

/// A chain of layers on sequences of one shape.
struct Chain {
    label: String,
    source: Source,
    head: Option<Part>,
    built: Vec<Built>,
    sequences: usize,
    length: usize,
}

impl Chain {
    fn new(source: Source, stages: &[Stage], sequences: usize, length: usize, seed: u64) -> Chain {
        let registry = registry();
        let names: Vec<&str> = stages.iter().map(|stage| stage.id).collect();
        let label = format!("{source:?} {names:?}, {sequences} x {length}, seed {seed}");
        let mut generator = Generator::for_name(seed, &label);
        let mut current = features(sequences, length, WIDTH);
        let head = match source {
            Source::Features => None,
            Source::Tokens(id) => {
                let ids = TensorType {
                    dtype: DType::I64,
                    shape: vec![Dim::Fixed(sequences), Dim::Fixed(length)],
                };
                let int = |value: usize| ParamValue::Int(value as i64);
                let (built, outputs) = part(
                    &registry,
                    id,
                    &[("vocab", int(VOCAB)), ("width", int(WIDTH))],
                    &PortTypes::from([("x".to_owned(), ids)]),
                    &mut generator,
                );
                current = outputs["out"].clone();
                Some(built)
            }
        };
        let mut built = Vec::new();
        for stage in stages {
            let x = PortTypes::from([("x".to_owned(), current.clone())]);
            let (parts, table, next) = match stage.wiring {
                Wiring::Plain => {
                    let (one, outputs) =
                        part(&registry, stage.id, &stage.params, &x, &mut generator);
                    (vec![one], None, outputs["out"].clone())
                }
                Wiring::Residual => {
                    let terms = PortTypes::from([
                        ("a".to_owned(), current.clone()),
                        ("b".to_owned(), current.clone()),
                    ]);
                    let (one, outputs) =
                        part(&registry, stage.id, &stage.params, &terms, &mut generator);
                    (vec![one], None, outputs["out"].clone())
                }
                Wiring::Expert => {
                    let (router, outputs) =
                        part(&registry, stage.id, &stage.params, &x, &mut generator);
                    let both = PortTypes::from([
                        ("x".to_owned(), current.clone()),
                        ("weights".to_owned(), outputs["out"].clone()),
                    ]);
                    let (scale, outputs) = part(
                        &registry,
                        "std.moe_scale",
                        &[("expert", ParamValue::Int(2))],
                        &both,
                        &mut generator,
                    );
                    (vec![router, scale], None, outputs["out"].clone())
                }
                Wiring::TiedHead => {
                    let both = PortTypes::from([
                        ("x".to_owned(), current.clone()),
                        (
                            "table".to_owned(),
                            TensorType {
                                dtype: DType::F32,
                                shape: vec![Dim::Fixed(WIDTH), Dim::Fixed(WIDTH)],
                            },
                        ),
                    ]);
                    let (one, outputs) =
                        part(&registry, stage.id, &stage.params, &both, &mut generator);
                    let table = draw(&mut generator, WIDTH * WIDTH);
                    (vec![one], Some(table), outputs["out"].clone())
                }
            };
            current = next;
            built.push(Built {
                wiring: stage.wiring,
                parts,
                table,
            });
        }
        assert_eq!(
            current.shape,
            features(sequences, length, WIDTH).shape,
            "{label}"
        );
        Chain {
            label,
            source,
            head,
            built,
            sequences,
            length,
        }
    }

    /// The numbers the chain starts with.
    fn start(&self, seed: u64) -> Start {
        let mut generator = Generator::for_name(seed, "start");
        let count = self.sequences * self.length;
        match self.source {
            Source::Features => Start::Features(draw(&mut generator, count * WIDTH)),
            Source::Tokens(_) => Start::Tokens(
                (0..count)
                    .map(|_| (generator.uniform(0.0, VOCAB as f32) as i64).min(VOCAB as i64 - 1))
                    .collect(),
            ),
        }
    }

    /// Runs the chain on `start` and collects what belongs to the positions up to `upto`.
    fn run(&mut self, ops: &mut dyn Ops, start: &Start, upto: usize) -> Run {
        let (sequences, length) = (self.sequences, self.length);
        let mut watched: Vec<(String, TensorHandle)> = Vec::new();
        let mut watch = |ops: &mut dyn Ops, name: String, shape: &[usize], numbers: &[f32]| {
            let tensor = ops.tensor_f32(shape, numbers).unwrap();
            let tensor = ops.watch(tensor).unwrap();
            watched.push((name, tensor));
            tensor
        };
        let (input, mut current) = match start {
            Start::Features(numbers) => {
                let x = watch(
                    ops,
                    "input".to_owned(),
                    &[sequences, length, WIDTH],
                    numbers,
                );
                (Some(x), x)
            }
            Start::Tokens(ids) => {
                let ids = ops.tensor_i64(&[sequences, length], ids).unwrap();
                let head = self.head.as_mut().unwrap();
                let mut params = Tensors::new();
                for (name, shape, numbers) in &head.weights {
                    params.insert(
                        name,
                        watch(ops, format!("embedding/{name}"), shape, numbers),
                    );
                }
                let call = Forward {
                    inputs: &Tensors::one("x", ids),
                    params: &params,
                    training: true,
                };
                let out = head.layer.forward(ops, &call).unwrap().get("out").unwrap();
                (None, out)
            }
        };
        let first = current;
        for (place, built) in self.built.iter_mut().enumerate() {
            let mut outputs = Vec::new();
            for (index, part) in built.parts.iter_mut().enumerate() {
                let mut params = Tensors::new();
                for (name, shape, numbers) in &part.weights {
                    let label = format!("{place}.{index}/{name}");
                    params.insert(name, watch(ops, label, shape, numbers));
                }
                let mut inputs = Tensors::new();
                match (built.wiring, index) {
                    (Wiring::Plain, _) | (Wiring::Expert, 0) => inputs.insert("x", current),
                    (Wiring::Residual, _) => {
                        inputs.insert("a", current);
                        inputs.insert("b", first);
                    }
                    (Wiring::Expert, _) => {
                        inputs.insert("x", current);
                        inputs.insert("weights", outputs[0]);
                    }
                    (Wiring::TiedHead, _) => {
                        let table = built.table.as_ref().unwrap();
                        let table = watch(ops, format!("{place}/table"), &[WIDTH, WIDTH], table);
                        inputs.insert("x", current);
                        inputs.insert("table", table);
                    }
                }
                let call = Forward {
                    inputs: &inputs,
                    params: &params,
                    training: true,
                };
                let produced = part.layer.forward(ops, &call).unwrap();
                outputs.push(produced.get("out").unwrap());
            }
            current = *outputs.last().unwrap();
        }
        let early = ops.slice(current, 1, 0, upto + 1).unwrap();
        let shape = ops.shape(early).unwrap();
        let count: usize = shape.iter().product();
        let mut generator = Generator::for_name(77, "factors");
        let factors: Vec<f32> = draw(&mut generator, count);
        let factors = ops.tensor_f32(&shape, &factors).unwrap();
        let weighted = ops.mul(early, factors).unwrap();
        let total = ops.sum(weighted).unwrap();
        let output = ops.read(early).unwrap();
        let handles: Vec<TensorHandle> = watched.iter().map(|(_, handle)| *handle).collect();
        let gradients = ops.gradients(total, &handles).unwrap();
        let mut positional = Vec::new();
        let mut shared = Vec::new();
        for ((name, handle), gradient) in watched.iter().zip(gradients) {
            let numbers = ops.read(gradient).unwrap();
            if Some(*handle) == input {
                let per_position = WIDTH;
                let kept = numbers
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| (index / per_position) % length <= upto)
                    .map(|(_, value)| *value)
                    .collect();
                positional.push((name.clone(), kept));
            } else {
                shared.push((name.clone(), numbers));
            }
        }
        Run {
            output,
            positional,
            shared,
        }
    }
}

/// What a chain starts with.
#[derive(Clone, Debug)]
enum Start {
    Features(Vec<f32>),
    Tokens(Vec<i64>),
}

impl Start {
    /// The same start with every number at a position after `upto` replaced: by `value`,
    /// or by numbers drawn with `seed` for a token id or where `value` is `None`.
    fn later_filled(&self, length: usize, upto: usize, value: Option<f32>, seed: u64) -> Start {
        let mut generator = Generator::for_name(seed, "later");
        match self {
            Start::Features(numbers) => Start::Features(
                numbers
                    .iter()
                    .enumerate()
                    .map(|(index, number)| {
                        if (index / WIDTH) % length <= upto {
                            *number
                        } else {
                            value.unwrap_or_else(|| mixed(&mut generator))
                        }
                    })
                    .collect(),
            ),
            Start::Tokens(ids) => Start::Tokens(
                ids.iter()
                    .enumerate()
                    .map(|(index, id)| {
                        if index % length <= upto {
                            *id
                        } else {
                            (generator.uniform(0.0, VOCAB as f32) as i64).min(VOCAB as i64 - 1)
                        }
                    })
                    .collect(),
            ),
        }
    }
}

/// The values later positions are filled with: the largest, a large and the smallest
/// subnormal number, both infinities and NaN; `None` draws a mix of them and of ordinary
/// numbers.
const LATER: [Option<f32>; 8] = [
    Some(f32::MAX),
    Some(-3.0e38),
    Some(1.0e20),
    Some(1.0e-45),
    Some(f32::INFINITY),
    Some(f32::NEG_INFINITY),
    Some(f32::NAN),
    None,
];

/// A drawn later value: one of the extremes, or an ordinary number.
fn mixed(generator: &mut Generator) -> f32 {
    let extremes = [
        f32::MAX,
        -f32::MAX,
        3.0e38,
        1.0e20,
        -1.0e20,
        1.0e-45,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        0.0,
    ];
    if generator.uniform(0.0, 1.0) < 0.6 {
        let place = generator.uniform(0.0, extremes.len() as f32) as usize;
        extremes[place.min(extremes.len() - 1)]
    } else {
        generator.uniform(-1_000.0, 1_000.0)
    }
}

/// What a run of a chain gives.
struct Run {
    output: Vec<f32>,
    positional: Vec<(String, Vec<f32>)>,
    shared: Vec<(String, Vec<f32>)>,
}

/// Equal in every bit, except that a zero equals a zero of the other sign.
fn same(one: f32, other: f32) -> bool {
    one.to_bits() == other.to_bits() || (one == 0.0 && other == 0.0)
}

fn assert_same(found: &[f32], expected: &[f32], label: &str) {
    assert_eq!(found.len(), expected.len(), "{label}");
    if let Some(place) = (0..found.len()).find(|&i| !same(found[i], expected[i])) {
        panic!(
            "{label}: element {place} is {} instead of {}",
            found[place], expected[place]
        );
    }
}

fn assert_runs_same(found: &Run, base: &Run, label: &str) {
    assert_same(&found.output, &base.output, &format!("{label}: output"));
    for (list, wanted) in [
        (&found.positional, &base.positional),
        (&found.shared, &base.shared),
    ] {
        assert_eq!(list.len(), wanted.len(), "{label}");
        for ((name, numbers), (_, expected)) in list.iter().zip(wanted.iter()) {
            assert_same(numbers, expected, &format!("{label}: gradient of {name}"));
        }
    }
}

fn assert_finite(run: &Run, label: &str) {
    assert!(
        run.output.iter().all(|value| value.is_finite()),
        "{label}: output"
    );
    for (name, numbers) in run.positional.iter().chain(&run.shared) {
        assert!(
            numbers.iter().all(|value| value.is_finite()),
            "{label}: gradient of {name}: {numbers:?}"
        );
    }
}

/// The shapes every chain runs with: one and two sequences, of one, two and five
/// positions, with the last position that counts.
const SHAPES: [(usize, usize, usize); 6] = [
    (1, 1, 0),
    (2, 1, 0),
    (1, 2, 0),
    (2, 2, 0),
    (1, 5, 2),
    (2, 5, 2),
];

/// Runs `source` and `stages` in every shape with every later filling and requires the
/// positions up to the cut to stay the same; returns the number of comparisons.
fn check_chain(source: Source, stages: &[Stage], seed: u64) -> usize {
    let mut compared = 0;
    for (sequences, length, upto) in SHAPES {
        let mut chain = Chain::new(source, stages, sequences, length, seed);
        let mut ops = engine_ops(seed);
        let ops = ops.as_mut();
        let start = chain.start(seed);
        let base = chain.run(ops, &start, upto);
        let label = chain.label.clone();
        assert_finite(&base, &label);
        // With nothing later, a run is repeated in every bit.
        let again = chain.run(ops, &start, upto);
        assert_runs_same(&again, &base, &format!("{label}, again"));
        if upto + 1 == length {
            continue;
        }
        for (index, value) in LATER.iter().enumerate() {
            let changed = start.later_filled(length, upto, *value, index as u64);
            let found = chain.run(ops, &changed, upto);
            assert_runs_same(&found, &base, &format!("{label}, later {value:?}"));
            compared += 1;
        }
    }
    compared
}

#[test]
fn every_chain_of_two_layers_keeps_the_positions_apart() {
    let stages = stages();
    let mut compared = 0;
    for first in &stages {
        for second in &stages {
            compared += check_chain(Source::Features, &[first.clone(), second.clone()], 3);
        }
    }
    // 14 x 14 chains, 4 shapes with later positions, 8 fillings.
    assert_eq!(compared, 14 * 14 * 4 * 8);
}

#[test]
fn chains_that_start_with_an_embedding_keep_the_positions_apart() {
    let mut compared = 0;
    for embedding in ["std.embedding", "std.tied_embedding"] {
        for stage in stages() {
            compared += check_chain(Source::Tokens(embedding), &[stage], 5);
        }
    }
    assert_eq!(compared, 2 * 14 * 4 * 8);
}

#[test]
fn chains_of_three_layers_keep_the_positions_apart() {
    let all = stages();
    let find = |id: &str| -> Stage {
        all.iter()
            .find(|stage| stage.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .clone()
    };
    let chains: Vec<Vec<&str>> = vec![
        vec!["std.attention", "std.swiglu", "std.head"],
        vec!["std.layernorm", "std.attention", "std.swiglu"],
        vec!["std.rmsnorm", "std.grouped_attention", "std.moe_router"],
        vec!["std.attention", "std.add", "std.layernorm"],
        vec!["std.rope", "std.attention", "std.ffn"],
        vec!["std.swiglu", "std.attention", "std.tied_head"],
        vec!["std.moe_router", "std.attention", "std.rmsnorm"],
        vec!["std.linear", "std.gelu", "std.attention"],
        vec!["std.position", "std.grouped_attention", "std.swiglu"],
        vec!["std.ffn", "std.attention", "std.attention"],
        vec!["std.head", "std.rmsnorm", "std.grouped_attention"],
        vec!["std.gelu", "std.moe_router", "std.layernorm"],
    ];
    let mut compared = 0;
    for (index, ids) in chains.iter().enumerate() {
        let stages: Vec<Stage> = ids.iter().map(|id| find(id)).collect();
        compared += check_chain(Source::Features, &stages, 11 + index as u64);
        compared += check_chain(
            Source::Tokens("std.tied_embedding"),
            &stages,
            31 + index as u64,
        );
    }
    assert_eq!(compared, 12 * 2 * 4 * 8);
}

#[test]
fn chains_with_layers_written_as_formulas_keep_the_positions_apart() {
    // Every formula after and before every standard layer, and between two layers that
    // mix positions.
    let all = stages();
    let find = |id: &str| -> Stage {
        all.iter()
            .find(|stage| stage.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .clone()
    };
    let mut compared = 0;
    for (index, &(id, _)) in FORMULAS.iter().enumerate() {
        let formula = stage(id, &[], Wiring::Plain);
        let seed = 41 + index as u64;
        for other in &all {
            compared += check_chain(Source::Features, &[other.clone(), formula.clone()], seed);
            compared += check_chain(Source::Features, &[formula.clone(), other.clone()], seed);
        }
        let between = [
            find("std.attention"),
            formula,
            find("std.grouped_attention"),
        ];
        compared += check_chain(Source::Tokens("std.tied_embedding"), &between, seed);
    }
    assert_eq!(compared, FORMULAS.len() * (14 * 2 + 1) * 4 * 8);
}

#[test]
fn a_gate_that_overflows_later_keeps_the_first_gradient() {
    // Two positions, width 1, one head: Q = K = 0, V = O = 1; then SwiGLU with gate 4 and
    // up = down = 1. The loss is the first output. A later 2e38 overflows the gate of the
    // later position; on the way back its zero gradient met that infinity, and the mix of
    // attention carried the NaN to the first position.
    let registry = standard_registry().unwrap();
    let mut attention = registry
        .get(&"std.attention".into())
        .unwrap()
        .build_layer(&values(&[("heads", ParamValue::Int(1))]))
        .unwrap();
    let mut swiglu = registry
        .get(&"std.swiglu".into())
        .unwrap()
        .build_layer(&values(&[("hidden", ParamValue::Int(1))]))
        .unwrap();
    let mut run = |later: f32| -> (Vec<f32>, Vec<f32>) {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let start = ops.tensor_f32(&[2, 1], &[1.0, later]).unwrap();
        let x = ops.watch(start).unwrap();
        let mut params = Tensors::new();
        for (name, value) in [("query", 0.0), ("key", 0.0), ("value", 1.0), ("out", 1.0)] {
            params.insert(name, ops.tensor_f32(&[1, 1], &[value]).unwrap());
        }
        let call = Forward {
            inputs: &Tensors::one("x", x),
            params: &params,
            training: true,
        };
        let mixed = attention.forward(ops, &call).unwrap().get("out").unwrap();
        let mut params = Tensors::new();
        for (name, value) in [("gate", 4.0), ("up", 1.0), ("down", 1.0)] {
            params.insert(name, ops.tensor_f32(&[1, 1], &[value]).unwrap());
        }
        let call = Forward {
            inputs: &Tensors::one("x", mixed),
            params: &params,
            training: true,
        };
        let out = swiglu.forward(ops, &call).unwrap().get("out").unwrap();
        let first = ops.slice(out, 0, 0, 1).unwrap();
        let total = ops.sum(first).unwrap();
        let gradient = ops.gradients(total, &[x]).unwrap()[0];
        (ops.read(first).unwrap(), ops.read(gradient).unwrap())
    };
    let (output, gradient) = run(1.0);
    assert!((output[0] - 3.928055).abs() < 1e-5, "{output:?}");
    assert!((gradient[0] - 8.138714).abs() < 1e-5, "{gradient:?}");
    assert_eq!(gradient[1], 0.0);
    for later in [2e38, f32::MAX, -3e38, f32::INFINITY, f32::NAN, 1e-45] {
        let (found_output, found_gradient) = run(later);
        assert_same(&found_output, &output, &format!("later {later}: output"));
        assert_same(
            &found_gradient[..1],
            &gradient[..1],
            &format!("later {later}"),
        );
        assert_eq!(found_gradient[1], 0.0, "later {later}");
    }
}

#[test]
fn a_layer_formula_that_folds_its_input_never_joins_a_chain() {
    // mean and sum fold every number of a tensor, of every position and every sequence:
    // a layer that folds its input would hand a later position to an earlier one. Every
    // reduction of the language, alone, nested, inside other functions and with the
    // input reached only through another function, is refused when the layer is read.
    for (source, function) in [
        ("mean(x)", "mean"),
        ("sum(x)", "sum"),
        ("x - mean(x)", "mean"),
        ("x * sum(x)", "sum"),
        ("x * (1 + mean(abs(x)))", "mean"),
        ("exp(x) * sum(exp(-x))", "sum"),
        ("tanh(x) + sum(sum(x) * 0)", "sum"),
        ("x + mean(sum(x))", "sum"),
        ("param scale = 2\nx * mean(scale * x)", "mean"),
    ] {
        let error = easylabs_formula::compile(source, BlockKind::Layer, &limits().formula)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.code(), "EL-FORMULA-019", "{source}: {error}");
        let message = error.to_string();
        assert!(
            message.contains(&format!(
                "\"{function}\" combines every number of the input x"
            )),
            "{source}: {message}"
        );
        assert!(
            message.contains("in a layer, mean and sum take only numbers and parameters"),
            "{source}: {message}"
        );
    }
}
