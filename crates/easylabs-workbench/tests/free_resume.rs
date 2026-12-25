//! A run in the free profile needs the user's confirmation for every start, a resume
//! included: a confirmation given for an earlier start is not used again.

mod common;

use common::fake::{fake, new_project, recipe};
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{Core, ManualClock, TaskContext};
use std::sync::Arc;

#[test]
fn resuming_a_free_run_asks_for_a_new_confirmation() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let mut request = new_project("free");
    request.profile = SafetyProfile::Free;
    let project = core
        .create_project(&request, &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), true).unwrap();
    clock.advance(120);
    core.pump();
    core.cancel_job(ticket.job).unwrap();

    let error = core.resume_run(&project, &ticket.run, false).unwrap_err();
    assert_eq!(error.code, "EL-WB-103", "{error}");
    // With a new confirmation for this resume, the run goes on.
    let resumed = core.resume_run(&project, &ticket.run, true).unwrap();
    assert_eq!(resumed.run, ticket.run);
}
