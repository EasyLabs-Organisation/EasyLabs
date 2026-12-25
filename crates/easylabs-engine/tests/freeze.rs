//! Frozen trainable tensors: no step changes a single bit of them, the optimizer keeps no
//! state for them, and a checkpoint continues only a session with the same tensors frozen.

mod common;

use common::{
    Scratch, Setup, Task, bits, checked, loss_bits, mlp, parameters_of, saved_bytes, saved_tensors,
    train,
};
use easylabs_api::{Session, WeightBinding, WeightLayout, WeightMap, WeightPlan};

/// The tensors the tests freeze: the table of the embedding and the first matrix.
fn frozen() -> Vec<String> {
    vec!["emb/weight".to_owned(), "l1/weight".to_owned()]
}

/// A session with AdamW, which keeps two tensors per trainable tensor.
fn adamw() -> Box<dyn Session> {
    Setup::new(mlp()).with_adamw().cpu()
}

/// Requires the code of a refusal to name `code` of the engine.
fn refused_with(error: &easylabs_api::EngineError, code: &str) {
    assert_eq!(error.code(), "EL-API-408", "{error}");
    assert!(error.to_string().ends_with(&format!("({code})")), "{error}");
}

#[test]
fn a_frozen_tensor_keeps_every_bit_and_gets_no_optimizer_state() {
    let mut session = adamw();
    let before = parameters_of(session.as_ref());
    session.freeze(&frozen()).unwrap();
    train(session.as_mut(), &mut Task::new(3), 5);
    let scratch = Scratch::new("frozen");
    let saved = saved_tensors(&saved_bytes(session.as_ref(), &scratch, "after"));
    for (name, (shape, values)) in &before {
        let (saved_shape, saved_values) = &saved[name];
        assert_eq!(saved_shape, shape);
        let unchanged = bits(saved_values) == bits(values);
        assert_eq!(unchanged, frozen().contains(name), "{name}");
    }
    for name in before.keys() {
        let kept: Vec<&String> = saved
            .keys()
            .filter(|key| key.starts_with("state:optimizer:") && key.ends_with(&format!("/{name}")))
            .collect();
        if frozen().contains(name) {
            assert!(kept.is_empty(), "{name}: {kept:?}");
        } else {
            assert_eq!(kept.len(), 2, "{name}: {kept:?}");
        }
    }
}

#[test]
fn a_checkpoint_continues_only_a_session_with_the_same_tensors_frozen() {
    let scratch = Scratch::new("frozen-checkpoint");
    let mut task = Task::new(5);
    let mut original = adamw();
    original.freeze(&frozen()).unwrap();
    train(original.as_mut(), &mut task, 3);
    let path = scratch.file("three");
    original.save(&path).unwrap();
    let next: Vec<_> = (0..3).map(|_| task.next_batch()).collect();
    let expected: Vec<_> = next
        .iter()
        .map(|batch| original.train_step(batch).unwrap())
        .collect();

    // Nothing frozen, or other tensors frozen: another computation.
    for names in [vec![], vec!["l1/weight".to_owned()]] {
        let mut other = adamw();
        other.freeze(&names).unwrap();
        let error = other.load(checked(&path)).unwrap_err();
        assert_eq!(error.code(), "EL-API-405", "{error}");
        assert!(error.to_string().ends_with("(EL-ENGINE-013)"), "{error}");
    }

    // The same tensors frozen, named in another order: the same computation, to the bit.
    let mut same = adamw();
    same.freeze(&[
        "l1/weight".to_owned(),
        "emb/weight".to_owned(),
        "l1/weight".to_owned(),
    ])
    .unwrap();
    same.load(checked(&path)).unwrap();
    let reports: Vec<_> = next
        .iter()
        .map(|batch| same.train_step(batch).unwrap())
        .collect();
    assert_eq!(loss_bits(&reports), loss_bits(&expected));
    assert_eq!(
        parameters_of(same.as_ref()),
        parameters_of(original.as_ref())
    );
}

#[test]
fn a_session_without_frozen_tensors_keeps_its_identity() {
    let scratch = Scratch::new("frozen-none");
    let mut session = adamw();
    session.freeze(&[]).unwrap();
    train(session.as_mut(), &mut Task::new(1), 1);
    let path = scratch.file("one");
    session.save(&path).unwrap();
    let mut plain = adamw();
    plain.load(checked(&path)).unwrap();
    assert_eq!(plain.steps_done(), 1);
}

#[test]
fn an_unknown_name_freezes_nothing() {
    let mut session = Setup::new(mlp()).cpu();
    let before = parameters_of(session.as_ref());
    let error = session
        .freeze(&["l1/weight".to_owned(), "l9/weight".to_owned()])
        .unwrap_err();
    refused_with(&error, "EL-ENGINE-302");
    assert!(error.to_string().contains("\"l9/weight\""), "{error}");
    train(session.as_mut(), &mut Task::new(2), 1);
    let after = parameters_of(session.as_ref());
    for (name, (_, values)) in &before {
        assert_ne!(bits(&after[name].1), bits(values), "{name}");
    }
}

#[test]
fn freezing_belongs_before_the_first_step() {
    let mut session = Setup::new(mlp()).cpu();
    train(session.as_mut(), &mut Task::new(2), 1);
    let error = session.freeze(&frozen()).unwrap_err();
    refused_with(&error, "EL-ENGINE-301");
    assert!(error.to_string().contains("has taken 1"), "{error}");
}

#[test]
fn a_model_with_every_tensor_frozen_takes_steps_that_change_nothing() {
    for setup in [Setup::new(mlp()), Setup::new(mlp()).with_adamw()] {
        let mut session = setup.cpu();
        let before = parameters_of(session.as_ref());
        let names: Vec<String> = before.keys().cloned().collect();
        session.freeze(&names).unwrap();
        let reports = train(session.as_mut(), &mut Task::new(4), 2);
        assert!(reports.iter().all(|report| report.loss.is_finite()));
        assert_eq!(session.steps_done(), 2);
        assert_eq!(parameters_of(session.as_ref()), before);
    }
}

#[test]
fn frozen_tensors_still_shape_what_the_others_learn() {
    // Freezing the first matrix changes the steps of the second one, which sees its
    // output: the frozen tensor takes part in the computation.
    let mut task = Task::new(6);
    let batches: Vec<_> = (0..2).map(|_| task.next_batch()).collect();
    let mut all = adamw();
    let mut partly = adamw();
    partly.freeze(&["l1/weight".to_owned()]).unwrap();
    for batch in &batches {
        let (a, b) = (
            all.train_step(batch).unwrap(),
            partly.train_step(batch).unwrap(),
        );
        assert_eq!(a.step, b.step);
    }
    let (all, partly) = (parameters_of(all.as_ref()), parameters_of(partly.as_ref()));
    assert_ne!(bits(&all["l2/weight"].1), bits(&partly["l2/weight"].1));
    let first = adamw();
    assert_eq!(
        partly["l1/weight"],
        parameters_of(first.as_ref())["l1/weight"]
    );
}

/// The trainable tensors of `session` as a source, and the plan that puts them back.
fn exported(session: &dyn Session) -> (WeightMap, WeightPlan) {
    let mut map = WeightMap::new();
    let mut plan = WeightPlan::default();
    for (name, (shape, values)) in parameters_of(session) {
        map.insert_f32(&name, &shape, &values).unwrap();
        plan.bindings
            .push(WeightBinding::new(&name, &name, WeightLayout::Model));
    }
    (map, plan)
}

#[test]
fn a_frozen_tensor_takes_loaded_weights_like_any_other_in_either_order() {
    // Weights from another session, which differ from the starting values.
    let mut other = Setup {
        seed: 99,
        ..Setup::new(mlp()).with_adamw()
    }
    .cpu();
    train(other.as_mut(), &mut Task::new(4), 2);
    let loaded = parameters_of(other.as_ref());
    let (map, plan) = exported(other.as_ref());

    // Frozen first, then loaded; and loaded first, then frozen: the same tensors.
    let mut frozen_first = adamw();
    frozen_first.freeze(&frozen()).unwrap();
    frozen_first.load_weights(&mut map.clone(), &plan).unwrap();
    let mut loaded_first = adamw();
    loaded_first.load_weights(&mut map.clone(), &plan).unwrap();
    loaded_first.freeze(&frozen()).unwrap();
    assert_eq!(parameters_of(frozen_first.as_ref()), loaded);
    assert_eq!(parameters_of(loaded_first.as_ref()), loaded);

    // From there on the frozen tensors keep the loaded values, in both sessions alike.
    for session in [&mut frozen_first, &mut loaded_first] {
        train(session.as_mut(), &mut Task::new(3), 3);
        let after = parameters_of(session.as_ref());
        for name in frozen() {
            assert_eq!(bits(&after[&name].1), bits(&loaded[&name].1), "{name}");
        }
    }
    assert_eq!(
        parameters_of(frozen_first.as_ref()),
        parameters_of(loaded_first.as_ref())
    );
}
