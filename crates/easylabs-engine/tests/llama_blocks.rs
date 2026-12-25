//! The blocks of Llama-style models compute what published models compute. Every expected
//! value here is worked out by hand or by a plain second computation in `f64` loops in
//! this file, never by the engine: the rotary position embedding, the grouped attention,
//! the gated feed-forward, the root mean square norm and the shared output head.

mod common;

use common::{tensor_ops::engine_ops, values};
use easylabs_api::{Forward, Generator, Ops, TensorHandle, Tensors};
use easylabs_engine::standard_registry;
use easylabs_ir::ParamValue;

/// Calls the layer `id` with `params` on the named inputs and the named trainable tensors,
/// each given as shape and values; returns the shape and the values of its output `out`.
fn run(
    ops: &mut dyn Ops,
    id: &str,
    params: &[(&str, ParamValue)],
    inputs: &[(&str, &[usize], &[f32])],
    weights: &[(&str, &[usize], &[f32])],
) -> (Vec<usize>, Vec<f32>) {
    let output = call(ops, id, params, inputs, weights);
    (ops.shape(output).unwrap(), ops.read(output).unwrap())
}

/// The output `out` of the layer `id`, as a handle.
fn call(
    ops: &mut dyn Ops,
    id: &str,
    params: &[(&str, ParamValue)],
    inputs: &[(&str, &[usize], &[f32])],
    weights: &[(&str, &[usize], &[f32])],
) -> TensorHandle {
    let registry = standard_registry().unwrap();
    let mut layer = registry
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .unwrap();
    let mut given = Tensors::new();
    for (name, shape, numbers) in inputs {
        given.insert(name, ops.tensor_f32(shape, numbers).unwrap());
    }
    let mut trainable = Tensors::new();
    for (name, shape, numbers) in weights {
        trainable.insert(name, ops.tensor_f32(shape, numbers).unwrap());
    }
    let call = Forward {
        inputs: &given,
        params: &trainable,
        training: false,
    };
    layer.forward(ops, &call).unwrap().get("out").unwrap()
}

/// Requires `found` to match `expected` within `tolerance` per value, as a share of the
/// value where it is larger than 1: `f32` rounds relative to the size of a number.
fn assert_close(found: &[f32], expected: &[f64], tolerance: f64, label: &str) {
    assert_eq!(found.len(), expected.len(), "{label}");
    for (place, (one, other)) in found.iter().zip(expected).enumerate() {
        assert!(
            (f64::from(*one) - other).abs() <= tolerance * other.abs().max(1.0),
            "{label}: value {place} is {one}, expected {other}\n{found:?}"
        );
    }
}

/// Random numbers in `[-1, 1)` from a generator named `name`.
fn draw(name: &str, count: usize) -> Vec<f32> {
    let mut generator = Generator::for_name(7, name);
    (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect()
}

fn wide(values: &[f32]) -> Vec<f64> {
    values.iter().map(|value| f64::from(*value)).collect()
}

/// `a [rows, inner]` times `b [inner, columns]`, in `f64`.
fn product(a: &[f64], b: &[f64], rows: usize, inner: usize, columns: usize) -> Vec<f64> {
    let mut result = vec![0.0; rows * columns];
    for row in 0..rows {
        for column in 0..columns {
            result[row * columns + column] = (0..inner)
                .map(|place| a[row * inner + place] * b[place * columns + column])
                .sum();
        }
    }
    result
}

/// Turns every head of `rows [length, heads * head_width]` in place by the rotary position
/// embedding with base `theta`, pairing `(i, i + head_width / 2)`, in `f64`.
fn rotate(rows: &mut [f64], length: usize, heads: usize, head_width: usize, theta: f64) {
    let half = head_width / 2;
    let width = heads * head_width;
    for position in 0..length {
        for head in 0..heads {
            let start = position * width + head * head_width;
            for pair in 0..half {
                let angle = position as f64 * theta.powf(-2.0 * pair as f64 / head_width as f64);
                let (first, second) = (rows[start + pair], rows[start + pair + half]);
                rows[start + pair] = first * angle.cos() - second * angle.sin();
                rows[start + pair + half] = first * angle.sin() + second * angle.cos();
            }
        }
    }
}

#[test]
fn the_rotation_turns_pairs_of_the_two_halves_as_worked_out_by_hand() {
    let mut ops = engine_ops(0);
    // One head of four features, base 100000 as in SmolLM2. The pairs are (0, 2) and (1, 3)
    // with the frequencies 100000^0 = 1 and 100000^(-2/4) = 1/sqrt(100000) = 0.0031622777.
    // At position 0 nothing turns. At position 1 the pair (0, 2) = (1, 0) turns by 1:
    // (cos 1, sin 1) = (0.5403023059, 0.8414709848); the pair (1, 3) = (0, 1) turns by
    // 0.0031622777: (-sin, cos) = (-0.0031622724, 0.9999950000).
    let theta = ("theta", ParamValue::Float(100_000.0));
    let input = [0.5, -2.0, 3.25, 4.0, 1.0, 0.0, 0.0, 1.0];
    let (shape, found) = run(
        ops.as_mut(),
        "std.rope",
        &[("heads", ParamValue::Int(1)), theta],
        &[("x", &[2, 4], &input)],
        &[],
    );
    assert_eq!(shape, [2, 4]);
    assert_eq!(
        found[..4],
        input[..4],
        "position 0 is left exactly as it is"
    );
    assert_close(
        &found[4..],
        &[
            0.540_302_305_9,
            -0.003_162_272_4,
            0.841_470_984_8,
            0.999_995_000_0,
        ],
        1e-7,
        "position 1",
    );
}

#[test]
fn the_rotation_agrees_with_a_plain_second_computation() {
    let mut ops = engine_ops(0);
    // Two sequences of six positions, three heads of eight features, the default base.
    let (sequences, length, heads, head_width) = (2, 6, 3, 8);
    let width = heads * head_width;
    let input = draw("rope", sequences * length * width);
    let (_, found) = run(
        ops.as_mut(),
        "std.rope",
        &[("heads", ParamValue::Int(3))],
        &[("x", &[sequences, length, width], &input)],
        &[],
    );
    let mut expected = wide(&input);
    for sequence in expected.chunks_mut(length * width) {
        rotate(sequence, length, heads, head_width, 10_000.0);
    }
    assert_close(&found, &expected, 1e-6, "rope");
}

#[test]
fn far_positions_turn_by_the_angles_of_32_bit_numbers() {
    let mut ops = engine_ops(0);
    // A head of two features has one pair with frequency 1: at position p it turns by p.
    // Published models compute the angle as a 32-bit number; up to 4095 every position is
    // exact there, so the turn equals the one computed in f64.
    let length = 4_096;
    let mut input = Vec::with_capacity(length * 2);
    for _ in 0..length {
        input.extend([1.0, 0.0]);
    }
    let (_, found) = run(
        ops.as_mut(),
        "std.rope",
        &[("heads", ParamValue::Int(1))],
        &[("x", &[length, 2], &input)],
        &[],
    );
    for position in [1, 100, 1_000, 4_095] {
        let angle = position as f64;
        let turned = &found[position * 2..position * 2 + 2];
        assert_close(
            turned,
            &[angle.cos(), angle.sin()],
            1e-7,
            &format!("position {position}"),
        );
    }
}

#[test]
fn the_gated_feed_forward_gives_what_was_worked_out_by_hand() {
    let mut ops = engine_ops(0);
    // Every matrix the identity: the output is silu(x) * x. silu(1) = 1 / (1 + e^-1) =
    // 0.7310585786, times 1; silu(-1) = -1 / (1 + e) = -0.2689414214, times -1.
    let identity = [1.0, 0.0, 0.0, 1.0];
    let (shape, found) = run(
        ops.as_mut(),
        "std.swiglu",
        &[("hidden", ParamValue::Int(2))],
        &[("x", &[1, 2], &[1.0, -1.0])],
        &[
            ("gate", &[2, 2], &identity),
            ("up", &[2, 2], &identity),
            ("down", &[2, 2], &identity),
        ],
    );
    assert_eq!(shape, [1, 2]);
    assert_close(&found, &[0.731_058_578_6, 0.268_941_421_4], 1e-7, "swiglu");
}

#[test]
fn the_gated_feed_forward_agrees_with_a_plain_second_computation() {
    let mut ops = engine_ops(0);
    // Width 4, hidden 6: not a multiple, as in published models.
    let (rows, width, hidden) = (5, 4, 6);
    let input = draw("x", rows * width);
    let gate = draw("gate", width * hidden);
    let up = draw("up", width * hidden);
    let down = draw("down", hidden * width);
    let (_, found) = run(
        ops.as_mut(),
        "std.swiglu",
        &[("hidden", ParamValue::Int(6))],
        &[("x", &[rows, width], &input)],
        &[
            ("gate", &[width, hidden], &gate),
            ("up", &[width, hidden], &up),
            ("down", &[hidden, width], &down),
        ],
    );
    let x = wide(&input);
    let gated = product(&x, &wide(&gate), rows, width, hidden);
    let opened = product(&x, &wide(&up), rows, width, hidden);
    let mixed: Vec<f64> = gated
        .iter()
        .zip(&opened)
        .map(|(g, u)| g / (1.0 + (-g).exp()) * u)
        .collect();
    let expected = product(&mixed, &wide(&down), rows, hidden, width);
    assert_close(&found, &expected, 1e-6, "swiglu");
}

#[test]
fn the_root_mean_square_norm_gives_what_was_worked_out_by_hand() {
    let mut ops = engine_ops(0);
    // [1, 3] with epsilon 1: the mean of the squares is (1 + 9) / 2 = 5, plus 1 gives 6,
    // whose root is 2.4494897428. With the gains [2, 0.5]: [2 / 2.449.., 1.5 / 2.449..] =
    // [0.8164965809, 0.6123724357].
    let (_, found) = run(
        ops.as_mut(),
        "std.rmsnorm",
        &[("epsilon", ParamValue::Float(1.0))],
        &[("x", &[1, 2], &[1.0, 3.0])],
        &[("gain", &[2], &[2.0, 0.5])],
    );
    assert_close(&found, &[0.816_496_580_9, 0.612_372_435_7], 1e-7, "rmsnorm");
}

#[test]
fn the_root_mean_square_norm_agrees_with_a_plain_second_computation() {
    let mut ops = engine_ops(0);
    let (rows, width) = (4, 6);
    let input = draw("x", rows * width);
    let gain = draw("gain", width);
    let (_, found) = run(
        ops.as_mut(),
        "std.rmsnorm",
        &[],
        &[("x", &[rows, width], &input)],
        &[("gain", &[width], &gain)],
    );
    let mut expected = Vec::new();
    for row in wide(&input).chunks(width) {
        let mean = row.iter().map(|value| value * value).sum::<f64>() / width as f64;
        let scale = 1.0 / (mean + 1e-5).sqrt();
        expected.extend(
            row.iter()
                .zip(&gain)
                .map(|(x, g)| x * scale * f64::from(*g)),
        );
    }
    assert_close(&found, &expected, 1e-6, "rmsnorm");
}

/// The matrices of an attention: `query` and `out` `[width, width]`, `key` and `value`
/// `[width, kv_width]`.
struct Matrices {
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    out: Vec<f32>,
    /// The biases of queries, keys and values, if the attention adds any.
    biases: Option<[Vec<f32>; 3]>,
}

impl Matrices {
    fn draw(width: usize, kv_width: usize) -> Self {
        Self {
            query: draw("query", width * width),
            key: draw("key", width * kv_width),
            value: draw("value", width * kv_width),
            out: draw("out", width * width),
            biases: None,
        }
    }

    /// The same keys and values for `heads` query heads of `head_width`, each query head
    /// with a copy of the key and value head of its group: what an attention without
    /// groups needs to compute the same.
    fn spread(&self, width: usize, heads: usize, kv_heads: usize) -> Self {
        let head_width = width / heads;
        let kv_width = head_width * kv_heads;
        let share = heads / kv_heads;
        let copy = |matrix: &[f32]| {
            let mut wider = vec![0.0; width * width];
            for row in 0..width {
                for head in 0..heads {
                    let group = head / share;
                    for feature in 0..head_width {
                        wider[row * width + head * head_width + feature] =
                            matrix[row * kv_width + group * head_width + feature];
                    }
                }
            }
            wider
        };
        Self {
            query: self.query.clone(),
            key: copy(&self.key),
            value: copy(&self.value),
            out: self.out.clone(),
            biases: None,
        }
    }
}

/// The output of `id` with these matrices for `input [length, width]`.
fn attend(
    ops: &mut dyn Ops,
    id: &str,
    params: &[(&str, ParamValue)],
    input: &[f32],
    shape: &[usize],
    matrices: &Matrices,
) -> Vec<f32> {
    let width = shape[shape.len() - 1];
    let kv_width = matrices.key.len() / width;
    let (square, narrow) = ([width, width], [width, kv_width]);
    let mut weights: Vec<(&str, &[usize], &[f32])> = vec![
        ("query", &square, &matrices.query),
        ("key", &narrow, &matrices.key),
        ("value", &narrow, &matrices.value),
        ("out", &square, &matrices.out),
    ];
    let (one, shared) = ([width], [kv_width]);
    if let Some([query, key, value]) = &matrices.biases {
        weights.extend([
            ("query_bias", one.as_slice(), query.as_slice()),
            ("key_bias", shared.as_slice(), key.as_slice()),
            ("value_bias", shared.as_slice(), value.as_slice()),
        ]);
    }
    run(ops, id, params, &[("x", shape, input)], &weights).1
}

fn grouped(heads: i64, kv_heads: i64, rope: bool) -> Vec<(&'static str, ParamValue)> {
    vec![
        ("heads", ParamValue::Int(heads)),
        ("kv_heads", ParamValue::Int(kv_heads)),
        ("rope", ParamValue::Bool(rope)),
    ]
}

#[test]
fn as_many_key_heads_as_query_heads_and_no_rotation_is_the_attention_without_groups() {
    let mut ops = engine_ops(0);
    let (sequences, length, width) = (2, 5, 8);
    let input = draw("x", sequences * length * width);
    let matrices = Matrices::draw(width, width);
    let shape = [sequences, length, width];
    let without_groups = attend(
        ops.as_mut(),
        "std.attention",
        &[("heads", ParamValue::Int(4))],
        &input,
        &shape,
        &matrices,
    );
    let with_groups = attend(
        ops.as_mut(),
        "std.grouped_attention",
        &grouped(4, 4, false),
        &input,
        &shape,
        &matrices,
    );
    assert_close(&with_groups, &wide(&without_groups), 1e-6, "four heads");
    let same_bits = with_groups
        .iter()
        .zip(&without_groups)
        .all(|(one, other)| one.to_bits() == other.to_bits());
    eprintln!("grouped attention with one query head per group, bit for bit equal: {same_bits}");

    // The rotation switched on changes the result; with a single position it turns
    // nothing, so it changes nothing there.
    let turned = attend(
        ops.as_mut(),
        "std.grouped_attention",
        &grouped(4, 4, true),
        &input,
        &shape,
        &matrices,
    );
    assert!(
        turned
            .iter()
            .zip(&with_groups)
            .any(|(one, other)| (one - other).abs() > 1e-3)
    );
    let first = &input[..width];
    let one_position = |ops: &mut dyn Ops, rope: bool| {
        attend(
            ops,
            "std.grouped_attention",
            &grouped(4, 4, rope),
            first,
            &[1, 1, width],
            &matrices,
        )
    };
    let plain = one_position(ops.as_mut(), false);
    assert_eq!(one_position(ops.as_mut(), true), plain);
}

#[test]
fn query_heads_of_one_group_read_the_same_key_and_value_head() {
    let mut ops = engine_ops(0);
    // Four query heads in two groups: heads 0 and 1 read key head 0, heads 2 and 3 key
    // head 1. The attention without groups computes the same with each key and value head
    // copied to the query heads of its group.
    let (length, width, heads, kv_heads) = (6, 8, 4, 2);
    let input = draw("x", length * width);
    let matrices = Matrices::draw(width, width / heads * kv_heads);
    let with_groups = attend(
        ops.as_mut(),
        "std.grouped_attention",
        &grouped(4, 2, false),
        &input,
        &[length, width],
        &matrices,
    );
    let copied = attend(
        ops.as_mut(),
        "std.attention",
        &[("heads", ParamValue::Int(4))],
        &input,
        &[length, width],
        &matrices.spread(width, heads, kv_heads),
    );
    assert_close(&with_groups, &wide(&copied), 1e-6, "two groups");
}

/// The grouped attention for one sequence `x [length, width]`, computed with plain loops
/// in `f64`.
fn second_attention(
    x: &[f64],
    matrices: &Matrices,
    length: usize,
    width: usize,
    heads: usize,
    kv_heads: usize,
    theta: f64,
) -> Vec<f64> {
    let head_width = width / heads;
    let kv_width = head_width * kv_heads;
    let share = heads / kv_heads;
    let mut queries = product(x, &wide(&matrices.query), length, width, width);
    let mut keys = product(x, &wide(&matrices.key), length, width, kv_width);
    let mut values = product(x, &wide(&matrices.value), length, width, kv_width);
    if let Some(biases) = &matrices.biases {
        for (projected, bias) in [&mut queries, &mut keys, &mut values]
            .into_iter()
            .zip(biases)
        {
            let columns = bias.len();
            for (place, value) in projected.iter_mut().enumerate() {
                *value += f64::from(bias[place % columns]);
            }
        }
    }
    rotate(&mut queries, length, heads, head_width, theta);
    rotate(&mut keys, length, kv_heads, head_width, theta);
    let mut mixed = vec![0.0; length * width];
    for head in 0..heads {
        let group = head / share;
        for position in 0..length {
            let scores: Vec<f64> = (0..=position)
                .map(|earlier| {
                    (0..head_width)
                        .map(|feature| {
                            queries[position * width + head * head_width + feature]
                                * keys[earlier * kv_width + group * head_width + feature]
                        })
                        .sum::<f64>()
                        / (head_width as f64).sqrt()
                })
                .collect();
            let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let powers: Vec<f64> = scores.iter().map(|score| (score - largest).exp()).collect();
            let total: f64 = powers.iter().sum();
            for feature in 0..head_width {
                mixed[position * width + head * head_width + feature] = powers
                    .iter()
                    .enumerate()
                    .map(|(earlier, power)| {
                        power / total * values[earlier * kv_width + group * head_width + feature]
                    })
                    .sum();
            }
        }
    }
    product(&mixed, &wide(&matrices.out), length, width, width)
}

#[test]
fn the_grouped_attention_with_rotation_agrees_with_a_plain_second_computation() {
    let mut ops = engine_ops(0);
    // Two sequences of seven positions; six query heads of four features in three groups,
    // as SmolLM2 has nine heads in three groups; the base of SmolLM2.
    let (sequences, length, heads, kv_heads, head_width) = (2, 7, 6, 3, 4);
    let width = heads * head_width;
    let input = draw("x", sequences * length * width);
    let matrices = Matrices::draw(width, head_width * kv_heads);
    let mut params = grouped(6, 3, true);
    params.push(("theta", ParamValue::Float(100_000.0)));
    let found = attend(
        ops.as_mut(),
        "std.grouped_attention",
        &params,
        &input,
        &[sequences, length, width],
        &matrices,
    );
    let mut expected = Vec::new();
    for sequence in wide(&input).chunks(length * width) {
        expected.extend(second_attention(
            sequence, &matrices, length, width, heads, kv_heads, 100_000.0,
        ));
    }
    assert_close(&found, &expected, 2e-6, "grouped attention");
}

#[test]
fn a_bias_is_added_to_queries_keys_and_values_before_the_rotation() {
    let mut ops = engine_ops(0);
    // Qwen-style models add a bias to queries, keys and values. It belongs before the
    // rotation: the second computation adds it there, and a bias added after the rotation
    // would give other scores from the second position on.
    let (length, heads, kv_heads, head_width) = (5, 4, 2, 4);
    let width = heads * head_width;
    let kv_width = kv_heads * head_width;
    let input = draw("x", length * width);
    let mut matrices = Matrices::draw(width, kv_width);
    matrices.biases = Some([
        draw("query_bias", width),
        draw("key_bias", kv_width),
        draw("value_bias", kv_width),
    ]);
    let mut params = grouped(4, 2, true);
    params.push(("bias", ParamValue::Bool(true)));
    let found = attend(
        ops.as_mut(),
        "std.grouped_attention",
        &params,
        &input,
        &[length, width],
        &matrices,
    );
    let expected = second_attention(
        &wide(&input),
        &matrices,
        length,
        width,
        heads,
        kv_heads,
        10_000.0,
    );
    assert_close(&found, &expected, 2e-6, "grouped attention with biases");
}

#[test]
fn the_shared_head_scores_tokens_with_the_rows_of_the_embedding_table() {
    let mut ops = engine_ops(0);
    // The table [[1, 0], [0, 1], [2, 3]] scores the features [3, 7] with 3, 7 and
    // 2 * 3 + 3 * 7 = 27, without a bias.
    let table = [1.0, 0.0, 0.0, 1.0, 2.0, 3.0];
    let (shape, found) = run(
        ops.as_mut(),
        "std.tied_head",
        &[],
        &[("x", &[1, 1, 2], &[3.0, 7.0]), ("table", &[3, 2], &table)],
        &[],
    );
    assert_eq!(shape, [1, 1, 3]);
    assert_eq!(found, [3.0, 7.0, 27.0]);

    // The embedding hands on exactly the table it looks rows up in.
    let ops = ops.as_mut();
    let registry = standard_registry().unwrap();
    let mut layer = registry
        .get(&"std.tied_embedding".into())
        .unwrap()
        .build_layer(&values(&[
            ("vocab", ParamValue::Int(3)),
            ("width", ParamValue::Int(2)),
        ]))
        .unwrap();
    let ids = ops.tensor_i64(&[1, 2], &[2, 0]).unwrap();
    let weight = ops.tensor_f32(&[3, 2], &table).unwrap();
    let outputs = layer
        .forward(
            ops,
            &Forward {
                inputs: &Tensors::one("x", ids),
                params: &Tensors::one("weight", weight),
                training: false,
            },
        )
        .unwrap();
    let rows = outputs.get("out").unwrap();
    assert_eq!(ops.shape(rows).unwrap(), [1, 2, 2]);
    assert_eq!(ops.read(rows).unwrap(), [2.0, 3.0, 1.0, 0.0]);
    assert_eq!(ops.read(outputs.get("table").unwrap()).unwrap(), table);
}
