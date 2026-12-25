//! What the reference of a run on preference pairs is bound to and where it comes from:
//! exactly the model the run started with, graph and numbers; it is never computed from a
//! model that has changed since; it is saved and read back bit for bit; blocks that draw
//! random numbers add none to it, and a run with them continues exactly; and the pairs of
//! a computation are held to the batch limit of the safety profile, two rows per pair.

mod common;

use common::{
    Scratch, Setup, bits, checked,
    lora::{Tensors, model_part, refused_with, same_names, source, with_changed_tensor},
    mlp, noisy_setup, parameters_of,
    preference::random_pairs,
    read,
};
use easylabs_api::{PreferencePair, PreferenceReference, PreferenceStepReport, Session};
use easylabs_ir::{Graph, PortRef, PreferenceSpec};
use std::{f32::consts::LN_2, fs};

/// A session for `setup` on the processor that is a run on preference pairs with `beta`.
fn preferring(setup: &Setup, beta: f64) -> Box<dyn Session> {
    let mut session = setup.cpu();
    session.prefer(&PreferenceSpec { beta }).unwrap();
    session
}

/// Pairs for the reference graphs of the tests: 32 tokens, short prompts and answers.
fn pairs(seed: u64, count: usize) -> Vec<PreferencePair> {
    random_pairs(seed, count, 32, 4, 4)
}

/// The values of a reference as bits, entry by entry.
fn reference_bits(reference: &PreferenceReference) -> Vec<(String, u32, u32)> {
    reference
        .pairs
        .iter()
        .map(|entry| {
            (
                entry.pair.clone(),
                entry.chosen.to_bits(),
                entry.rejected.to_bits(),
            )
        })
        .collect()
}

/// The reference graph without attention, with its activation left out.
fn mlp_without_activation() -> Graph {
    let mut graph = mlp();
    graph.nodes.retain(|node| node.id.as_str() != "act");
    for node in &mut graph.nodes {
        if node.id.as_str() == "l2" {
            node.inputs.insert(
                "x".to_owned(),
                PortRef {
                    node: "l1".into(),
                    port: "out".to_owned(),
                },
            );
        }
    }
    graph
}

/// A run on preference pairs of `graph` with the numbers of `model`.
fn preferring_with(graph: Graph, model: &Tensors) -> Box<dyn Session> {
    let mut session = Setup::new(graph).cpu();
    session
        .load_weights(&mut source(model), &same_names(model.keys()))
        .unwrap();
    session.prefer(&PreferenceSpec { beta: 0.5 }).unwrap();
    session
}

#[test]
fn a_reference_belongs_to_the_graph_it_was_computed_with() {
    let pairs = pairs(1, 4);
    let mut first = preferring(&Setup::new(mlp()), 0.5);
    let reference = first.preference_reference(&pairs).unwrap();
    let model = model_part(&parameters_of(first.as_ref()));

    // The same numbers in another graph: another model, whose reference this is not.
    let mut other = preferring_with(mlp_without_activation(), &model);
    for error in [
        other.train_preferences(&pairs, &reference).unwrap_err(),
        other
            .eval_preferences(&pairs, Some(&reference))
            .unwrap_err(),
    ] {
        refused_with(&error, "EL-API-402", "EL-ENGINE-514");
        assert!(error.to_string().contains("another model"), "{error}");
    }
    assert_eq!(other.steps_done(), 0);
    let renamed = Graph {
        name: "another-name".to_owned(),
        ..mlp()
    };
    let mut other = preferring_with(renamed, &model);
    let error = other.train_preferences(&pairs, &reference).unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-514");

    // The same numbers in the same graph: the same model.
    let mut same = preferring_with(mlp(), &model);
    let report = same.train_preferences(&pairs, &reference).unwrap();
    assert_eq!(report.loss.to_bits(), LN_2.to_bits());
}

#[test]
fn a_reference_is_computed_from_the_model_the_run_started_with_and_no_other() {
    let scratch = Scratch::new("dpo-start");
    let setup = Setup::new(mlp());
    let pairs = pairs(2, 4);
    let mut original = preferring(&setup, 0.5);
    let start = scratch.file("start");
    original.save(&start).unwrap();
    let reference = original.preference_reference(&pairs).unwrap();
    original.train_preferences(&pairs, &reference).unwrap();
    let later = scratch.file("later");
    original.save(&later).unwrap();

    // Before a checkpoint is loaded, and after the checkpoint of the start, the model is
    // still the one the run started with: its reference is the same, bit for bit.
    let mut resumed = preferring(&setup, 0.5);
    assert_eq!(
        reference_bits(&resumed.preference_reference(&pairs).unwrap()),
        reference_bits(&reference)
    );
    resumed.load(checked(&start)).unwrap();
    assert_eq!(
        reference_bits(&resumed.preference_reference(&pairs).unwrap()),
        reference_bits(&reference)
    );

    // After a later checkpoint the model has changed: no reference.
    resumed.load(checked(&later)).unwrap();
    let error = resumed.preference_reference(&pairs).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-507");

    // A checkpoint of the start whose numbers were changed: the model is no longer the one
    // the run started with, though no step was taken.
    let changed = with_changed_tensor(&start, "l1/weight", |data| data[0] ^= 1);
    let changed_path = scratch.file("changed");
    fs::write(&changed_path, changed).unwrap();
    let mut session = preferring(&setup, 0.5);
    session.load(checked(&changed_path)).unwrap();
    assert_eq!(session.steps_done(), 0);
    let error = session.preference_reference(&pairs).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-517");
    assert!(error.to_string().contains("started with"), "{error}");
}

#[test]
fn a_saved_reference_reads_back_bit_for_bit_and_continues_the_run() {
    let scratch = Scratch::new("dpo-reference-file");
    let setup = Setup::new(mlp()).with_adamw();
    let pairs = pairs(3, 6);
    let mut original = preferring(&setup, 0.5);
    let reference = original.preference_reference(&pairs).unwrap();
    let path = scratch.file("reference");
    original
        .save_preference_reference(&reference, &path)
        .unwrap();
    // Saving the same reference again gives the same bytes; an existing file stays.
    let again = scratch.file("again");
    original
        .save_preference_reference(&reference, &again)
        .unwrap();
    assert_eq!(read(&again), read(&path));
    let error = original
        .save_preference_reference(&reference, &path)
        .unwrap_err();
    assert_eq!(error.code(), "EL-API-405", "{error}");

    let batches = [vec![0, 1, 2], vec![3, 4, 5], vec![0, 2, 4], vec![1, 3, 5]];
    let step = |session: &mut dyn Session, batch: &[usize], reference: &PreferenceReference| {
        let chosen: Vec<PreferencePair> = batch.iter().map(|at| pairs[*at].clone()).collect();
        session
            .train_preferences(&chosen, &reference.select(batch).unwrap())
            .unwrap()
    };
    for batch in &batches[..2] {
        step(original.as_mut(), batch, &reference);
    }
    let checkpoint = scratch.file("checkpoint");
    original.save(&checkpoint).unwrap();
    let expected: Vec<PreferenceStepReport> = batches[2..]
        .iter()
        .map(|batch| step(original.as_mut(), batch, &reference))
        .collect();

    // A resumed run reads the reference back instead of computing it again.
    let mut resumed = preferring(&setup, 0.5);
    resumed.load(checked(&checkpoint)).unwrap();
    let loaded = resumed.load_preference_reference(checked(&path)).unwrap();
    assert_eq!(reference_bits(&loaded), reference_bits(&reference));
    assert_eq!(loaded.model, reference.model);
    let reports: Vec<PreferenceStepReport> = batches[2..]
        .iter()
        .map(|batch| step(resumed.as_mut(), batch, &loaded))
        .collect();
    assert_eq!(reports, expected);
    let (left, right) = (
        parameters_of(resumed.as_ref()),
        parameters_of(original.as_ref()),
    );
    for (name, (_, values)) in &right {
        assert_eq!(bits(&left[name].1), bits(values), "{name}");
    }

    // The reference of another start is refused by a run, a session without a run on
    // preference pairs reads none, and a damaged file is refused with its reason.
    let mut other_setup = Setup::new(mlp()).with_adamw();
    other_setup.seed = 18;
    let error = preferring(&other_setup, 0.5)
        .load_preference_reference(checked(&path))
        .unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-514");
    let error = setup
        .cpu()
        .load_preference_reference(checked(&path))
        .unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-504");
    let not_finite = with_changed_tensor(&path, "chosen", |data| {
        data[..4].copy_from_slice(&f32::NAN.to_le_bytes());
    });
    let not_finite_path = scratch.file("not-finite");
    fs::write(&not_finite_path, not_finite).unwrap();
    let error = resumed
        .load_preference_reference(checked(&not_finite_path))
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-006");
    let fewer = common::with_edited_header(&read(&path), |_, entry| {
        entry["pairs"].as_array_mut().unwrap().pop();
    });
    let fewer_path = scratch.file("fewer");
    fs::write(&fewer_path, fewer).unwrap();
    let error = resumed
        .load_preference_reference(checked(&fewer_path))
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-018");
    let error = resumed.load_preference_reference(checked(&checkpoint));
    refused_with(&error.unwrap_err(), "EL-API-405", "EL-ENGINE-009");
    let error = resumed.load(checked(&path)).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-009");
    // A reference that is not finite or belongs to another start is not saved.
    let mut broken = reference.clone();
    broken.pairs[0].rejected = f32::INFINITY;
    let error = original
        .save_preference_reference(&broken, &scratch.file("broken"))
        .unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-514");
    let foreign = preferring(&other_setup, 0.5)
        .preference_reference(&pairs)
        .unwrap();
    let error = original
        .save_preference_reference(&foreign, &scratch.file("foreign"))
        .unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-514");
}

/// The steps of a run on `pairs`, three at a time, with an evaluation after every second
/// step if `evaluate` says so.
fn steps(
    session: &mut dyn Session,
    pairs: &[PreferencePair],
    reference: &PreferenceReference,
    range: std::ops::Range<usize>,
    evaluate: bool,
) -> Vec<PreferenceStepReport> {
    range
        .map(|step| {
            let batch: Vec<usize> = (0..3).map(|i| (step * 3 + i) % pairs.len()).collect();
            let chosen: Vec<PreferencePair> = batch.iter().map(|at| pairs[*at].clone()).collect();
            let report = session
                .train_preferences(&chosen, &reference.select(&batch).unwrap())
                .unwrap();
            if evaluate && step % 2 == 1 {
                session.eval_preferences(pairs, Some(reference)).unwrap();
            }
            report
        })
        .collect()
}

#[test]
fn blocks_that_draw_random_numbers_add_none_to_the_reference_and_a_run_with_them_continues_exactly()
{
    let scratch = Scratch::new("dpo-noise");
    let noisy = noisy_setup();
    let pairs = pairs(4, 6);

    // The reference computes without training, where the noise layers add nothing: the
    // same seed gives the same reference, in any grouping, and it is the reference of the
    // graph without them.
    let mut session = preferring(&noisy, 0.5);
    let reference = session.preference_reference(&pairs).unwrap();
    assert_eq!(
        reference_bits(&session.preference_reference(&pairs).unwrap()),
        reference_bits(&reference)
    );
    assert_eq!(
        reference_bits(
            &preferring(&noisy, 0.5)
                .preference_reference(&pairs)
                .unwrap()
        ),
        reference_bits(&reference)
    );
    let first = session.preference_reference(&pairs[..2]).unwrap();
    let rest = session.preference_reference(&pairs[2..]).unwrap();
    let mut grouped = reference_bits(&first);
    grouped.extend(reference_bits(&rest));
    assert_eq!(grouped, reference_bits(&reference));
    let plain = preferring(&Setup::new(mlp()), 0.5)
        .preference_reference(&pairs)
        .unwrap();
    assert_eq!(reference_bits(&plain), reference_bits(&reference));
    assert_ne!(plain.model, reference.model);

    // An evaluation at the start computes without training as well: exactly ln 2.
    let evaluation = session.eval_preferences(&pairs, Some(&reference)).unwrap();
    assert_eq!(evaluation.reward.unwrap().loss.to_bits(), LN_2.to_bits());
    // A step trains, and the noise layers add noise: its loss is not ln 2. The start at
    // exactly ln 2 holds for graphs without such blocks only.
    let report = session.train_preferences(&pairs, &reference).unwrap();
    assert!(report.loss.is_finite());
    assert_ne!(report.loss.to_bits(), LN_2.to_bits(), "{report:?}");
    let mut without_noise = preferring(&Setup::new(mlp()), 0.5);
    let report = without_noise.train_preferences(&pairs, &plain).unwrap();
    assert_eq!(report.loss.to_bits(), LN_2.to_bits());

    // The run continues bit for bit from a checkpoint, random numbers included, and
    // evaluations in between change nothing of it.
    let mut whole = preferring(&noisy, 0.5);
    let expected = steps(whole.as_mut(), &pairs, &reference, 0..6, true);
    let mut quiet = preferring(&noisy, 0.5);
    assert_eq!(
        steps(quiet.as_mut(), &pairs, &reference, 0..6, false),
        expected
    );
    let mut first_half = preferring(&noisy, 0.5);
    steps(first_half.as_mut(), &pairs, &reference, 0..3, true);
    let path = scratch.file("half");
    first_half.save(&path).unwrap();
    let mut second_half = preferring(&noisy, 0.5);
    second_half.load(checked(&path)).unwrap();
    assert_eq!(
        steps(second_half.as_mut(), &pairs, &reference, 3..6, true),
        expected[3..]
    );
    let (left, right) = (
        parameters_of(second_half.as_ref()),
        parameters_of(whole.as_ref()),
    );
    for (name, (_, values)) in &right {
        assert_eq!(bits(&left[name].1), bits(values), "{name}");
    }
}

#[test]
fn the_pairs_of_a_computation_are_held_to_half_the_batch_limit() {
    let mut setup = Setup::new(mlp());
    setup.limits.training.max_batch = 7;
    let pairs = pairs(5, 4);
    let mut session = preferring(&setup, 0.5);
    // Three pairs are six rows of token ids: within the limit of seven.
    let reference = session.preference_reference(&pairs[..3]).unwrap();
    session
        .eval_preferences(&pairs[..3], Some(&reference))
        .unwrap();
    // Four pairs are eight rows: refused, with the numbers.
    let error = session.preference_reference(&pairs).unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-516");
    assert!(
        error.to_string().contains("4 pairs") && error.to_string().contains("7"),
        "{error}"
    );
    let error = session.eval_preferences(&pairs, None).unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-516");
    let mut whole = reference.clone();
    whole
        .pairs
        .push(session.preference_reference(&pairs[3..]).unwrap().pairs[0].clone());
    let error = session.train_preferences(&pairs, &whole).unwrap_err();
    refused_with(&error, "EL-API-402", "EL-ENGINE-516");
    assert_eq!(session.steps_done(), 0);
    session.train_preferences(&pairs[..3], &reference).unwrap();
    assert_eq!(session.steps_done(), 1);
}

#[test]
fn a_temporary_file_the_reference_write_leaves_is_reported() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let scratch = Scratch::new("dpo-reference-left-over");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = preferring(&setup, 0.5);
    let reference = session.preference_reference(&pairs(3, 6)).unwrap();
    let path = scratch.file("reference");
    let held = FileSystem::keeping_temporary_files("held open");
    let result = on_this_thread(held, || {
        session.save_preference_reference(&reference, &path)
    });
    let left: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(easylabs_ir::TEMPORARY_SUFFIX))
        .collect();
    let reported = format!("{result:?}");
    assert!(path.is_file(), "{reported}");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left.iter().all(|name| reported.contains(name.as_str())),
        "{left:?} stays and the result {reported} does not name it"
    );
}
