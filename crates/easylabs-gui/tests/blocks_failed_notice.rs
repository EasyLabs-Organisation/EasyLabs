//! When the blocks of an opened project cannot be read, also because the task that reads
//! them was refused, the status bar says so with the code: the project is never left with
//! an empty list of blocks without a word.

mod common;

use common::{
    WIDE, create_project, fake_core, harness_with, open_project, save_settings, scratch_folder,
    services,
};
use easylabs_gui::Areas;
use easylabs_workbench::{CoreMethod, WbError};
use std::time::Duration;

#[test]
fn blocks_that_cannot_be_read_are_said_in_the_status_bar() {
    let scratch = scratch_folder("blocks-failed");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    core.set_failure(CoreMethod::Blocks, Some(WbError::TooManyTasks.into()));
    let mut harness = harness_with(services(core, &scratch), Areas::standard(), WIDE);
    open_project(&mut harness);
    let notices = harness.state().notices().to_vec();
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("blocks of the project") && notice.contains("EL-WB-030")),
        "the status bar says that the blocks are missing and why: {notices:?}"
    );
}
