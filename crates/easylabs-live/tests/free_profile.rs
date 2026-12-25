//! The free profile through the window: every start and every continuation of a run needs
//! the confirmation the user gives for it right then; one given earlier, in this program or
//! before it was started again, grants nothing.

mod common;

use common::{Scratch, follow, live, new_project};
use easylabs_core::{PROJECT_FILE, RunOptions};
use easylabs_ir::{ProjectFile, RequestedProfile, SafetyProfile, TomlFile};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, JobEnd};
use std::fs;

#[test]
fn a_run_in_the_free_profile_goes_on_only_with_a_confirmation_given_for_going_on() {
    let scratch = Scratch::new("free-resume");
    let home = scratch.path("home");
    let core = live(&home);
    let folder = scratch.path("lab");
    new_project(&core, &folder);
    let path = folder.join(PROJECT_FILE);
    let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
    file.safety_profile = RequestedProfile::new(SafetyProfile::Free);
    fs::write(&path, file.to_toml().unwrap()).unwrap();
    let project = core.trust_project(&folder, SafetyProfile::Free).unwrap();
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let confirmed = |stop_after| RunOptions {
        confirm_free: true,
        stop_after,
        allow_other_device: false,
    };
    let ticket = core
        .start_run_with(&project, &recipe, confirmed(Some(3)))
        .unwrap();
    assert_eq!(follow(&ticket.feed, |_| {}).1, JobEnd::Cancelled);
    // The confirmation of the start does not carry the run on, neither in this program nor
    // in the next one.
    let refused = |core: &LiveCore| {
        let failure = core.resume_run(&project, &ticket.run, false).unwrap_err();
        assert_eq!(failure.code, "EL-IR-322", "{failure:?}");
    };
    refused(&core);
    drop(core);
    let again = live(&home);
    refused(&again);
    // Confirmed for going on, it goes on; and the next time it asks again.
    let resumed = again
        .resume_run_with(&project, &ticket.run, confirmed(Some(6)))
        .unwrap();
    assert_eq!(follow(&resumed.feed, |_| {}).1, JobEnd::Cancelled);
    refused(&again);
    let finished = again.resume_run(&project, &ticket.run, true).unwrap();
    assert_eq!(follow(&finished.feed, |_| {}).1, JobEnd::Finished);
}
