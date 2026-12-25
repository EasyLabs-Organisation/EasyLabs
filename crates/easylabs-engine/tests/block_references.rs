//! The references of the layers of Llama-style models: what each of them says its layer
//! computes, worked out in `f64` apart from the tensor operations. The acceptance check
//! holds a layer to its reference with the parameters of its example only. Here the
//! references meet the engine with many more parameters and shapes, and have to find the
//! faults such a layer can have: angles of another base or of other pairs, no rotation,
//! another grouping of the heads, a bias left out, another choice of experts. Every case
//! is one run of its layer, without a derivative.

mod common;

use common::{tensor_ops::engine_ops, values};
use easylabs_api::{
    Expected, Forward, Generator, HostTensor, HostValues, Layer, Ops, PortTypes, Tensors,
};
use easylabs_engine::standard_registry;
use easylabs_ir::{Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// Tensors in main memory, by name.
type Host = BTreeMap<String, HostTensor>;

/// The parameters of a use of a block.
type Settings = Vec<(&'static str, ParamValue)>;

/// The layer `id` as a graph builds it.
fn layer(id: &str, settings: &[(&'static str, ParamValue)]) -> Box<dyn Layer> {
    let registry = standard_registry().unwrap();
    let block = registry.get(&id.into()).unwrap();
    block.build_layer(&values(settings)).unwrap()
}

/// `count` random numbers in `[-1, 1)` from the stream `name`.
fn draw(name: &str, count: usize) -> Vec<f32> {
    let mut generator = Generator::for_name(11, name);
    (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect()
}

fn floats(shape: &[usize], numbers: Vec<f32>) -> HostTensor {
    HostTensor::f32(shape.to_vec(), numbers).unwrap()
}

/// Features of `shape` as the only input `x`.
fn features(shape: &[usize]) -> Host {
    let numbers = draw("x", shape.iter().product());
    Host::from([("x".to_owned(), floats(shape, numbers))])
}

/// Random numbers for every trainable tensor `layer` declares for `inputs`.
fn trainable(layer: &dyn Layer, inputs: &Host) -> Host {
    let types: PortTypes = inputs
        .iter()
        .map(|(name, tensor)| {
            let shape = tensor.shape().iter().map(|length| Dim::Fixed(*length));
            let tensor_type = TensorType {
                dtype: tensor.dtype(),
                shape: shape.collect(),
            };
            (name.clone(), tensor_type)
        })
        .collect();
    layer.infer(&types).unwrap();
    let declared = layer.declare_params(&types).unwrap();
    declared
        .iter()
        .map(|param| {
            let numbers = draw(&param.name, param.shape.iter().product());
            (param.name.clone(), floats(&param.shape, numbers))
        })
        .collect()
}

/// Every output the engine computes for `layer`.
fn computed(layer: &mut dyn Layer, inputs: &Host, params: &Host) -> BTreeMap<String, Vec<f32>> {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let given = upload(ops, inputs);
    let trained = upload(ops, params);
    let call = Forward {
        inputs: &given,
        params: &trained,
        training: false,
    };
    let outputs = layer.forward(ops, &call).unwrap();
    outputs
        .iter()
        .map(|(name, output)| (name.to_owned(), ops.read(output).unwrap()))
        .collect()
}

fn upload(ops: &mut dyn Ops, tensors: &Host) -> Tensors {
    tensors
        .iter()
        .map(|(name, tensor)| (name.clone(), ops.tensor(tensor).unwrap()))
        .collect()
}

/// What the reference of `layer` gives; `None` where it does not judge.
fn stated(layer: &dyn Layer, inputs: &Host, params: &Host) -> Option<BTreeMap<String, Expected>> {
    layer
        .reference(inputs, params)
        .map(|expected| expected.unwrap())
}

/// How many numbers of `found` lie farther from `expected` than its allowance.
fn outside(found: &BTreeMap<String, Vec<f32>>, expected: &BTreeMap<String, Expected>) -> usize {
    assert!(found.keys().eq(expected.keys()), "the same outputs");
    let mut count = 0;
    for (name, found) in found {
        let expected = &expected[name];
        assert_eq!(found.len(), expected.values.len(), "\"{name}\"");
        assert_eq!(found.len(), expected.allowance.len(), "\"{name}\"");
        for (place, value) in found.iter().enumerate() {
            let off = (f64::from(*value) - expected.values[place]).abs();
            // Not a number counts as outside.
            if off.is_nan() || off > expected.allowance[place] {
                count += 1;
            }
        }
    }
    count
}

/// Requires the reference of the layer `id` to judge a run of it on `inputs`, to agree with
/// the engine, and to allow only a small share of the largest number of every output.
fn agrees(id: &str, settings: &[(&'static str, ParamValue)], inputs: &Host) {
    let mut layer = layer(id, settings);
    let params = trainable(layer.as_ref(), inputs);
    let label = format!("{id} {settings:?} on {:?}", shapes(inputs));
    let expected = stated(layer.as_ref(), inputs, &params)
        .unwrap_or_else(|| panic!("{label}: the reference does not judge"));
    let found = computed(layer.as_mut(), inputs, &params);
    assert_eq!(outside(&found, &expected), 0, "{label}");
    for (name, expected) in &expected {
        let most = |numbers: &[f64]| {
            numbers
                .iter()
                .fold(0.0_f64, |most, value| most.max(value.abs()))
        };
        let (allowed, largest) = (most(&expected.allowance), most(&expected.values));
        assert!(
            allowed <= 1e-3 * largest,
            "{label}: \"{name}\" may be off by {allowed:e}, its largest number is {largest:e}"
        );
    }
}

fn shapes(inputs: &Host) -> Vec<&[usize]> {
    inputs.values().map(HostTensor::shape).collect()
}

#[test]
fn the_rotation_is_what_its_reference_works_out() {
    for (heads, head_width) in [(1, 2), (2, 4), (3, 10)] {
        for theta in [1.0, 10_000.0, 1e7] {
            let settings = [
                ("heads", ParamValue::Int(heads)),
                ("theta", ParamValue::Float(theta)),
            ];
            let width = heads as usize * head_width;
            for shape in [vec![5, width], vec![2, 7, width], vec![2, 3, 4, width]] {
                agrees("std.rope", &settings, &features(&shape));
            }
        }
    }
    // Far positions, where the rounding of the angles counts most.
    agrees(
        "std.rope",
        &[("heads", ParamValue::Int(2))],
        &features(&[2_000, 12]),
    );
}

/// The settings of a grouped attention with `heads` query heads and `kv_heads` heads of
/// keys and values, turned by the base `theta` if there is one.
fn grouped(heads: i64, kv_heads: i64, theta: Option<f64>, bias: bool) -> Settings {
    let mut settings = vec![
        ("heads", ParamValue::Int(heads)),
        ("kv_heads", ParamValue::Int(kv_heads)),
        ("rope", ParamValue::Bool(theta.is_some())),
        ("bias", ParamValue::Bool(bias)),
    ];
    settings.extend(theta.map(|theta| ("theta", ParamValue::Float(theta))));
    settings
}

#[test]
fn attention_is_what_its_reference_works_out() {
    for (heads, kv_heads, head_width) in [(1, 1, 4), (4, 4, 2), (4, 2, 2), (4, 1, 2), (6, 3, 4)] {
        let width = heads as usize * head_width;
        for shape in [vec![1, width], vec![5, width], vec![2, 4, width]] {
            let inputs = features(&shape);
            for theta in [None, Some(10_000.0), Some(100_000.0)] {
                for bias in [false, true] {
                    let settings = grouped(heads, kv_heads, theta, bias);
                    agrees("std.grouped_attention", &settings, &inputs);
                }
            }
            agrees(
                "std.attention",
                &[("heads", ParamValue::Int(heads))],
                &inputs,
            );
        }
    }
    // An odd head width, which only the attention without a rotation takes.
    let inputs = features(&[2, 4, 6]);
    agrees("std.grouped_attention", &grouped(2, 1, None, true), &inputs);
}

#[test]
fn a_wrong_attention_lies_outside_the_reference() {
    const ID: &str = "std.grouped_attention";
    const WIDTH: usize = 16;
    const HEAD: usize = 4;
    let inputs = features(&[2, 5, WIDTH]);
    let right = layer(ID, &grouped(4, 2, Some(10_000.0), true));
    let params = trainable(right.as_ref(), &inputs);
    let expected = stated(right.as_ref(), &inputs, &params).unwrap();
    let missed = |what: &str, settings: Settings, params: &Host| {
        let found = computed(layer(ID, &settings).as_mut(), &inputs, params);
        assert_ne!(outside(&found, &expected), 0, "{what} was not found");
    };

    // The same trainable tensors in a layer that differs in one setting.
    missed("another base", grouped(4, 2, Some(5_000.0), true), &params);
    missed("no rotation", grouped(4, 2, None, true), &params);
    missed("no bias", grouped(4, 2, Some(10_000.0), false), &params);

    // The right layer on trainable tensors in another order computes what a layer with
    // another order of the heads or of the pairs would compute on these.
    let moved = |names: &[&str], order: &dyn Fn(usize) -> usize| -> Host {
        let mut moved = params.clone();
        for name in names {
            let tensor = &params[*name];
            let HostValues::F32(numbers) = tensor.values() else {
                panic!("\"{name}\" holds no f32 values");
            };
            let columns = tensor.shape().last().copied().unwrap();
            let numbers = (0..numbers.len())
                .map(|place| {
                    let (row, column) = (place / columns, place % columns);
                    numbers[row * columns + order(column)]
                })
                .collect();
            moved.insert((*name).to_owned(), floats(tensor.shape(), numbers));
        }
        moved
    };
    // Pairs of neighbours, (0, 1) and (2, 3), instead of the two halves, (0, 2) and (1, 3).
    let neighbours = |column: usize| column / HEAD * HEAD + [0, 2, 1, 3][column % HEAD];
    let turned = ["query", "query_bias", "key", "key_bias"];
    missed(
        "pairs of neighbours",
        grouped(4, 2, Some(10_000.0), true),
        &moved(&turned, &neighbours),
    );
    // The query heads 1 and 2 exchanged, on the way in and on the way out: they read the
    // sources 1 and 0, as in a grouping `h % kv_heads` instead of `h / share`.
    let exchanged = |place: usize| [0, 2, 1, 3][place / HEAD] * HEAD + place % HEAD;
    let mut interleaved = moved(&["query", "query_bias"], &exchanged);
    let HostValues::F32(out) = params["out"].values() else {
        panic!("\"out\" holds no f32 values");
    };
    let rows = (0..WIDTH).flat_map(|row| {
        let start = exchanged(row) * WIDTH;
        out[start..start + WIDTH].iter().copied()
    });
    interleaved.insert("out".to_owned(), floats(&[WIDTH, WIDTH], rows.collect()));
    missed(
        "another grouping",
        grouped(4, 2, Some(10_000.0), true),
        &interleaved,
    );
}

#[test]
fn the_gated_feed_forward_is_what_its_reference_works_out() {
    for hidden in [1, 6, 11] {
        let settings = [("hidden", ParamValue::Int(hidden))];
        for shape in [vec![4], vec![3, 4], vec![2, 3, 5]] {
            agrees("std.swiglu", &settings, &features(&shape));
        }
    }
    // The gate and the widened features exchanged.
    let inputs = features(&[3, 4]);
    let mut layer = layer("std.swiglu", &[("hidden", ParamValue::Int(6))]);
    let params = trainable(layer.as_ref(), &inputs);
    let expected = stated(layer.as_ref(), &inputs, &params).unwrap();
    let mut exchanged = params.clone();
    exchanged.insert("gate".to_owned(), params["up"].clone());
    exchanged.insert("up".to_owned(), params["gate"].clone());
    let found = computed(layer.as_mut(), &inputs, &exchanged);
    assert_ne!(outside(&found, &expected), 0);
}

#[test]
fn a_shared_table_is_looked_up_and_scored_as_its_references_say() {
    let ids = HostTensor::i64(vec![2, 3], vec![4, 0, 6, 6, 1, 3]).unwrap();
    let inputs = Host::from([("x".to_owned(), ids)]);
    let settings = [("vocab", ParamValue::Int(7)), ("width", ParamValue::Int(4))];
    agrees("std.tied_embedding", &settings, &inputs);

    for shape in [vec![4], vec![5, 4], vec![2, 3, 4]] {
        let mut inputs = features(&shape);
        inputs.insert("table".to_owned(), floats(&[7, 4], draw("table", 28)));
        agrees("std.tied_head", &[], &inputs);
    }
}

/// The settings of a router.
fn router(experts: i64, top_k: i64, renormalize: bool) -> Settings {
    vec![
        ("experts", ParamValue::Int(experts)),
        ("top_k", ParamValue::Int(top_k)),
        ("renormalize", ParamValue::Bool(renormalize)),
    ]
}

#[test]
fn the_router_is_what_its_reference_works_out() {
    const ID: &str = "std.moe_router";
    for experts in [1, 2, 5] {
        for top_k in 1..=experts {
            for renormalize in [true, false] {
                let settings = router(experts, top_k, renormalize);
                for shape in [vec![4], vec![6, 4], vec![2, 3, 4]] {
                    agrees(ID, &settings, &features(&shape));
                }
            }
        }
    }
    // Another number of experts kept, and shares of the kept ones instead of all.
    let inputs = features(&[6, 4]);
    let right = layer(ID, &router(5, 2, true));
    let params = trainable(right.as_ref(), &inputs);
    let expected = stated(right.as_ref(), &inputs, &params).unwrap();
    for other in [router(5, 3, true), router(5, 2, false)] {
        let found = computed(layer(ID, &other).as_mut(), &inputs, &params);
        assert_ne!(outside(&found, &expected), 0, "{other:?}");
    }
}

#[test]
fn a_choice_of_experts_that_rounding_decides_is_not_judged() {
    // The experts 1 and 2 have the same column, so the same scores at every position; the
    // third scores a quarter of them.
    let numbers = vec![1.0, 0.5, 0.25, 1.0];
    let inputs = Host::from([("x".to_owned(), floats(&[1, 4], numbers))]);
    let columns = [1.0, 1.0, 0.25].repeat(4);
    let params = Host::from([("weight".to_owned(), floats(&[4, 3], columns))]);
    let judged = |top_k: i64| {
        let layer = layer("std.moe_router", &router(3, top_k, true));
        stated(layer.as_ref(), &inputs, &params).is_some()
    };
    assert!(!judged(1), "one of two equal scores is kept");
    assert!(judged(2), "both of them are kept");
    assert!(judged(3), "every expert is kept");
}

#[test]
fn the_weight_of_an_expert_is_what_its_reference_works_out() {
    let mut inputs = features(&[2, 3, 4]);
    inputs.insert(
        "weights".to_owned(),
        floats(&[2, 3, 3], draw("weights", 18)),
    );
    for expert in 1..=3 {
        let settings = [("expert", ParamValue::Int(expert))];
        agrees("std.moe_scale", &settings, &inputs);
    }
    // The weight of another expert.
    let scale = |expert: i64| layer("std.moe_scale", &[("expert", ParamValue::Int(expert))]);
    let expected = stated(scale(1).as_ref(), &inputs, &Host::new()).unwrap();
    let found = computed(scale(2).as_mut(), &inputs, &Host::new());
    assert_ne!(outside(&found, &expected), 0);
}
