//! The standard blocks: each passes the acceptance check with the engine's own tensor
//! operations, and each layer and the loss compute what their descriptions say. The
//! optimizers and schedules are in `recipe_blocks.rs`.

mod acceptance;
mod common;

use common::{block_runs::run_block, values};
use easylabs_api::{Forward, Ops, OpsError, PortTypes, Registry, Tensors};
use easylabs_engine::{BurnEngine, register_standard_blocks, standard_registry};
use easylabs_ir::{BlockId, DType, DeviceChoice, Dim, ParamValue, TensorType};

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

fn features(shape: &[usize]) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: shape.iter().map(|length| Dim::Fixed(*length)).collect(),
    }
}

fn close(found: &[f32], expected: &[f32]) {
    assert_eq!(
        found.len(),
        expected.len(),
        "{found:?} against {expected:?}"
    );
    for (one, other) in found.iter().zip(expected) {
        assert!((one - other).abs() < 1e-5, "{found:?} against {expected:?}");
    }
}

/// Builds the layer `id`, declares its trainable tensors for an input `x` of `input`, fills
/// them with `fill` and calls it.
fn run_layer(
    registry: &Registry,
    id: &str,
    params: &[(&str, ParamValue)],
    input: (&[usize], &[f32]),
    fill: impl Fn(&str, usize) -> Vec<f32>,
) -> (Vec<usize>, Vec<f32>) {
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    let block = registry.get(&BlockId::new(id)).unwrap();
    let mut layer = block.build_layer(&values(params)).unwrap();
    let types = PortTypes::from([("x".to_owned(), features(input.0))]);
    let mut tensors = Tensors::new();
    for declared in layer.declare_params(&types).unwrap() {
        let count: usize = declared.shape.iter().product();
        let tensor = ops
            .tensor_f32(&declared.shape, &fill(&declared.name, count))
            .unwrap();
        tensors.insert(&declared.name, tensor);
    }
    let given = ops.tensor_f32(input.0, input.1).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", given),
        params: &tensors,
        training: true,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    (ops.shape(output).unwrap(), ops.read(output).unwrap())
}

#[test]
fn the_registry_holds_the_twenty_three_standard_blocks() {
    let registry = standard_registry().unwrap();
    let ids: Vec<String> = registry.specs().map(|spec| spec.id.to_string()).collect();
    assert_eq!(
        ids,
        [
            "std.adamw",
            "std.add",
            "std.attention",
            "std.constant",
            "std.cosine",
            "std.cross_entropy",
            "std.embedding",
            "std.ffn",
            "std.gelu",
            "std.grouped_attention",
            "std.head",
            "std.input_ids",
            "std.layernorm",
            "std.linear",
            "std.moe_router",
            "std.moe_scale",
            "std.position",
            "std.rmsnorm",
            "std.rope",
            "std.sgd",
            "std.swiglu",
            "std.tied_embedding",
            "std.tied_head",
        ]
    );
    let mut taken = standard_registry().unwrap();
    let error = register_standard_blocks(&mut taken).unwrap_err();
    assert_eq!(error.code(), "EL-API-201");
}

/// The seed 0 is the one a check has if none is given. Twelve more seeds are run in
/// `acceptance_burn.rs`.
mod every_standard_block_passes_with_the_seeds_0_to_3 {
    crate::acceptance::every_standard_block!(0..4);
}

#[test]
fn a_linear_layer_is_a_matrix_product_plus_a_bias() {
    let registry = standard_registry().unwrap();
    let fill = |name: &str, _: usize| match name {
        // [inputs, outputs]: output 0 = x0 + 2 * x1, output 1 = -x0, output 2 = 0.5 * x1
        "weight" => vec![1.0, -1.0, 0.0, 2.0, 0.0, 0.5],
        _ => vec![10.0, 20.0, 30.0],
    };
    let input: (&[usize], &[f32]) = (&[2, 1, 2], &[1.0, 2.0, 3.0, -1.0]);
    let width = [("width", ParamValue::Int(3))];
    let (shape, output) = run_layer(&registry, "std.linear", &width, input, fill);
    assert_eq!(shape, [2, 1, 3]);
    close(&output, &[15.0, 19.0, 31.0, 11.0, 17.0, 29.5]);

    let no_bias = [
        ("width", ParamValue::Int(3)),
        ("bias", ParamValue::Bool(false)),
    ];
    let (_, output) = run_layer(&registry, "std.linear", &no_bias, input, fill);
    close(&output, &[5.0, -1.0, 1.0, 1.0, -3.0, -0.5]);

    let vocab = [("vocab", ParamValue::Int(3))];
    let (_, head) = run_layer(&registry, "std.head", &vocab, input, fill);
    close(&head, &[15.0, 19.0, 31.0, 11.0, 17.0, 29.5]);
}

#[test]
fn the_norms_bring_every_position_to_a_common_size() {
    let registry = standard_registry().unwrap();
    let input: (&[usize], &[f32]) = (&[2, 4], &[1.0, 2.0, 3.0, 4.0, -10.0, 0.0, 10.0, 0.0]);
    let fill = |name: &str, count: usize| match name {
        "gain" => vec![1.0; count],
        _ => vec![0.0; count],
    };
    let (_, output) = run_layer(&registry, "std.layernorm", &[], input, fill);
    for row in output.chunks(4) {
        let mean = row.iter().sum::<f32>() / 4.0;
        let spread = row.iter().map(|value| value * value).sum::<f32>() / 4.0;
        assert!(mean.abs() < 1e-5, "{row:?}");
        assert!((spread - 1.0).abs() < 1e-3, "{row:?}");
    }
    let (_, output) = run_layer(&registry, "std.rmsnorm", &[], input, fill);
    for (row, given) in output.chunks(4).zip(input.1.chunks(4)) {
        let size = (given.iter().map(|value| value * value).sum::<f32>() / 4.0).sqrt();
        let expected: Vec<f32> = given.iter().map(|value| value / size).collect();
        close(row, &expected);
    }
}

#[test]
fn attention_never_looks_at_a_later_position() {
    let registry = standard_registry().unwrap();
    let fill = |name: &str, count: usize| {
        let mut generator = easylabs_api::Generator::for_name(3, name);
        (0..count).map(|_| generator.uniform(-0.7, 0.7)).collect()
    };
    let heads = [("heads", ParamValue::Int(2))];
    let first: Vec<f32> = (0..12).map(|place| (place as f32 * 0.9).sin()).collect();
    let mut changed = first.clone();
    // Another last position: positions 0 and 1 must not notice.
    for value in &mut changed[8..] {
        *value += 1.0;
    }
    let (shape, one) = run_layer(
        &registry,
        "std.attention",
        &heads,
        (&[1, 3, 4], &first),
        fill,
    );
    let (_, other) = run_layer(
        &registry,
        "std.attention",
        &heads,
        (&[1, 3, 4], &changed),
        fill,
    );
    assert_eq!(shape, [1, 3, 4]);
    assert_eq!(one[..8], other[..8]);
    assert_ne!(one[8..], other[8..]);
    // The first position sees only itself: its output does not depend on position 1 either.
    let mut changed = first.clone();
    changed[5] -= 2.0;
    let (_, other) = run_layer(
        &registry,
        "std.attention",
        &heads,
        (&[1, 3, 4], &changed),
        fill,
    );
    assert_eq!(one[..4], other[..4]);
    assert_ne!(one[4..8], other[4..8]);
}

#[test]
fn the_position_layer_adds_one_row_per_position() {
    let registry = standard_registry().unwrap();
    let fill = |_: &str, count: usize| (0..count).map(|place| place as f32).collect();
    let context = [("context", ParamValue::Int(5))];
    let input: (&[usize], &[f32]) = (&[2, 2, 3], &[0.5; 12]);
    let (_, output) = run_layer(&registry, "std.position", &context, input, fill);
    let row: [f32; 6] = [0.5, 1.5, 2.5, 3.5, 4.5, 5.5];
    close(&output, &[row, row].concat());
}

#[test]
fn the_embedding_looks_up_one_row_per_token() {
    let registry = standard_registry().unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    let block = registry.get(&"std.embedding".into()).unwrap();
    let params = values(&[("vocab", ParamValue::Int(4)), ("width", ParamValue::Int(2))]);
    let mut layer = block.build_layer(&params).unwrap();
    let table: Vec<f32> = (0..8).map(|place| place as f32).collect();
    let table = ops.tensor_f32(&[4, 2], &table).unwrap();
    let ids = ops.tensor_i64(&[2, 2], &[3, 0, 1, 3]).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", ids),
        params: &Tensors::one("weight", table),
        training: true,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    assert_eq!(ops.shape(output).unwrap(), [2, 2, 2]);
    assert_eq!(
        ops.read(output).unwrap(),
        [6.0, 7.0, 0.0, 1.0, 2.0, 3.0, 6.0, 7.0]
    );

    let outside = ops.tensor_i64(&[1], &[4]).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", outside),
        params: &Tensors::one("weight", table),
        training: true,
    };
    assert_eq!(layer.forward(ops, &call).unwrap_err().code(), "EL-API-005");
}

#[test]
fn the_cross_entropy_is_the_surprise_about_the_right_token() {
    let registry = standard_registry().unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    let mut loss = registry
        .loss(&common::block_use("std.cross_entropy", &[]))
        .unwrap();
    // Equal scores for four tokens: every token has a share of one quarter.
    let even = ops.tensor_f32(&[2, 3, 4], &[0.3; 24]).unwrap();
    let targets = ops.tensor_i64(&[2, 3], &[0, 1, 2, 3, 0, 1]).unwrap();
    let value = loss.loss(ops, even, targets).unwrap();
    assert_eq!(ops.shape(value).unwrap(), Vec::<usize>::new());
    close(&ops.read(value).unwrap(), &[4.0_f32.ln()]);

    // A model that is sure and right has a loss near 0; sure and wrong, a large one.
    let sure = ops.tensor_f32(&[1, 2], &[30.0, 0.0]).unwrap();
    let right = ops.tensor_i64(&[1], &[0]).unwrap();
    let wrong = ops.tensor_i64(&[1], &[1]).unwrap();
    let value = loss.loss(ops, sure, right).unwrap();
    close(&ops.read(value).unwrap(), &[0.0]);
    let value = loss.loss(ops, sure, wrong).unwrap();
    close(&ops.read(value).unwrap(), &[30.0]);

    let scores = TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(4)],
    };
    let ids = TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Symbol("batch".to_owned())],
    };
    loss.accepts(&scores, &ids).unwrap();
    assert_eq!(
        loss.accepts(&scores, &scores).unwrap_err().code(),
        "EL-API-104"
    );
    assert_eq!(loss.accepts(&ids, &ids).unwrap_err().code(), "EL-API-104");
    let other_shape = TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Fixed(2)],
    };
    assert_eq!(
        loss.accepts(&scores, &other_shape).unwrap_err().code(),
        "EL-API-104"
    );
}

#[test]
fn the_input_holds_token_ids_to_the_vocabulary_exactly() {
    // The case: a vocabulary of 2^24 + 1 entries. As `f32`, its last id 2^24
    // and the first id outside it, 2^24 + 1, are the same number.
    let registry = standard_registry().unwrap();
    let block = registry.get(&BlockId::new("std.input_ids")).unwrap();
    let params = [
        ("vocab", ParamValue::Int(16_777_217)),
        ("context", ParamValue::Int(4)),
    ];
    let mut layer = block.build_layer(&values(&params)).unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let mut run = |ids: &[i64]| {
        let ops = ops.as_mut();
        let given = ops.tensor_i64(&[1, ids.len()], ids).unwrap();
        let call = Forward {
            inputs: &Tensors::one("ids", given),
            params: &Tensors::new(),
            training: false,
        };
        layer
            .forward(ops, &call)
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    assert_eq!(run(&[0, 16_777_216]), Ok(()));
    let refused = run(&[16_777_217, 3]).unwrap_err();
    assert!(refused.contains("holds the token 16777217"), "{refused}");
    let refused = run(&[2, -1]).unwrap_err();
    assert!(refused.contains("holds the token -1"), "{refused}");
}

/// The tests on a graphics card rely on this comparison; here it runs without a card. The
/// same block agrees with itself, and no number of it can be off without being noticed.
#[test]
fn a_block_that_gives_another_number_on_another_device_is_noticed() {
    let registry = standard_registry().unwrap();
    for block in registry.blocks() {
        let id = &block.spec.id;
        let run = || {
            let mut ops = cpu_ops(0).unwrap();
            run_block(block, &block.example.sizes, 0, ops.as_mut()).unwrap()
        };
        let expected = run();
        assert!(expected.count() > 0, "{id}");
        assert_eq!(run().compare(&expected), Ok(0.0), "{id}");
        for place in 0..expected.count() {
            let mut off = expected.clone();
            off.disturb(place);
            assert!(off.compare(&expected).is_err(), "{id}, number {place}");
        }
    }
}
