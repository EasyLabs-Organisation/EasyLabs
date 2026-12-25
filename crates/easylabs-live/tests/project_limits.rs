//! The limits the window is given for a project: never freer for a folder open for reading
//! only than for one the user allows in the strictest profile.

mod common;

use common::{Scratch, live, new_project};
use easylabs_ir::{Hardware, SafetyProfile};
use easylabs_workbench::Core;

#[test]
fn a_folder_open_for_reading_only_gets_the_limits_of_the_learning_profile() {
    let scratch = Scratch::new("read-only-limits");
    let maker = live(&scratch.path("maker"));
    let made = new_project(&maker, &scratch.path("lab"));
    let other = live(&scratch.path("other"));
    let reading = other.open_project(&made.folder).unwrap();
    assert_eq!(reading.profile.profile(), None);
    let learning = SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 });
    assert_eq!(made.limits, learning);
    assert_eq!(reading.limits, learning);
}
