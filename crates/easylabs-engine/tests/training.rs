//! Training on the processor: both reference graphs learn, and runs repeat bit for bit.

mod common;

use common::{
    BATCH, CONTEXT, Scratch, Setup, Task, VOCAB, block_use, loss_bits, mlp, noisy_setup,
    saved_bytes, train, transformer_block,
};
use easylabs_api::{EngineError, HostTensor, HostValues, TARGET};
use easylabs_ir::{DeviceChoice, ParamValue};

/// The loss of a model that gives every token the same share.
fn loss_of_guessing() -> f32 {
    (VOCAB as f32).ln()
}

/// A loss far below guessing: the model puts most of its belief on the right token.
const LEARNED: f32 = 0.5;

/// Trains `steps` steps and requires the model to start near guessing and to end having
/// learned the task.
fn assert_learns(setup: &Setup, steps: usize) {
    let mut session = setup.cpu();
    let reports = train(session.as_mut(), &mut Task::new(setup.seed), steps);
    let (first, last) = (reports[0].loss, reports[steps - 1].loss);
    assert!(
        (first - loss_of_guessing()).abs() < 0.5,
        "{}: an untrained model should be close to guessing, its loss is {first}",
        setup.graph.name
    );
    assert!(
        last < LEARNED,
        "{}: the model should have learned the task: {first} -> {last}",
        setup.graph.name
    );
    assert!(reports.iter().all(|report| report.loss.is_finite()));
    assert_eq!(session.steps_done(), steps as u64);
}

#[test]
fn the_mlp_trains_on_the_processor() {
    // Plain gradient descent first spends some eighty steps near guessing. The schedule is
    // constant, so the length of the plan changes no step.
    let mut setup = Setup::new(mlp());
    setup.total_steps = 150;
    assert_learns(&setup, 150);
}

#[test]
fn the_transformer_block_trains_on_the_processor() {
    assert_learns(&Setup::new(transformer_block()), 50);
}

#[test]
fn both_graphs_train_with_adamw_and_a_cosine_schedule() {
    assert_learns(&Setup::new(mlp()).with_adamw(), 50);
    assert_learns(&Setup::new(transformer_block()).with_adamw(), 50);
}

#[test]
fn two_runs_on_the_processor_agree_bit_for_bit() {
    let scratch = Scratch::new("bit-identical");
    let run = |seed: u64, name: &str| {
        let mut setup = Setup::new(transformer_block()).with_adamw();
        setup.seed = seed;
        let mut session = setup.cpu();
        let reports = train(session.as_mut(), &mut Task::new(17), 20);
        (
            loss_bits(&reports),
            saved_bytes(session.as_ref(), &scratch, name),
        )
    };
    let first = run(17, "first");
    let second = run(17, "second");
    let other_seed = run(18, "other");
    assert_eq!(first.0, second.0, "the losses of every step");
    assert!(
        first.1 == second.1,
        "the checkpoints of the two runs differ"
    );
    assert_ne!(first.0, other_seed.0);
}

#[test]
fn a_run_does_not_depend_on_the_order_of_the_nodes_in_the_file() {
    let run = |reverse: bool| {
        let mut setup = noisy_setup();
        if reverse {
            setup.graph.nodes.reverse();
        }
        let mut session = setup.cpu();
        loss_bits(&train(session.as_mut(), &mut Task::new(setup.seed), 8))
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn random_numbers_of_a_node_follow_the_seed_of_the_run() {
    let run = |seed: u64| {
        let mut setup = noisy_setup();
        setup.seed = seed;
        let mut session = setup.cpu();
        loss_bits(&train(session.as_mut(), &mut Task::new(17), 3))
    };
    assert_eq!(run(1), run(1));
    assert_ne!(run(1), run(2));
}

#[test]
fn a_step_reports_its_number_its_loss_and_its_learning_rate() {
    let mut setup = Setup::new(mlp());
    setup.total_steps = 4;
    setup.schedule = block_use(
        "std.cosine",
        &[
            ("lr", ParamValue::Float(0.2)),
            ("warmup", ParamValue::Int(2)),
        ],
    );
    let mut session = setup.cpu();
    let reports = train(session.as_mut(), &mut Task::new(setup.seed), 4);
    let steps: Vec<u64> = reports.iter().map(|report| report.step).collect();
    assert_eq!(steps, [0, 1, 2, 3]);
    let rates: Vec<f32> = reports.iter().map(|report| report.learning_rate).collect();
    // Two steps of warm-up to the full rate, then half a cosine wave down to 0.
    assert_eq!(rates[0], 0.1);
    assert_eq!(rates[1], 0.2);
    assert_eq!(rates[2], 0.2);
    assert!(rates[3].abs() < 1e-8, "{}", rates[3]);
}

#[test]
fn a_loss_that_is_not_finite_ends_the_step_with_a_code_and_changes_nothing() {
    let scratch = Scratch::new("non-finite");
    let mut setup = Setup::new(mlp());
    setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(1e30))]);
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    // The first step has a sound loss and then moves every weight absurdly far.
    session.train_step(&task.next_batch()).unwrap();
    let before = saved_bytes(session.as_ref(), &scratch, "before");

    let error = session.train_step(&task.next_batch()).unwrap_err();
    assert_eq!(error.code(), "EL-API-404");
    let EngineError::NonFiniteLoss { step, loss } = error else {
        panic!("expected a loss that is not finite, got {error}");
    };
    assert_eq!(step, 1);
    assert!(!loss.is_finite());
    assert_eq!(session.steps_done(), 1);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

#[test]
fn a_failed_step_leaves_kept_state_and_random_numbers_untouched() {
    let scratch = Scratch::new("failed-step");
    let setup = noisy_setup().with_adamw();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 2);
    let before = saved_bytes(session.as_ref(), &scratch, "before");

    // The noise layers have drawn their numbers by the time the loss finds this target.
    let mut broken = task.next_batch();
    let targets = vec![VOCAB as i64; BATCH * CONTEXT];
    broken.insert(
        TARGET.to_owned(),
        HostTensor::i64(vec![BATCH, CONTEXT], targets).unwrap(),
    );
    let error = session.train_step(&broken).unwrap_err();
    assert_eq!(error.code(), "EL-API-403");
    let message = error.to_string();
    assert!(message.starts_with("the loss of the recipe: "), "{message}");
    assert!(
        message.contains("the index 32 is outside an axis of length 32"),
        "{message}"
    );
    assert_eq!(session.steps_done(), 2);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

#[test]
fn eval_returns_outputs_and_loss_and_changes_nothing() {
    let scratch = Scratch::new("eval");
    let setup = noisy_setup();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 3);
    let before = saved_bytes(session.as_ref(), &scratch, "before");

    let batch = task.next_batch();
    let report = session.eval(&batch).unwrap();
    let again = session.eval(&batch).unwrap();
    assert_eq!(report, again);
    assert!(report.loss.is_some_and(f32::is_finite));
    assert_eq!(report.outputs.len(), 1);
    assert_eq!(report.outputs[0].shape(), &[BATCH, CONTEXT, VOCAB]);
    assert!(matches!(report.outputs[0].values(), HostValues::F32(_)));

    let mut without_target = batch.clone();
    without_target.remove(TARGET);
    let report = session.eval(&without_target).unwrap();
    assert_eq!(report.loss, None);
    assert_eq!(report.outputs, again.outputs);

    assert_eq!(session.steps_done(), 3);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

#[test]
fn a_shorter_sequence_and_another_batch_size_are_accepted() {
    let setup = Setup::new(transformer_block());
    let mut session = setup.cpu();
    let ids = HostTensor::i64(vec![3, 5], (0..15).collect()).unwrap();
    let targets = HostTensor::i64(vec![3, 5], (1..16).collect()).unwrap();
    let batch = [("ids".to_owned(), ids), (TARGET.to_owned(), targets)].into();
    let report = session.train_step(&batch).unwrap();
    assert!(report.loss.is_finite());
    assert_eq!(
        session.eval(&batch).unwrap().outputs[0].shape(),
        &[3, 5, VOCAB]
    );
}

#[test]
fn a_batch_that_does_not_fit_is_refused_by_field() {
    let setup = Setup::new(mlp());
    let mut session = setup.cpu();
    let good = Task::new(1).next_batch();
    let refused = |session: &mut dyn easylabs_api::Session, batch| {
        let error = session.train_step(&batch).unwrap_err();
        (error.code(), error.to_string())
    };

    let mut missing = good.clone();
    missing.remove("ids");
    let (code, message) = refused(session.as_mut(), missing);
    assert_eq!(code, "EL-API-402");
    assert_eq!(message, "the batch field \"ids\" is missing");

    let mut no_target = good.clone();
    no_target.remove(TARGET);
    let (code, message) = refused(session.as_mut(), no_target);
    assert_eq!(code, "EL-API-402");
    assert_eq!(message, "the batch field \"target\" is missing");

    let mut unknown = good.clone();
    unknown.insert("extra".to_owned(), good["ids"].clone());
    let (code, message) = refused(session.as_mut(), unknown);
    assert_eq!(code, "EL-API-402");
    assert!(message.contains("\"extra\" is not a field"), "{message}");

    let mut floats = good.clone();
    let values = vec![0.0; BATCH * CONTEXT];
    floats.insert(
        "ids".to_owned(),
        HostTensor::f32(vec![BATCH, CONTEXT], values).unwrap(),
    );
    let (code, message) = refused(session.as_mut(), floats);
    assert_eq!(code, "EL-API-402");
    assert!(
        message.contains("holds f32 values, i64 is needed"),
        "{message}"
    );

    let mut other_length = good.clone();
    other_length.insert(
        TARGET.to_owned(),
        HostTensor::i64(vec![BATCH, 4], vec![0; BATCH * 4]).unwrap(),
    );
    let (code, message) = refused(session.as_mut(), other_length);
    assert_eq!(code, "EL-API-402");
    assert!(
        message.contains("\"seq\" is 16 in one place and 4 in another"),
        "{message}"
    );

    let mut outside = good.clone();
    outside.insert(
        "ids".to_owned(),
        HostTensor::i64(vec![BATCH, CONTEXT], vec![32; BATCH * CONTEXT]).unwrap(),
    );
    let (code, message) = refused(session.as_mut(), outside);
    assert_eq!(code, "EL-API-403");
    assert_eq!(
        message,
        "node \"ids\": the input \"ids\" holds the token 32, the vocabulary has 32 entries"
    );

    let mut too_long = good.clone();
    for field in ["ids", TARGET] {
        too_long.insert(
            field.to_owned(),
            HostTensor::i64(vec![1, 17], vec![0; 17]).unwrap(),
        );
    }
    let (code, message) = refused(session.as_mut(), too_long);
    assert_eq!(code, "EL-API-403");
    assert!(message.contains("sequences of 17 tokens, the context of the model is 16"));

    // None of this changed the session: it still trains.
    assert_eq!(session.steps_done(), 0);
    session.train_step(&good).unwrap();
}

#[test]
fn the_engine_states_its_name_and_lists_the_processor_first() {
    use easylabs_api::Engine;
    let engine = Setup::new(mlp()).engine;
    let info = engine.info();
    assert_eq!(
        (info.name.as_str(), info.version.as_str()),
        ("burn", "0.22.1")
    );
    let devices = engine.devices();
    assert_eq!(devices[0].kind, DeviceChoice::Cpu);
    assert!(devices[0].repeats_exactly);
    assert!(
        devices
            .iter()
            .skip(1)
            .all(|device| device.kind == DeviceChoice::Gpu)
    );
}

#[test]
fn starting_values_follow_the_seed_and_the_name_of_the_tensor() {
    use easylabs_api::{Init, ParamDecl, ParamGroup, parameter_name};

    let scratch = Scratch::new("starting-values");
    let setup = Setup::new(mlp());
    let fresh = saved_bytes(setup.cpu().as_ref(), &scratch, "fresh");
    // The first linear layer mixes 32 features into 64: a matrix of uniform values up to
    // one over the root of 32. A checkpoint holds its numbers as they are, four bytes each.
    let declared = ParamDecl {
        name: "weight".to_owned(),
        shape: vec![32, 64],
        init: Init::Uniform {
            bound: 1.0 / 32f32.sqrt(),
        },
        group: ParamGroup::Weight,
    };
    let holds = |node: &str, seed: u64| {
        let name = parameter_name(&node.into(), &declared.name);
        let expected: Vec<u8> = declared
            .initial_values(seed, &name)
            .unwrap()
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        fresh
            .windows(expected.len())
            .any(|window| window == expected)
    };
    assert!(holds("l1", setup.seed));
    assert!(!holds("l1", setup.seed + 1));
    assert!(!holds("l2", setup.seed));
}

#[test]
fn tensor_graphs_of_the_earlier_application_train_after_their_import() {
    let files: [(&[u8], usize, usize); 2] = [
        (
            include_bytes!("../../easylabs-ir/tests/data/legacy/tensor_graph_causal.json"),
            259,
            32,
        ),
        (
            include_bytes!("../../easylabs-ir/tests/data/legacy/tensor_graph_embedding_head.json"),
            16,
            16,
        ),
    ];
    for (file, vocabulary, context) in files {
        let graph = easylabs_ir::import_legacy(&easylabs_ir::parse(file).unwrap()).unwrap();
        let setup = Setup::new(graph).with_adamw();
        let mut session = setup.cpu();
        // Every sequence counts upwards; the target is the token that follows.
        let rows = 4;
        let ids: Vec<i64> = (0..rows * context)
            .map(|place| ((place / context * 7 + place % context) % vocabulary) as i64)
            .collect();
        let targets: Vec<i64> = ids.iter().map(|id| (id + 1) % vocabulary as i64).collect();
        let shape = vec![rows, context];
        let batch = [
            (
                "ids".to_owned(),
                HostTensor::i64(shape.clone(), ids).unwrap(),
            ),
            (TARGET.to_owned(), HostTensor::i64(shape, targets).unwrap()),
        ]
        .into();
        let losses: Vec<f32> = (0..30)
            .map(|_| session.train_step(&batch).unwrap().loss)
            .collect();
        assert!(
            losses[29] < losses[0] * 0.8,
            "{}: {} -> {}",
            setup.graph.name,
            losses[0],
            losses[29]
        );
        let scores = &session.eval(&batch).unwrap().outputs[0];
        assert_eq!(scores.shape(), &[rows, context, vocabulary]);
    }
}
