//! What a checkpoint is bound to: its size is held to the limit for checkpoints, not to the
//! one for small files, and checked before a session trains; it continues only a run
//! planned for the same number of steps; it never holds numbers that are not finite.

mod common;

use common::{
    Scratch, Setup, Task, checked, loss_bits, mlp, noisy_setup, read, saved_bytes, train,
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{Graph, Hardware, Limits, ParamValue, SafetyProfile};
use std::fs;

/// The limits of the learning profile on a machine with 16 GiB of memory.
fn learning() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

/// The reference graph without attention, widened so that one matrix has 1024 × 300
/// numbers: 1,228,800 bytes, more than the 1 MiB the learning profile allows for a file
/// that is read as a whole.
fn wide_mlp() -> Graph {
    let mut graph = mlp();
    for node in &mut graph.nodes {
        let width = match node.id.as_str() {
            "emb" => 1024,
            "l1" => 300,
            _ => continue,
        };
        node.params
            .insert("width".to_owned(), ParamValue::Int(width));
    }
    graph
}

#[test]
fn a_checkpoint_larger_than_a_small_file_is_saved_and_loaded_under_the_learning_profile() {
    let scratch = Scratch::new("learning-profile");
    let mut setup = Setup::new(wide_mlp()).with_adamw();
    setup.limits = learning();
    assert_eq!(setup.limits.files.max_file_bytes, 1_048_576);

    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 2);
    let path = scratch.file("checkpoint");
    session.save(&path).unwrap();
    // The weights and the two running means of AdamW, each with the large matrix.
    let size = fs::metadata(&path).unwrap().len();
    assert!(size > 3 * 1_228_800, "the checkpoint has {size} bytes");

    let mut fresh = setup.cpu();
    fresh.load(checked(&path)).unwrap();
    assert_eq!(fresh.steps_done(), 2);
    let batch = task.next_batch();
    let (one, other) = (
        session.train_step(&batch).unwrap(),
        fresh.train_step(&batch).unwrap(),
    );
    assert_eq!(one.loss.to_bits(), other.loss.to_bits());
}

#[test]
fn a_session_whose_checkpoints_could_not_be_loaded_again_is_refused_before_it_trains() {
    let scratch = Scratch::new("checkpoint-limit");
    // The size of a checkpoint of the plain model: its weights and the header, nothing an
    // optimizer keeps.
    let plain = Setup::new(mlp());
    let file = u64::try_from(saved_bytes(plain.cpu().as_ref(), &scratch, "plain").len()).unwrap();

    // Not even the weights fit: refused when the session is prepared.
    let mut tiny = Setup::new(mlp());
    tiny.engine = BurnEngine::new().with_checkpoint_limit(1_000);
    let error = tiny.compile(easylabs_ir::DeviceChoice::Cpu).err().unwrap();
    assert_eq!(error.code(), "EL-API-406");
    let message = error.to_string();
    assert!(
        message.contains("more than the 1000 bytes a session reads"),
        "{message}"
    );
    assert!(message.ends_with("(EL-ENGINE-005)"), "{message}");

    // The weights and the header fit, the two running means AdamW makes in its first step
    // do not: that step is refused, and the session stays as it was.
    let mut adamw = Setup::new(mlp()).with_adamw();
    adamw.engine = BurnEngine::new().with_checkpoint_limit(file + 64);
    let mut session = adamw.cpu();
    let before = saved_bytes(session.as_ref(), &scratch, "before");
    let error = session
        .train_step(&Task::new(adamw.seed).next_batch())
        .unwrap_err();
    assert_eq!(error.code(), "EL-API-406");
    assert!(error.to_string().contains("(EL-ENGINE-005)"), "{error}");
    assert_eq!(session.steps_done(), 0);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));

    // The tensors fit, the file with its header does not. The session is refused when it is
    // prepared, before it takes a step it could not save.
    let mut tight = Setup::new(mlp());
    tight.engine = BurnEngine::new().with_checkpoint_limit(file - 1);
    let error = tight.compile(easylabs_ir::DeviceChoice::Cpu).err().unwrap();
    assert_eq!(error.code(), "EL-API-406");
    assert!(error.to_string().contains("(EL-ENGINE-005)"), "{error}");
}

#[test]
fn a_session_that_is_prepared_can_save_after_every_step_of_its_run() {
    let scratch = Scratch::new("checkpoint-limit-run");
    let plain = Setup::new(mlp());
    let file = u64::try_from(saved_bytes(plain.cpu().as_ref(), &scratch, "plain").len()).unwrap();
    // The smallest limit a session is prepared with: the header is counted as it is at the
    // end of the run, so it lies a little above the file of the first checkpoint.
    let (limit, mut session) = (file - 8..file + 64)
        .find_map(|limit| {
            let mut setup = Setup::new(mlp());
            setup.engine = BurnEngine::new().with_checkpoint_limit(limit);
            let session = setup.compile(easylabs_ir::DeviceChoice::Cpu).ok()?;
            Some((limit, session))
        })
        .unwrap();
    assert!(limit >= file, "{limit} < {file}");
    let mut task = Task::new(plain.seed);
    for step in 0..plain.total_steps {
        session.train_step(&task.next_batch()).unwrap();
        let path = scratch.file(&format!("step-{step}"));
        session.save(&path).unwrap();
        assert!(u64::try_from(read(&path).len()).unwrap() <= limit);
    }
}

#[test]
fn a_run_continued_with_its_plan_equals_a_run_in_one_piece() {
    let scratch = Scratch::new("plan");
    let make = || {
        let mut setup = noisy_setup().with_adamw();
        setup.total_steps = 30;
        setup
    };
    let setup = make();

    let mut whole = setup.cpu();
    let mut task = Task::new(setup.seed);
    let reports = train(whole.as_mut(), &mut task, 30);
    let expected = saved_bytes(whole.as_ref(), &scratch, "whole");

    let mut started = setup.cpu();
    let mut task = Task::new(setup.seed);
    let before = train(started.as_mut(), &mut task, 10);
    let path = scratch.file("after-10");
    started.save(&path).unwrap();
    drop(started);

    let mut continued = make().cpu();
    continued.load(checked(&path)).unwrap();
    let after = train(continued.as_mut(), &mut task, 20);

    assert_eq!(loss_bits(&before), loss_bits(&reports[..10]));
    assert_eq!(loss_bits(&after), loss_bits(&reports[10..]));
    let rates = |reports: &[easylabs_api::StepReport]| -> Vec<u32> {
        reports
            .iter()
            .map(|report| report.learning_rate.to_bits())
            .collect()
    };
    assert_eq!(rates(&after), rates(&reports[10..]));
    // Weights, the running means of the optimizer and the streams of random numbers.
    assert!(expected == saved_bytes(continued.as_ref(), &scratch, "continued"));
}

#[test]
fn a_run_planned_for_fewer_steps_is_not_continued_as_a_longer_one() {
    let scratch = Scratch::new("longer");
    let planned = |steps: u64| {
        let mut setup = Setup::new(mlp()).with_adamw();
        setup.total_steps = steps;
        setup
    };

    // The cosine schedule falls over the planned steps: after 5 of 10 steps the rate is
    // lower than after 5 of 30.
    let rate_at_5 = |steps: u64| {
        let setup = planned(steps);
        let mut session = setup.cpu();
        train(session.as_mut(), &mut Task::new(setup.seed), 6)[5].learning_rate
    };
    assert!(rate_at_5(10) < rate_at_5(30));

    let short = planned(10);
    let mut session = short.cpu();
    train(session.as_mut(), &mut Task::new(short.seed), 10);
    let path = scratch.file("ten");
    session.save(&path).unwrap();

    let mut longer = planned(30).cpu();
    let before = saved_bytes(longer.as_ref(), &scratch, "before");
    let error = longer.load(checked(&path)).unwrap_err();
    assert_eq!(error.code(), "EL-API-405");
    assert!(
        error.to_string().contains(
            "was written for a run of 10 steps, this session was prepared for 30; a run of \
             another length starts anew (EL-ENGINE-014)"
        ),
        "{error}"
    );
    assert_eq!(longer.steps_done(), 0);
    assert!(before == saved_bytes(longer.as_ref(), &scratch, "after"));
}

/// The bytes of a checkpoint with the first number of the tensor `name` replaced.
fn with_first_number(bytes: &[u8], name: &str, number: f32) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let start = header[name]["data_offsets"][0].as_u64().unwrap();
    let at = 8 + length + usize::try_from(start).unwrap();
    let mut changed = bytes.to_vec();
    changed[at..at + 4].copy_from_slice(&number.to_le_bytes());
    changed
}

#[test]
fn a_checkpoint_with_numbers_that_are_not_finite_is_refused() {
    let scratch = Scratch::new("not-finite");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 2);
    let good = saved_bytes(session.as_ref(), &scratch, "good");

    for (name, tensor) in [
        ("weight", "l1/weight"),
        ("moment", "state:optimizer:mean/l1/weight"),
    ] {
        for number in [f32::NAN, f32::INFINITY] {
            let path = scratch.file(&format!("{name}-{number}"));
            fs::write(&path, with_first_number(&good, tensor, number)).unwrap();
            let mut fresh = setup.cpu();
            let error = fresh.load(checked(&path)).unwrap_err();
            assert_eq!(error.code(), "EL-API-405");
            assert!(
                error.to_string().contains(&format!(
                    "holds values that are not finite in the tensor \"{tensor}\" \
                     (EL-ENGINE-006)"
                )),
                "{error}"
            );
            assert_eq!(fresh.steps_done(), 0);
        }
    }
    assert_eq!(read(&scratch.file("good")), good);
}
