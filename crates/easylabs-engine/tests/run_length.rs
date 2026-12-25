//! A run has the number of steps it was planned for: a plan of none or of more than the
//! safety profile allows is refused, a complete run takes no further step, and a checkpoint
//! that claims more steps than its run has is refused.

mod common;

use common::{Scratch, Setup, Task, checked, mlp, read, saved_bytes, train, with_edited_header};
use easylabs_api::EngineError;
use easylabs_ir::DeviceChoice;
use std::fs;

/// The message of a refusal, with its code.
fn refusal(error: &EngineError, code: &str) -> String {
    assert_eq!(error.code(), "EL-API-406", "{error}");
    let message = error.to_string();
    assert!(message.ends_with(&format!("({code})")), "{message}");
    message
}

#[test]
fn a_run_without_steps_or_with_more_than_the_profile_allows_is_refused() {
    let mut setup = Setup::new(mlp());
    setup.total_steps = 0;
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    refusal(&error, "EL-ENGINE-201");

    let most = setup.limits.training.max_steps;
    setup.total_steps = most + 1;
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    let message = refusal(&error, "EL-ENGINE-202");
    assert!(message.contains(&format!("{}", most + 1)), "{message}");
    assert!(message.contains(&format!("{most}")), "{message}");

    setup.total_steps = most;
    setup.compile(DeviceChoice::Cpu).unwrap();
    setup.total_steps = 1;
    setup.compile(DeviceChoice::Cpu).unwrap();
}

#[test]
fn a_complete_run_takes_no_further_step_but_can_still_be_evaluated() {
    let scratch = Scratch::new("complete");
    // Four steps: the warm-up of the cosine schedule takes three, and it has to end before
    // the last step.
    let mut setup = Setup::new(mlp()).with_adamw();
    setup.total_steps = 4;
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 4);
    assert_eq!(session.steps_done(), 4);
    let complete = saved_bytes(session.as_ref(), &scratch, "complete");

    let batch = task.next_batch();
    let error = session.train_step(&batch).unwrap_err();
    let message = refusal(&error, "EL-ENGINE-203");
    assert!(message.contains("4 steps"), "{message}");
    assert_eq!(session.steps_done(), 4);
    assert_eq!(saved_bytes(session.as_ref(), &scratch, "after"), complete);
    let loss = session.eval(&batch).unwrap().loss.unwrap();
    assert!(loss.is_finite());

    // The same holds for a session that continues from the complete run.
    let mut continued = setup.cpu();
    continued.load(checked(&scratch.file("complete"))).unwrap();
    assert_eq!(continued.steps_done(), 4);
    let error = continued.train_step(&batch).unwrap_err();
    refusal(&error, "EL-ENGINE-203");
    assert_eq!(
        continued.eval(&batch).unwrap().loss.unwrap().to_bits(),
        loss.to_bits()
    );
}

#[test]
fn a_checkpoint_that_counts_more_steps_than_its_run_has_is_refused() {
    let scratch = Scratch::new("past-the-end");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");

    for done in [setup.total_steps + 1, u64::MAX] {
        let path = scratch.file(&format!("done-{done}"));
        let edited = with_edited_header(&good, |_, entry| {
            entry["steps_done"] = serde_json::json!(done);
        });
        fs::write(&path, edited).unwrap();
        let mut fresh = setup.cpu();
        let error = fresh.load(checked(&path)).unwrap_err();
        assert_eq!(error.code(), "EL-API-405", "{error}");
        let message = error.to_string();
        assert!(message.ends_with("(EL-ENGINE-021)"), "{message}");
        assert!(message.contains(&format!("{done}")), "{message}");
        assert_eq!(fresh.steps_done(), 0);
        // The refused file left the session as it was: it still trains from the start.
        let report = fresh
            .train_step(&Task::new(setup.seed).next_batch())
            .unwrap();
        assert_eq!(report.step, 0);
    }
    assert_eq!(read(&scratch.file("good")), good);
}
