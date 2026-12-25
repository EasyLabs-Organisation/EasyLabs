//! A whole model built like Llama: with published weights it computes what the published
//! definition computes, no position sees a later one, the shared table of the embedding
//! learns through both of its uses, and the model trains.

mod common;

use common::{
    BATCH, CONTEXT, Task, VOCAB, bits, llama_reference,
    llama_small::{random_weights, scores, setup, shapes, small, task_rows},
    parameters_of, train,
};
use easylabs_api::{Batch, HostTensor, TARGET, WeightLayout};
use easylabs_ir::ParamValue;

#[test]
fn the_plan_and_the_graph_fit_each_other_exactly() {
    for shape in shapes() {
        let (_, mut map) = random_weights(&shape, 3);
        let mut session = setup(&shape).cpu();
        // Every trainable tensor bound, every tensor of the source used.
        session
            .load_weights(&mut map, &shape.weight_plan())
            .unwrap();
        let parameters = parameters_of(session.as_ref());
        let count: usize = parameters.values().map(|(_, values)| values.len()).sum();
        assert_eq!(Ok(count as u64), shape.parameter_count());
        assert_eq!(parameters.len(), shape.weight_plan().bindings.len());
    }
}

#[test]
fn with_published_weights_the_model_computes_what_the_published_definition_does() {
    for shape in shapes() {
        let (published, mut map) = random_weights(&shape, 5);
        let mut session = setup(&shape).cpu();
        session
            .load_weights(&mut map, &shape.weight_plan())
            .unwrap();
        let rows = task_rows(7);
        let computed = scores(session.as_mut(), &rows[..2]);
        let mut largest_difference = 0.0_f64;
        for (row, ids) in rows[..2].iter().enumerate() {
            let ids: Vec<usize> = ids.iter().map(|id| *id as usize).collect();
            let expected = llama_reference::logits(&published, &shape, &ids);
            for (position, expected) in expected.iter().enumerate() {
                for (token, expected) in expected.iter().enumerate() {
                    let index = (row * CONTEXT + position) * VOCAB + token;
                    let difference = (f64::from(computed[index]) - expected).abs();
                    largest_difference = largest_difference.max(difference);
                    assert!(
                        difference <= 1e-4 * expected.abs().max(1.0),
                        "row {row}, position {position}, token {token}: {} against {expected}",
                        computed[index]
                    );
                }
            }
        }
        println!("largest difference to the second computation: {largest_difference:e}");
    }
}

#[test]
fn a_matrix_left_untransposed_breaks_the_agreement() {
    // The square query matrix fits in both orders; only the transposition matches the
    // published definition.
    let shape = small(true, false, 2);
    let (published, mut map) = random_weights(&shape, 5);
    let mut plan = shape.weight_plan();
    for binding in &mut plan.bindings {
        if binding.source == "model.layers.0.self_attn.q_proj.weight" {
            binding.layout = WeightLayout::Model;
        }
    }
    let mut session = setup(&shape).cpu();
    session.load_weights(&mut map, &plan).unwrap();
    let rows = task_rows(7);
    let computed = scores(session.as_mut(), &rows[..1]);
    let ids: Vec<usize> = rows[0].iter().map(|id| *id as usize).collect();
    let expected = llama_reference::logits(&published, &shape, &ids);
    let largest = expected
        .iter()
        .flatten()
        .zip(&computed)
        .map(|(expected, computed)| (f64::from(*computed) - expected).abs())
        .fold(0.0, f64::max);
    assert!(largest > 1e-2, "{largest}");
}

#[test]
fn no_position_of_the_model_sees_a_later_one() {
    for shape in shapes() {
        let mut session = setup(&shape).cpu();
        let rows = task_rows(9);
        let before = scores(session.as_mut(), &rows);
        for changed in [0, 5, CONTEXT - 1] {
            let mut edited = rows.clone();
            for row in &mut edited {
                row[changed] = (row[changed] + 7) % VOCAB as i64;
            }
            let after = scores(session.as_mut(), &edited);
            for row in 0..BATCH {
                for position in 0..CONTEXT {
                    let range =
                        (row * CONTEXT + position) * VOCAB..(row * CONTEXT + position + 1) * VOCAB;
                    let same = bits(&before[range.clone()]) == bits(&after[range]);
                    assert_eq!(
                        same,
                        position < changed,
                        "row {row}, position {position}, change at {changed}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_shared_table_learns_through_the_head_as_well() {
    // Only the table may change, and the batch holds the tokens 0 to 7 only: a row of
    // another token is not looked up, so it can change only through the output head.
    let rows: Vec<i64> = (0..BATCH * CONTEXT)
        .map(|index| (index % 8) as i64)
        .collect();
    let targets: Vec<i64> = rows.iter().map(|id| (id + 1) % 8).collect();
    let batch = Batch::from([
        (
            "ids".to_owned(),
            HostTensor::i64(vec![BATCH, CONTEXT], rows).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(vec![BATCH, CONTEXT], targets).unwrap(),
        ),
    ]);
    for tied in [true, false] {
        let shape = small(tied, false, 2);
        let mut session = setup(&shape).cpu();
        let before = parameters_of(session.as_ref());
        let others: Vec<String> = before
            .keys()
            .filter(|name| *name != "embed/weight")
            .cloned()
            .collect();
        session.freeze(&others).unwrap();
        session.train_step(&batch).unwrap();
        let after = parameters_of(session.as_ref());
        let row = |values: &[f32], token: usize| bits(&values[token * 16..(token + 1) * 16]);
        let (old, new) = (&before["embed/weight"].1, &after["embed/weight"].1);
        assert_ne!(row(old, 3), row(new, 3), "a looked-up row learns");
        assert_eq!(
            row(old, 20) != row(new, 20),
            tied,
            "a row that is not looked up learns exactly when the head shares the table"
        );
    }
}

#[test]
fn the_model_learns_the_task() {
    for shape in shapes() {
        let mut setup = setup(&shape).with_adamw();
        setup.schedule = common::block_use(
            "std.cosine",
            &[
                ("lr", ParamValue::Float(0.02)),
                ("warmup", ParamValue::Int(3)),
            ],
        );
        let mut session = setup.cpu();
        let reports = train(session.as_mut(), &mut Task::new(12), 50);
        let (first, last) = (reports[0].loss, reports[49].loss);
        println!("loss from {first} to {last}");
        assert!(reports.iter().all(|report| report.loss.is_finite()));
        assert!(last < 0.5 * first, "loss from {first} to {last}");
    }
}
