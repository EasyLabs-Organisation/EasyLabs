//! No template lets a position see a later one.
//!
//! For every template: the ids of a few validation rows are changed at one position `t`,
//! and every output before `t` has to keep the very same bits. This is checked for every
//! `t`, with the weights a run starts from and again after some steps of its recipe, so a
//! claim such as "the model never sees what comes later" holds for the template as it is
//! shipped and as it is trained, with the data of every language it brings.

mod common;

use common::{compile, examples, graph_number, in_each_language, library, registry};
use easylabs_api::{Batch, Forward, HostTensor, HostValues, Session, Tensors};
use easylabs_engine::BurnEngine;
use easylabs_ir::{DeviceChoice, Language, ParamValue};
use easylabs_std::{Batches, IDS, SampleData, Template};

/// How many validation rows are changed at once.
const ROWS: usize = 8;
/// After how many training steps the check is repeated, or after the whole recipe where it
/// is shorter.
const STEPS: u64 = 50;

/// The scores of the session for `batch`, and the number of numbers per position.
fn scores(session: &mut dyn Session, batch: &Batch) -> (Vec<f32>, usize) {
    let report = session.eval(batch).unwrap();
    let output = &report.outputs[0];
    let &[_, _, per_position] = output.shape() else {
        panic!("the output has shape {:?}", output.shape());
    };
    let HostValues::F32(values) = output.values() else {
        panic!("the output holds no scores");
    };
    (values.clone(), per_position)
}

/// The ids of `batch`, as a flat list of `[rows, positions]`.
fn ids(batch: &Batch) -> Vec<i64> {
    match batch[IDS].values() {
        HostValues::I64(values) => values.clone(),
        HostValues::F32(_) => panic!("token ids are whole numbers"),
    }
}

/// Checks every position of the validation rows; returns how many changes at a position
/// changed some output at that position or later, so the check is known to have bite.
fn check_prefixes(template: &Template, session: &mut dyn Session, data: &SampleData) -> usize {
    let id = template.id();
    let vocabulary = graph_number(template, "std.input_ids", "vocab");
    let positions = data.positions();
    let rows: Vec<usize> = (0..ROWS.min(data.len())).collect();
    let batch = data.batch(&rows).unwrap();
    let original_ids = ids(&batch);
    let (original, width) = scores(session, &batch);
    let row_length = positions * width;
    let mut changes_seen = 0;
    for changed in 0..positions {
        let mut new_ids = original_ids.clone();
        for row in 0..rows.len() {
            let place = row * positions + changed;
            new_ids[place] = (new_ids[place] + 1) % vocabulary;
        }
        let mut other = batch.clone();
        other.insert(
            IDS.to_owned(),
            HostTensor::i64(vec![rows.len(), positions], new_ids).unwrap(),
        );
        let (after, _) = scores(session, &other);
        let mut later_changed = false;
        for row in 0..rows.len() {
            let start = row * row_length;
            let before_changed = start..start + changed * width;
            let same = original[before_changed.clone()]
                .iter()
                .zip(&after[before_changed])
                .all(|(one, other)| one.to_bits() == other.to_bits());
            assert!(
                same,
                "{id}: a change of the id at position {changed} of row {row} changed an \
                 output before it"
            );
            let rest = start + changed * width..start + row_length;
            later_changed |= original[rest.clone()] != after[rest];
        }
        changes_seen += usize::from(later_changed);
    }
    changes_seen
}

#[test]
fn no_output_of_any_template_depends_on_a_later_position_before_or_after_training() {
    let registry = registry();
    for (template, language) in in_each_language(&library()) {
        let id = template.id();
        let mut session = compile(template, &registry).unwrap();
        let valid = examples(template, language, "validation");
        let positions = valid.positions();
        let at_start = check_prefixes(template, session.as_mut(), &valid);

        let train = examples(template, language, "train");
        let recipe = template.recipe();
        let steps = STEPS.min(recipe.steps);
        let batches = Batches::new(&train, recipe.batch as usize, recipe.seed).unwrap();
        for step in 0..steps {
            session.train_step(&batches.batch(step).unwrap()).unwrap();
        }
        let trained = check_prefixes(template, session.as_mut(), &valid);
        println!(
            "{id} ({language:?}): {positions} positions, a change reached its own position or a \
             later one {at_start} times at the start and {trained} times after {steps} steps"
        );
        assert_eq!(
            at_start, positions,
            "{id}: some change had no effect at all"
        );
        assert_eq!(trained, positions, "{id}: some change had no effect at all");
    }
}

/// The output of `std.attention` with one head of width 1 and every matrix `[[1]]`, for
/// the two positions `values`.
fn attend(values: [f32; 2]) -> Vec<f32> {
    let registry = registry();
    let mut ops = BurnEngine::new().ops(DeviceChoice::Cpu, 0).unwrap();
    let ops = ops.as_mut();
    let mut layer = registry
        .get(&"std.attention".into())
        .unwrap()
        .build_layer(&[("heads".to_owned(), ParamValue::Int(1))].into())
        .unwrap();
    let mut params = Tensors::new();
    for name in ["query", "key", "value", "out"] {
        params.insert(name, ops.tensor_f32(&[1, 1], &[1.0]).unwrap());
    }
    let input = ops.tensor_f32(&[2, 1], &values).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", input),
        params: &params,
        training: false,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    ops.read(output).unwrap()
}

#[test]
fn the_texts_state_the_mask_the_attention_computes_with() {
    // With every matrix [[1]], the score of the first position for the second is
    // 50000 · 100000, far above its own. A finite mask such as -1e9 would let the second
    // value through; only minus infinity leaves the first position its own value.
    assert_eq!(attend([50_000.0, 100_000.0])[0], 50_000.0);
    let library = library();
    for language in [Language::En, Language::De] {
        let text = library.block_text("std.attention", language).unwrap();
        assert!(
            text.formula.contains("−∞ above the diagonal"),
            "{language:?}: {}",
            text.formula
        );
        assert!(!text.formula.contains("1e9"), "{language:?}");
    }
}
