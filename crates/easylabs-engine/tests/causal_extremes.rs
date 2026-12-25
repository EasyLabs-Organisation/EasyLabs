//! A position never depends on a later one, whatever the later one holds.
//!
//! For every layer of the standard registry: the outputs at the positions up to `t`, and
//! the gradients of a weighted sum of those outputs with respect to the inputs at those
//! positions, are the same in every bit (a zero counts as a zero whatever its sign)
//! whether the later positions hold ordinary numbers, huge ones, infinities or NaN. So are
//! the gradients with respect to every trainable tensor of every layer, which sum over
//! all positions: a later position adds an exact zero to them.

mod common;

use common::{tensor_ops::engine_ops, values};
use easylabs_api::{BlockKind, Forward, Generator, Layer, Ops, PortTypes, TensorHandle, Tensors};
use easylabs_engine::standard_registry;
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The number of positions of a sequence in these tests.
const LENGTH: usize = 4;
/// The number of sequences.
const SEQUENCES: usize = 2;

/// Values a later position may hold that break a computation in `f32` that does not keep
/// them apart: zeros of both signs, huge numbers whose products and sums overflow,
/// infinities, NaN and the smallest numbers.
const EXTREMES: [f32; 14] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    1.0e20,
    -1.0e20,
    3.0e38,
    -3.0e38,
    f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
    1.0e-45,
    f32::MIN_POSITIVE,
];

/// The layers that mix positions, with uses beyond their examples.
fn mixing_uses() -> Vec<(&'static str, BTreeMap<String, ParamValue>)> {
    let int = ParamValue::Int;
    let flag = ParamValue::Bool;
    vec![
        ("std.attention", values(&[("heads", int(1))])),
        ("std.attention", values(&[("heads", int(2))])),
        (
            "std.grouped_attention",
            values(&[("heads", int(2)), ("kv_heads", int(1))]),
        ),
        (
            "std.grouped_attention",
            values(&[
                ("heads", int(4)),
                ("kv_heads", int(4)),
                ("rope", flag(false)),
            ]),
        ),
        (
            "std.grouped_attention",
            values(&[
                ("heads", int(4)),
                ("kv_heads", int(1)),
                ("bias", flag(true)),
                ("theta", ParamValue::Float(16.0)),
            ]),
        ),
    ]
}

/// What the later positions are filled with.
#[derive(Clone, Copy, Debug)]
enum Fill {
    /// Every later number is this one.
    Constant(f32),
    /// Every later number is drawn from [`EXTREMES`] or from -1000 to 1000.
    Mixed(u64),
    /// Every later number is drawn from -2 to 2: other, but ordinary, values.
    Ordinary(u64),
}

impl Fill {
    fn all() -> Vec<Fill> {
        let mut fills: Vec<Fill> = EXTREMES
            .iter()
            .map(|value| Fill::Constant(*value))
            .collect();
        fills.extend((0..12).map(Fill::Mixed));
        fills.extend((0..3).map(Fill::Ordinary));
        fills
    }

    fn seed(self) -> u64 {
        match self {
            Fill::Constant(value) => u64::from(value.to_bits()),
            Fill::Mixed(seed) => 1_000 + seed,
            Fill::Ordinary(seed) => 2_000 + seed,
        }
    }

    fn draw(self, generator: &mut Generator) -> f32 {
        match self {
            Fill::Constant(value) => value,
            Fill::Mixed(_) => {
                if generator.uniform(0.0, 1.0) < 0.5 {
                    let place = generator.uniform(0.0, EXTREMES.len() as f32) as usize;
                    EXTREMES[place.min(EXTREMES.len() - 1)]
                } else {
                    generator.uniform(-1_000.0, 1_000.0)
                }
            }
            Fill::Ordinary(_) => generator.uniform(-2.0, 2.0),
        }
    }
}

/// The numbers of an input.
#[derive(Clone, Debug)]
enum Numbers {
    Float(Vec<f32>),
    /// Whole numbers from 0 to below the bound.
    Whole(Vec<i64>, i64),
}

/// An input of a layer, with the axis of its positions if it has one.
#[derive(Clone, Debug)]
struct Input {
    name: String,
    shape: Vec<usize>,
    positions: Option<usize>,
    numbers: Numbers,
}

/// The position along `axis` of the element at `index` of a tensor of `shape`.
fn position_of(index: usize, shape: &[usize], axis: usize) -> usize {
    let inner: usize = shape[axis + 1..].iter().product();
    (index / inner) % shape[axis]
}

/// The elements of a tensor of `shape` at positions up to `upto` along `axis`.
fn prefix(numbers: &[f32], shape: &[usize], axis: usize, upto: usize) -> Vec<f32> {
    numbers
        .iter()
        .enumerate()
        .filter(|(index, _)| position_of(*index, shape, axis) <= upto)
        .map(|(_, value)| *value)
        .collect()
}

impl Input {
    /// The input with every number at a position after `upto` filled by `fill`.
    fn later_filled(&self, upto: usize, fill: Fill) -> Input {
        let Some(axis) = self.positions else {
            return self.clone();
        };
        let mut generator = Generator::for_name(fill.seed(), &self.name);
        let later = |index: usize| position_of(index, &self.shape, axis) > upto;
        let numbers = match &self.numbers {
            Numbers::Float(numbers) => Numbers::Float(
                numbers
                    .iter()
                    .enumerate()
                    .map(|(index, value)| match later(index) {
                        true => fill.draw(&mut generator),
                        false => *value,
                    })
                    .collect(),
            ),
            Numbers::Whole(numbers, bound) => Numbers::Whole(
                numbers
                    .iter()
                    .enumerate()
                    .map(|(index, value)| match later(index) {
                        true => (generator.uniform(0.0, *bound as f32) as i64).min(bound - 1),
                        false => *value,
                    })
                    .collect(),
                *bound,
            ),
        };
        Input {
            numbers,
            ..self.clone()
        }
    }
}

/// The size of a length in these tests.
fn size_of(dim: &Dim, sizes: &BTreeMap<String, usize>) -> usize {
    match dim {
        Dim::Fixed(size) => *size,
        Dim::Symbol(name) if name == "seq" => LENGTH,
        Dim::Symbol(name) if name == "batch" => SEQUENCES,
        Dim::Symbol(name) => sizes[name],
    }
}

/// The axis that holds the positions of a tensor of this type.
fn positions_axis(tensor_type: &TensorType) -> Option<usize> {
    tensor_type
        .shape
        .iter()
        .position(|dim| *dim == Dim::Symbol("seq".to_owned()))
}

/// The shape of an input and the axis of its positions.
type Place = (Vec<usize>, usize);

/// What a run of a layer gives: the outputs up to a position, and the gradients of their
/// weighted sum with respect to the inputs at those positions, to the other float inputs
/// and to the trainable tensors.
#[derive(Debug)]
struct Run {
    outputs: Vec<(String, Vec<f32>)>,
    positional: Vec<(String, Vec<f32>)>,
    shared: Vec<(String, Vec<f32>)>,
}

struct Case {
    label: String,
    layer: Box<dyn Layer>,
    inputs: Vec<Input>,
    weights: Vec<(String, Vec<usize>, Vec<f32>)>,
    outputs: Vec<(String, usize)>,
}

impl Case {
    fn new(id: &str, given: &BTreeMap<String, ParamValue>, seed: u64) -> Case {
        let registry = standard_registry().unwrap();
        let block = registry.get(&id.into()).unwrap();
        let layer = block.build_layer(given).unwrap();
        let mut generator = Generator::for_name(seed, id);
        let mut types = PortTypes::new();
        let mut inputs = Vec::new();
        for (name, example) in &block.example.inputs {
            types.insert(name.clone(), example.tensor_type.clone());
            let shape: Vec<usize> = example
                .tensor_type
                .shape
                .iter()
                .map(|dim| size_of(dim, &block.example.sizes))
                .collect();
            let count: usize = shape.iter().product();
            let numbers = match example.tensor_type.dtype {
                DType::F32 => Numbers::Float(
                    (0..count)
                        .map(|_| generator.uniform(example.low, example.high))
                        .collect(),
                ),
                DType::I64 => {
                    let bound = example.high as i64;
                    Numbers::Whole(
                        (0..count)
                            .map(|_| (generator.uniform(0.0, bound as f32) as i64).min(bound - 1))
                            .collect(),
                        bound,
                    )
                }
                DType::Bool => panic!("{id}: no layer takes truth values"),
            };
            inputs.push(Input {
                name: name.clone(),
                positions: positions_axis(&example.tensor_type),
                shape,
                numbers,
            });
        }
        let outputs = layer
            .infer(&types)
            .unwrap()
            .into_iter()
            .filter(|(_, output)| output.dtype == DType::F32)
            .filter_map(|(name, output)| positions_axis(&output).map(|axis| (name, axis)))
            .collect();
        let weights = layer
            .declare_params(&types)
            .unwrap()
            .into_iter()
            .map(|declared| {
                let count: usize = declared.shape.iter().product();
                let numbers = (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect();
                (declared.name, declared.shape, numbers)
            })
            .collect();
        Case {
            label: format!("{id} {given:?} seed {seed}"),
            layer,
            inputs,
            weights,
            outputs,
        }
    }

    /// Runs the layer on `inputs` and collects what is up to position `upto`.
    fn run(&mut self, ops: &mut dyn Ops, inputs: &[Input], upto: usize) -> Run {
        let mut given = Tensors::new();
        let mut watched: Vec<(String, TensorHandle, Option<Place>)> = Vec::new();
        for input in inputs {
            let tensor = match &input.numbers {
                Numbers::Float(numbers) => {
                    let start = ops.tensor_f32(&input.shape, numbers).unwrap();
                    let tensor = ops.watch(start).unwrap();
                    let place = input.positions.map(|axis| (input.shape.clone(), axis));
                    watched.push((input.name.clone(), tensor, place));
                    tensor
                }
                Numbers::Whole(numbers, _) => ops.tensor_i64(&input.shape, numbers).unwrap(),
            };
            given.insert(&input.name, tensor);
        }
        let mut trainable = Tensors::new();
        for (name, shape, numbers) in &self.weights {
            let start = ops.tensor_f32(shape, numbers).unwrap();
            let tensor = ops.watch(start).unwrap();
            trainable.insert(name, tensor);
            watched.push((name.clone(), tensor, None));
        }
        let call = Forward {
            inputs: &given,
            params: &trainable,
            training: true,
        };
        let produced = self.layer.forward(ops, &call).unwrap();
        let mut total = ops.scalar(0.0).unwrap();
        let mut outputs = Vec::new();
        for (name, axis) in &self.outputs {
            let output = produced.get(name).unwrap();
            let early = ops.slice(output, *axis, 0, upto + 1).unwrap();
            let shape = ops.shape(early).unwrap();
            let count: usize = shape.iter().product();
            let mut generator = Generator::for_name(77, name);
            let factors: Vec<f32> = (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect();
            let factors = ops.tensor_f32(&shape, &factors).unwrap();
            let weighted = ops.mul(early, factors).unwrap();
            let part = ops.sum(weighted).unwrap();
            total = ops.add(total, part).unwrap();
            outputs.push((name.clone(), ops.read(early).unwrap()));
        }
        let handles: Vec<TensorHandle> = watched.iter().map(|(_, handle, _)| *handle).collect();
        let gradients = ops.gradients(total, &handles).unwrap();
        let (mut positional, mut shared) = (Vec::new(), Vec::new());
        for ((name, _, place), gradient) in watched.iter().zip(gradients) {
            let numbers = ops.read(gradient).unwrap();
            match place {
                Some((shape, axis)) => {
                    positional.push((name.clone(), prefix(&numbers, shape, *axis, upto)));
                }
                None => shared.push((name.clone(), numbers)),
            }
        }
        Run {
            outputs,
            positional,
            shared,
        }
    }
}

/// Equal in every bit, except that a zero equals a zero of the other sign.
fn same(one: f32, other: f32) -> bool {
    one.to_bits() == other.to_bits() || (one == 0.0 && other == 0.0)
}

fn assert_same(found: &[(String, Vec<f32>)], expected: &[(String, Vec<f32>)], label: &str) {
    assert_eq!(found.len(), expected.len(), "{label}");
    for ((name, numbers), (_, wanted)) in found.iter().zip(expected) {
        assert_eq!(numbers.len(), wanted.len(), "{label} {name}");
        if let Some(place) = (0..numbers.len()).find(|&i| !same(numbers[i], wanted[i])) {
            panic!(
                "{label}: {name} at element {place} is {} instead of {}",
                numbers[place], wanted[place]
            );
        }
    }
}

fn assert_finite(found: &[(String, Vec<f32>)], label: &str) {
    for (name, numbers) in found {
        assert!(
            numbers.iter().all(|value| value.is_finite()),
            "{label}: {name} is not finite with ordinary later values: {numbers:?}"
        );
    }
}

/// Every layer of the registry with its example, and the mixing layers with more uses.
fn cases(seed: u64) -> Vec<Case> {
    let registry = standard_registry().unwrap();
    let mut cases: Vec<Case> = registry
        .blocks()
        .filter(|block| block.spec.kind == BlockKind::Layer)
        .map(|block| Case::new(block.spec.id.as_str(), &block.example.params, seed))
        .collect();
    cases.extend(
        mixing_uses()
            .into_iter()
            .map(|(id, given)| Case::new(id, &given, seed)),
    );
    cases
}

#[test]
fn no_value_at_a_later_position_reaches_an_earlier_output_or_gradient() {
    let mut checked = 0usize;
    let mut covered = std::collections::BTreeSet::new();
    for seed in 0..3 {
        for mut case in cases(seed) {
            if case.outputs.is_empty() {
                continue;
            }
            covered.insert(case.label.split(' ').next().unwrap_or_default().to_owned());
            let mut ops = engine_ops(seed);
            let ops = ops.as_mut();
            let inputs = case.inputs.clone();
            for upto in 0..LENGTH - 1 {
                let base = case.run(ops, &inputs, upto);
                let label = format!("{} up to position {upto}", case.label);
                assert_finite(&base.outputs, &label);
                assert_finite(&base.positional, &label);
                assert_finite(&base.shared, &label);
                for fill in Fill::all() {
                    let changed: Vec<Input> = inputs
                        .iter()
                        .map(|input| input.later_filled(upto, fill))
                        .collect();
                    let found = case.run(ops, &changed, upto);
                    let label = format!("{label}, later positions {fill:?}");
                    assert_same(&found.outputs, &base.outputs, &label);
                    assert_same(&found.positional, &base.positional, &label);
                    assert_same(&found.shared, &base.shared, &label);
                    checked += 1;
                }
            }
        }
    }
    // Every standard layer whose output has positions; a layer without positions in its
    // output (such as the source of token ids) has nothing to check here.
    let expected = [
        "std.add",
        "std.attention",
        "std.embedding",
        "std.ffn",
        "std.gelu",
        "std.grouped_attention",
        "std.head",
        "std.layernorm",
        "std.linear",
        "std.moe_router",
        "std.moe_scale",
        "std.position",
        "std.rmsnorm",
        "std.rope",
        "std.swiglu",
        "std.tied_embedding",
        "std.tied_head",
    ];
    let covered: Vec<&str> = covered.iter().map(String::as_str).collect();
    assert_eq!(covered, expected, "the layers checked");
    assert!(checked > 4_000, "{checked}");
}

/// Runs `std.attention` with one head of width 1 and every matrix [[1]] on `input`, or
/// `std.grouped_attention` with two query heads sharing one head over width 4, and returns
/// the output and the gradient of the sum of the first position's output.
fn first_position(id: &str, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let (given, weights) = match id {
        "std.attention" => (
            values(&[("heads", ParamValue::Int(1))]),
            ["query", "key", "value", "out"]
                .map(|name| (name, vec![1, 1], vec![1.0]))
                .to_vec(),
        ),
        _ => {
            let mut identity = vec![0.0; 16];
            for place in 0..4 {
                identity[place * 5] = 1.0;
            }
            (
                values(&[
                    ("heads", ParamValue::Int(2)),
                    ("kv_heads", ParamValue::Int(1)),
                    ("rope", ParamValue::Bool(true)),
                ]),
                vec![
                    ("query", vec![4, 4], identity.clone()),
                    ("key", vec![4, 2], vec![1.0; 8]),
                    ("value", vec![4, 2], vec![1.0; 8]),
                    ("out", vec![4, 4], identity),
                ],
            )
        }
    };
    let registry = standard_registry().unwrap();
    let mut layer = registry
        .get(&id.into())
        .unwrap()
        .build_layer(&given)
        .unwrap();
    let width = weights[0].1[0];
    let start = ops
        .tensor_f32(&[input.len() / width, width], input)
        .unwrap();
    let x = ops.watch(start).unwrap();
    let mut params = Tensors::new();
    for (name, shape, numbers) in &weights {
        params.insert(name, ops.tensor_f32(shape, numbers).unwrap());
    }
    let call = Forward {
        inputs: &Tensors::one("x", x),
        params: &params,
        training: true,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    let first = ops.slice(output, 0, 0, 1).unwrap();
    let total = ops.sum(first).unwrap();
    let gradient = ops.gradients(total, &[x]).unwrap()[0];
    (ops.read(first).unwrap(), ops.read(gradient).unwrap())
}

#[test]
fn extreme_later_values_leave_the_first_position_to_itself() {
    let later = [
        1.0,
        1.0e18,
        1.0e20,
        3.0e38,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    for value in later {
        // One head of width 1, every matrix [[1]]: the first position sees only itself,
        // so its output is its own value and its gradient is 1 for itself, 0 for the
        // later one.
        let (output, gradient) = first_position("std.attention", &[1.0, value]);
        assert_eq!(output, [1.0], "std.attention, later {value}");
        assert_eq!(gradient, [1.0, 0.0], "std.attention, later {value}");

        // Two query heads share one key and value head; the first position mixes only
        // itself: its value 1 + 2 + 3 + 4 in both features of both heads. Its gradient
        // with respect to itself is 4 in every feature and 0 for the later position.
        let row = [value; 4];
        let (output, gradient) = first_position(
            "std.grouped_attention",
            &[1.0, 2.0, 3.0, 4.0, row[0], row[1], row[2], row[3]],
        );
        assert_eq!(output, [10.0; 4], "std.grouped_attention, later {value}");
        let (output, gradient_of_one) = first_position(
            "std.grouped_attention",
            &[1.0, 0.0, 0.0, 0.0, value, 0.0, 0.0, 0.0],
        );
        assert_eq!(output, [1.0; 4], "std.grouped_attention, later {value}");
        assert_eq!(
            gradient_of_one,
            [4.0, 4.0, 4.0, 4.0, 0.0, 0.0, 0.0, 0.0],
            "std.grouped_attention, later {value}"
        );
        assert!(
            gradient[4..].iter().all(|value| *value == 0.0),
            "std.grouped_attention, later {value}: {gradient:?}"
        );
    }
}
