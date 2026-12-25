//! A position never sees a later one. For the attention on its own, for its gradient and
//! for the whole reference transformer block: no change at a position `j` changes any
//! output at a position `i < j`, also when the attention scores are huge.

mod common;

use common::{
    BATCH, CONTEXT, Scratch, Setup, Task, VOCAB, checked, saved_bytes, tensor_ops::engine_ops,
    train, transformer_block, values,
};
use easylabs_api::{
    Batch, Forward, Generator, HostTensor, HostValues, Ops, Session, TARGET, TensorHandle, Tensors,
};
use easylabs_engine::standard_registry;
use easylabs_ir::ParamValue;
use std::fs;

/// The output of `std.attention` with `heads` heads for `input`; the four matrices are
/// `query`, `key`, `value` and `out`.
fn attend(
    ops: &mut dyn Ops,
    heads: i64,
    input: TensorHandle,
    matrices: [TensorHandle; 4],
) -> TensorHandle {
    let registry = standard_registry().unwrap();
    let mut layer = registry
        .get(&"std.attention".into())
        .unwrap()
        .build_layer(&values(&[("heads", ParamValue::Int(heads))]))
        .unwrap();
    let mut params = Tensors::new();
    for (name, matrix) in ["query", "key", "value", "out"].into_iter().zip(matrices) {
        params.insert(name, matrix);
    }
    let call = Forward {
        inputs: &Tensors::one("x", input),
        params: &params,
        training: true,
    };
    layer.forward(ops, &call).unwrap().get("out").unwrap()
}

/// The softmax of `scores`, in `f64`.
fn shares(scores: &[f64]) -> Vec<f64> {
    let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let powers: Vec<f64> = scores.iter().map(|score| (score - largest).exp()).collect();
    let total: f64 = powers.iter().sum();
    powers.iter().map(|power| power / total).collect()
}

#[test]
fn the_first_position_sees_only_itself_however_large_the_scores_are() {
    // A counterexample: one head of width 1, every matrix [[1]]. The
    // first position may only see itself, so its output is its own value, 50000.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let one = ops.tensor_f32(&[1, 1], &[1.0]).unwrap();
    for (later, second) in [(100_000.0, 100_000.0), (0.0, 25_000.0)] {
        let input = ops.tensor_f32(&[2, 1], &[50_000.0, later]).unwrap();
        let output = attend(ops, 1, input, [one; 4]);
        assert_eq!(
            ops.read(output).unwrap(),
            [50_000.0, second],
            "the later value {later}"
        );
    }
    for later in [-100_000.0, 1.0e18] {
        let input = ops.tensor_f32(&[2, 1], &[50_000.0, later]).unwrap();
        let output = attend(ops, 1, input, [one; 4]);
        assert_eq!(
            ops.read(output).unwrap()[0],
            50_000.0,
            "the later value {later}"
        );
    }
}

#[test]
fn a_later_position_takes_its_share_of_every_earlier_one() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    // One head over two features, every matrix the identity: the second position scores
    // the first with 0 and itself with 1, divided by the square root of 2.
    let identity = ops.tensor_f32(&[2, 2], &[1.0, 0.0, 0.0, 1.0]).unwrap();
    let output = attend(ops, 1, identity, [identity; 4]);
    let mixed = shares(&[0.0, 1.0 / 2.0_f64.sqrt()]);
    let expected = [1.0, 0.0, mixed[0], mixed[1]];
    let found = ops.read(output).unwrap();
    for (one, other) in found.iter().zip(expected) {
        assert!((f64::from(*one) - other).abs() < 1e-6, "{found:?}");
    }

    // Two heads of width 1 with other data: each head mixes its own feature.
    let rows = [[1.0, 2.0], [3.0, -1.0]];
    let input = ops
        .tensor_f32(&[2, 2], &[rows[0][0], rows[0][1], rows[1][0], rows[1][1]])
        .unwrap();
    let output = attend(ops, 2, input, [identity; 4]);
    let found = ops.read(output).unwrap();
    for head in 0..2 {
        let first = f64::from(rows[0][head]);
        let second = f64::from(rows[1][head]);
        let mixed = shares(&[second * first, second * second]);
        let expected = [first, mixed[0] * first + mixed[1] * second];
        for (position, value) in expected.into_iter().enumerate() {
            let one = f64::from(found[position * 2 + head]);
            assert!((one - value).abs() < 1e-5, "head {head}: {found:?}");
        }
    }
}

#[test]
fn no_gradient_flows_from_a_later_position_into_an_earlier_output() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    // The same counterexample once more, now for the derivative of the first
    // output with respect to the input.
    let one = ops.tensor_f32(&[1, 1], &[1.0]).unwrap();
    let start = ops.tensor_f32(&[2, 1], &[50_000.0, 100_000.0]).unwrap();
    let input = ops.watch(start).unwrap();
    let output = attend(ops, 1, input, [one; 4]);
    let first = ops.slice(output, 0, 0, 1).unwrap();
    let total = ops.sum(first).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    assert_eq!(ops.read(gradient).unwrap(), [1.0, 0.0]);

    // Ordinary values: four positions, two heads. The output at position `i` has a
    // gradient of exactly zero with respect to every later position.
    let (length, width) = (4, 4);
    let mut generator = Generator::for_name(9, "causal");
    let mut draw =
        |count: usize| -> Vec<f32> { (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect() };
    let matrices = [(); 4].map(|()| {
        ops.tensor_f32(&[width, width], &draw(width * width))
            .unwrap()
    });
    let given = draw(length * width);
    for position in 0..length {
        let start = ops.tensor_f32(&[1, length, width], &given).unwrap();
        let input = ops.watch(start).unwrap();
        let output = attend(ops, 2, input, matrices);
        let row = ops.slice(output, 1, position, 1).unwrap();
        let total = ops.sum(row).unwrap();
        let gradient = ops.gradients(total, &[input]).unwrap()[0];
        let gradient = ops.read(gradient).unwrap();
        let (seen, unseen) = gradient.split_at((position + 1) * width);
        assert!(
            unseen.iter().all(|value| value.to_bits() == 0),
            "position {position}: {gradient:?}"
        );
        assert!(
            seen.iter().any(|value| *value != 0.0),
            "position {position}: {gradient:?}"
        );
    }
}

/// The scores of the model for the token ids `ids`, `[BATCH, CONTEXT, VOCAB]`.
fn scores(session: &mut dyn Session, ids: &[i64], targets: &[i64]) -> Vec<f32> {
    let shape = vec![BATCH, CONTEXT];
    let batch = Batch::from([
        (
            "ids".to_owned(),
            HostTensor::i64(shape.clone(), ids.to_vec()).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(shape, targets.to_vec()).unwrap(),
        ),
    ]);
    let report = session.eval(&batch).unwrap();
    let [output] = report.outputs.as_slice() else {
        panic!("one output was expected, found {}", report.outputs.len());
    };
    assert_eq!(output.shape(), [BATCH, CONTEXT, VOCAB]);
    let HostValues::F32(found) = output.values() else {
        panic!("the scores are numbers");
    };
    assert!(found.iter().all(|value| value.is_finite()));
    found.clone()
}

/// Changes one token at a time and requires that no score at an earlier position of the
/// same sequence and no score of another sequence changes in any bit.
fn assert_causal(session: &mut dyn Session, label: &str) {
    let (ids, targets) = Task::new(5).next_rows();
    let before = scores(session, &ids, &targets);
    let row_of = |sequence: usize, place: usize| {
        let start = (sequence * CONTEXT + place) * VOCAB;
        start..start + VOCAB
    };
    for (changed_sequence, changed_place) in [(0, 0), (5, 1), (3, 7), (7, CONTEXT - 1)] {
        let mut changed = ids.clone();
        let at = changed_sequence * CONTEXT + changed_place;
        // A shift between 1 and CONTEXT, below VOCAB: always another token.
        changed[at] = (changed[at] + 1 + changed_place as i64) % VOCAB as i64;
        let after = scores(session, &changed, &targets);
        for sequence in 0..BATCH {
            for place in 0..CONTEXT {
                let same = before[row_of(sequence, place)]
                    .iter()
                    .zip(&after[row_of(sequence, place)])
                    .all(|(one, other)| one.to_bits() == other.to_bits());
                if sequence != changed_sequence || place < changed_place {
                    assert!(
                        same,
                        "{label}: the token at position {changed_place} of sequence \
                         {changed_sequence} changed the scores at position {place} of \
                         sequence {sequence}"
                    );
                }
                if sequence == changed_sequence && place == changed_place {
                    assert!(!same, "{label}: the changed token itself had no effect");
                }
            }
        }
    }
}

/// The bytes of a checkpoint with every number of the tensor `name` multiplied by `factor`.
fn scaled(bytes: &[u8], name: &str, factor: f32) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let range = &header[name]["data_offsets"];
    let start = 8 + length + usize::try_from(range[0].as_u64().unwrap()).unwrap();
    let end = 8 + length + usize::try_from(range[1].as_u64().unwrap()).unwrap();
    let mut changed = bytes.to_vec();
    for number in changed[start..end].as_chunks_mut::<4>().0 {
        let value = f32::from_le_bytes(*number) * factor;
        *number = value.to_le_bytes();
    }
    changed
}

#[test]
fn a_later_token_changes_no_earlier_output_of_the_transformer_block() {
    let setup = Setup::new(transformer_block());
    assert_eq!(setup.graph.name, "tiny-transformer-block");
    let mut session = setup.cpu();
    assert_causal(session.as_mut(), "untrained");
    train(session.as_mut(), &mut Task::new(setup.seed), 3);
    assert_causal(session.as_mut(), "trained");

    // The same model with attention scores about 10^10 times larger: far beyond any
    // fixed amount that could be subtracted from a hidden score.
    let scratch = Scratch::new("causal");
    let bytes = saved_bytes(session.as_ref(), &scratch, "plain");
    let louder = scaled(&scaled(&bytes, "attn/query", 1.0e5), "attn/key", 1.0e5);
    let path = scratch.file("loud");
    fs::write(&path, louder).unwrap();
    let mut loud = setup.cpu();
    loud.load(checked(&path)).unwrap();
    assert_causal(loud.as_mut(), "huge scores");
}
