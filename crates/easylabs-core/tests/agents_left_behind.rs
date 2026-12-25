//! What a person decided for one project, and a change that was broken off, as the program
//! has to treat them afterwards.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{AgentRelease, Core, PROPOSALS_FOLDER, Project};
use std::{collections::BTreeSet, fs};

fn core(scratch: &Scratch) -> Core {
    Core::new(config(&scratch.path("settings"), no_worker()))
}

fn lab(core: &Core, scratch: &Scratch) -> Project {
    core.create_project(&scratch.path("lab"), "Lab", "tiny-bytes")
        .unwrap()
}

/// The decision was made for another project: the new one starts closed, whatever lay in its
/// folder before.
#[test]
fn a_new_project_in_the_place_of_an_opened_one_is_closed_to_agents() {
    let scratch = Scratch::new("agents-again");
    let core = core(&scratch);
    let first = lab(&core, &scratch);
    let released: BTreeSet<AgentRelease> = AgentRelease::ALL.into_iter().collect();
    core.open_to_agents(&first, &released).unwrap();
    assert_eq!(core.agent_releases(&first).unwrap(), Some(released));
    fs::remove_dir_all(&first.folder).unwrap();

    let second = lab(&core, &scratch);
    assert_eq!(second.folder, first.folder, "the same place");
    assert_eq!(core.agent_releases(&second).unwrap(), None);
}

/// Making a project says nothing about the other projects of the person.
#[test]
fn a_new_project_leaves_another_one_open_to_agents() {
    let scratch = Scratch::new("agents-other");
    let core = core(&scratch);
    let open = lab(&core, &scratch);
    core.open_to_agents(&open, &BTreeSet::new()).unwrap();
    core.create_project(&scratch.path("other"), "Other", "tiny-bytes")
        .unwrap();
    assert_eq!(core.agent_releases(&open).unwrap(), Some(BTreeSet::new()));
}

/// The status bar asks only for this number: without the change that was broken off nothing
/// tells the person that a file may hold half a decision.
#[test]
fn a_change_that_was_broken_off_is_counted_among_what_waits() {
    let scratch = Scratch::new("agents-broken");
    let core = core(&scratch);
    let project = lab(&core, &scratch);
    let folder = project.folder.join(PROPOSALS_FOLDER);
    fs::create_dir(&folder).unwrap();
    // What is left when the program ends right after the acceptance began.
    fs::write(folder.join(format!(".{}.accepting", "a".repeat(32))), b"{}").unwrap();
    assert_eq!(core.agent_overview(&project).unwrap().broken_off.len(), 1);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), 1);
    // Agents see nothing of the project, and the person is told all the same.
    assert_eq!(core.agent_releases(&project).unwrap(), None);
    assert_eq!(core.broken_off_agent_changes(&project).unwrap(), 1);
}
