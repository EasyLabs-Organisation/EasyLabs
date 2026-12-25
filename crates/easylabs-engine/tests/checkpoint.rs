//! Checkpoints: a run that is saved and continued equals a run in one piece, and a file
//! that is not a whole checkpoint of the same model is refused.

mod common;

use common::{
    Scratch, Setup, Task, block_use, checked, loss_bits, mlp, noisy_setup, read, saved_bytes,
    train, transformer_block,
};
use easylabs_ir::{ParamValue, fingerprint, verify_file};
use std::fs;

/// Trains `total` steps in one piece, and `first` steps followed by save, load into a
/// fresh session and the remaining steps. Both have to agree bit for bit.
fn assert_continues_exactly(make: impl Fn() -> Setup, total: usize, first: usize) {
    let scratch = Scratch::new("continue");
    let setup = make();

    let mut whole = setup.cpu();
    let mut task = Task::new(setup.seed);
    let reports = train(whole.as_mut(), &mut task, total);
    let expected = saved_bytes(whole.as_ref(), &scratch, "whole");

    let mut started = setup.cpu();
    let mut task = Task::new(setup.seed);
    let before = train(started.as_mut(), &mut task, first);
    let checkpoint = scratch.file("checkpoint");
    started.save(&checkpoint).unwrap();
    drop(started);

    let mut continued = make().cpu();
    continued.load(checked(&checkpoint)).unwrap();
    assert_eq!(continued.steps_done(), first as u64);
    let after = train(continued.as_mut(), &mut task, total - first);

    assert_eq!(loss_bits(&before), loss_bits(&reports[..first]));
    assert_eq!(loss_bits(&after), loss_bits(&reports[first..]));
    assert_eq!(after[0].step, first as u64);
    assert_eq!(after[0].learning_rate, reports[first].learning_rate);
    assert!(
        expected == saved_bytes(continued.as_ref(), &scratch, "continued"),
        "the continued run ends with other weights, optimizer state or random numbers"
    );
}

#[test]
fn a_continued_mlp_equals_a_run_in_one_piece() {
    assert_continues_exactly(|| Setup::new(mlp()).with_adamw(), 12, 5);
}

#[test]
fn a_continued_transformer_block_equals_a_run_in_one_piece() {
    assert_continues_exactly(|| Setup::new(transformer_block()).with_adamw(), 12, 7);
}

#[test]
fn a_continued_run_with_momentum_equals_a_run_in_one_piece() {
    let make = || {
        let mut setup = Setup::new(mlp());
        setup.optimizer = block_use(
            "std.sgd",
            &[
                ("momentum", ParamValue::Float(0.9)),
                ("weight_decay", ParamValue::Float(0.01)),
            ],
        );
        setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(0.05))]);
        setup
    };
    assert_continues_exactly(make, 10, 4);
}

#[test]
fn a_continued_run_draws_the_random_numbers_it_would_have_drawn() {
    assert_continues_exactly(|| noisy_setup().with_adamw(), 10, 4);
}

#[test]
fn a_checkpoint_holds_weights_optimizer_state_random_state_and_steps() {
    let scratch = Scratch::new("contents");
    let setup = noisy_setup().with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 3);
    let bytes = saved_bytes(session.as_ref(), &scratch, "checkpoint");

    // A safetensors file: eight bytes with the length of the header, then the header.
    let length = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
    let header = std::str::from_utf8(&bytes[8..8 + length]).unwrap();
    for expected in [
        "\"emb/weight\"",
        "\"l1/bias\"",
        "\"state:optimizer:mean/emb/weight\"",
        "\"state:optimizer:square/out/bias\"",
        "\"state:node.noise_a:calls\"",
        "easylabs-checkpoint",
        "\\\"steps_done\\\":3",
        "\\\"total_steps\\\":50",
        "\\\"node.noise_a\\\":",
        "\\\"node.noise_b\\\":",
    ] {
        assert!(
            header.contains(expected),
            "{expected} is missing in {header}"
        );
    }
}

#[test]
fn an_existing_file_is_not_replaced() {
    let scratch = Scratch::new("no-overwrite");
    let session = Setup::new(mlp()).cpu();
    let path = scratch.file("checkpoint");
    fs::write(&path, b"something else").unwrap();
    let error = session.save(&path).unwrap_err();
    assert_eq!(error.code(), "EL-API-405");
    assert!(
        error
            .to_string()
            .contains("already exists and was not replaced")
    );
    assert_eq!(read(&path), b"something else");
}

#[test]
fn a_damaged_or_missing_checkpoint_is_refused_and_changes_nothing() {
    let scratch = Scratch::new("damaged");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 2);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    train(session.as_mut(), &mut task, 2);
    let before = saved_bytes(session.as_ref(), &scratch, "before");

    let refused = |session: &mut dyn easylabs_api::Session, name: &str, bytes: &[u8]| {
        let path = scratch.file(name);
        fs::write(&path, bytes).unwrap();
        let error = session.load(checked(&path)).unwrap_err();
        assert_eq!(error.code(), "EL-API-405", "{error}");
        assert!(error.to_string().contains(name), "{error}");
        error.to_string()
    };

    // Half written, as after a crash in the middle of a write.
    let message = refused(session.as_mut(), "half", &good[..good.len() / 2]);
    assert!(
        message.contains("is not a readable checkpoint"),
        "{message}"
    );
    refused(session.as_mut(), "empty", &[]);
    refused(session.as_mut(), "text", b"not a checkpoint at all");
    // A missing file never becomes a checked file, so it cannot reach the session.
    let missing = scratch.file("missing");
    let error = verify_file(&missing, &fingerprint(&good), None, u64::MAX).unwrap_err();
    assert_eq!(error.code(), "EL-IR-311", "{error}");
    let message = error.to_string();
    assert!(message.contains("missing"), "{message}");
    assert!(message.contains("could not be read"), "{message}");

    // One weight tensor short: cut the last four bytes and the file no longer adds up.
    refused(session.as_mut(), "short", &good[..good.len() - 4]);

    assert_eq!(session.steps_done(), 4);
    assert!(before == saved_bytes(session.as_ref(), &scratch, "after"));
}

#[test]
fn a_checkpoint_of_another_model_or_recipe_is_refused() {
    let scratch = Scratch::new("foreign");
    let setup = Setup::new(mlp());
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let path = scratch.file("mlp");
    session.save(&path).unwrap();

    let refused = |setup: Setup, expected: &str| {
        let mut other = setup.cpu();
        let before = saved_bytes(other.as_ref(), &scratch, "other-before");
        let error = other.load(checked(&path)).unwrap_err();
        assert_eq!(error.code(), "EL-API-405");
        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(other.steps_done(), 0);
        assert!(before == saved_bytes(other.as_ref(), &scratch, "other-after"));
        fs::remove_file(scratch.file("other-before")).unwrap();
        fs::remove_file(scratch.file("other-after")).unwrap();
    };
    let other_model = "belongs to another model or recipe than this session was prepared for \
                       (EL-ENGINE-013)";
    refused(Setup::new(transformer_block()), other_model);
    refused(Setup::new(mlp()).with_adamw(), other_model);
    let mut other_seed = Setup::new(mlp());
    other_seed.seed = 18;
    refused(other_seed, other_model);

    // A run planned for more steps would not continue as it began: the learning rate of a
    // schedule depends on the number of steps.
    let mut longer = Setup::new(mlp());
    longer.total_steps = 500;
    refused(
        longer,
        "was written for a run of 50 steps, this session was prepared for 500; a run of \
         another length starts anew (EL-ENGINE-014)",
    );

    // The same request continues.
    let mut same = Setup::new(mlp()).cpu();
    same.load(checked(&path)).unwrap();
    assert_eq!(same.steps_done(), 1);
}

#[test]
fn a_checkpoint_larger_than_the_limit_is_refused() {
    let scratch = Scratch::new("too-large");
    let mut setup = Setup::new(mlp());
    let own = scratch.file("own");
    setup.cpu().save(&own).unwrap();
    // A file larger than the session reads: a session whose own checkpoints fit its limit
    // loads one with the running means of AdamW. (A session whose own checkpoint does not
    // fit is refused when it is prepared.)
    let limit = fs::metadata(&own).unwrap().len() + 64;
    let larger = Setup::new(mlp()).with_adamw();
    let mut trained = larger.cpu();
    train(trained.as_mut(), &mut Task::new(larger.seed), 1);
    let path = scratch.file("checkpoint");
    trained.save(&path).unwrap();
    assert!(fs::metadata(&path).unwrap().len() > limit);
    setup.engine = easylabs_engine::BurnEngine::new().with_checkpoint_limit(limit);
    let error = setup.cpu().load(checked(&path)).unwrap_err();
    assert_eq!(error.code(), "EL-API-405");
    let message = error.to_string();
    assert!(
        message.contains(&format!("larger than {limit} bytes")),
        "{message}"
    );
    assert!(message.ends_with("(EL-ENGINE-001)"), "{message}");
}

#[test]
fn the_limit_for_checkpoints_is_not_the_limit_for_small_files() {
    let scratch = Scratch::new("small-file-limit");
    let mut setup = Setup::new(mlp());
    let path = scratch.file("checkpoint");
    setup.cpu().save(&path).unwrap();
    setup.limits.files.max_file_bytes = 1_000;
    assert!(fs::metadata(&path).unwrap().len() > 1_000);
    let mut session = setup.cpu();
    session.load(checked(&path)).unwrap();
}
