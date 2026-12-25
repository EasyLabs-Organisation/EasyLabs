//! Other machines through the gateway: the list is the one the command line uses, and what
//! cannot be computed on a machine is refused before anything connects.

mod common;

use common::{Scratch, easylabs, live, new_project};
use easylabs_workbench::{
    AgreedStart, Core, JobId, LeftThere, MachineConnection, RunId, TaskContext,
};
use std::fs;

fn attic() -> MachineConnection {
    MachineConnection {
        name: "Attic".to_owned(),
        host: "lab.example".to_owned(),
        port: 2222,
        user: "anna".to_owned(),
        key_file: None,
        folder: MachineConnection::usual_folder("anna"),
    }
}

#[test]
fn the_window_and_the_command_line_share_the_machines() {
    let scratch = Scratch::new("machines-list");
    let home = scratch.path("home");
    let core = live(&home);
    let task = TaskContext::detached();
    assert!(core.machines(&task).unwrap().is_empty());
    core.add_machine(&attic()).unwrap();
    let twice = core.add_machine(&attic()).unwrap_err();
    assert_eq!(twice.code, "EL-REMOTE-113");
    let listed = easylabs(&home, &["machines"]);
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert!(listed.contains("Attic"), "{listed}");
    let moved = MachineConnection {
        host: "other.example".to_owned(),
        ..attic()
    };
    core.change_machine(&moved).unwrap();
    let machines = core.machines(&task).unwrap();
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0].connection, moved);
    assert_eq!(machines[0].facts, None);
    easylabs(&home, &["machine-remove", "--name", "Attic"]);
    assert!(core.machines(&task).unwrap().is_empty());
    let gone = core.remove_machine("Attic").unwrap_err();
    assert_eq!(gone.code, "EL-REMOTE-114");
    let gone = core.check_machine("Attic", &task).unwrap_err();
    assert_eq!(gone.code, "EL-REMOTE-114");
}

#[test]
fn a_driver_that_did_not_answer_the_check_is_named_in_the_window_and_in_the_command_line() {
    let scratch = Scratch::new("machines-driver");
    let home = scratch.path("home");
    let core = live(&home);
    core.add_machine(&attic()).unwrap();
    // What the check of such a machine leaves in the list.
    let list = home.join("machines.json");
    let found = "\"check\": {\"at_unix\": 1766400000, \"system\": \"Linux\", \
                 \"architecture\": \"x86_64\", \"memory_mib\": 32000, \"cards\": [], \
                 \"silent_driver\": true}";
    let text = fs::read_to_string(&list).unwrap();
    assert!(text.contains("\"check\": null"), "{text}");
    fs::write(&list, text.replace("\"check\": null", found)).unwrap();
    let machines = core.machines(&TaskContext::detached()).unwrap();
    let facts = machines[0].facts.as_ref().expect("it was checked");
    assert!(facts.cards.is_empty() && facts.silent_driver, "{facts:?}");
    let listed = easylabs(&home, &["machines"]);
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert!(
        listed.contains("the NVIDIA driver there does not answer"),
        "{listed}"
    );
}

#[test]
fn a_run_whose_note_cannot_be_read_is_shown_refused_and_given_up() {
    let scratch = Scratch::new("machines-unreadable");
    let core = live(&scratch.path("home"));
    let lab = scratch.path("lab");
    let project = new_project(&core, &lab);
    // A run that was sent, and of whose note only the beginning is left.
    let folder = lab.join("runs").join("r1");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("remote.json"), "{\"schema_version\": 1,").unwrap();
    let run = RunId::new("r1");
    let listed = core.runs(&project).unwrap();
    let place = listed[0].place.as_ref().expect("it may be on a machine");
    assert_eq!(place.machine, None);
    assert_eq!(place.left, LeftThere::Run);
    assert!(!listed[0].resumable);
    for same_machine in [false, true] {
        let refused = core.reconnect_run(&project, &run, same_machine);
        assert_eq!(refused.unwrap_err().code, "EL-CORE-189");
    }
    let there = core.give_up_run(&project, &run).unwrap();
    assert_eq!(there, "easylabs-r1-part*");
    assert!(core.runs(&project).unwrap().is_empty());
}

/// The connection entered now has another identifier than the one the run was sent over. The user
/// can say that it is the same machine all the same; before that nothing is asked of it.
#[test]
fn a_run_behind_another_connection_is_refused_until_the_user_confirms_the_machine() {
    let scratch = Scratch::new("machines-moved");
    let core = live(&scratch.path("home"));
    let lab = scratch.path("lab");
    let project = new_project(&core, &lab);
    let folder = lab.join("runs").join("r1");
    fs::create_dir_all(&folder).unwrap();
    let note = folder.join("remote.json");
    let text = "{\"schema_version\": 1, \"machine\": \"Attic\", \"connection\": \"c1\", \
                \"place\": \"easylabs-r1-part1-6f\", \"segment\": 1, \"left\": \"run\"}";
    fs::write(&note, text).unwrap();
    core.add_machine(&attic()).unwrap();
    let refused = |same_machine| {
        let run = RunId::new("r1");
        let refused = core.reconnect_run(&project, &run, same_machine);
        refused.unwrap_err().code
    };
    assert_eq!(refused(false), "EL-CORE-185");
    // Past the question about the connection: only the check of the machine is missing.
    assert_eq!(refused(true), "EL-REMOTE-115");
    assert_eq!(fs::read_to_string(&note).unwrap(), text);
}

#[test]
fn a_run_is_refused_for_a_machine_that_is_not_ready_and_leaves_nothing_behind() {
    let scratch = Scratch::new("machines-refused");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    let agreed = AgreedStart {
        machine: "Attic".to_owned(),
        ..AgreedStart::default()
    };
    let start = || core.start_run_on(&project, &recipe, false, &agreed);
    assert_eq!(start().unwrap_err().code, "EL-REMOTE-114");
    core.add_machine(&attic()).unwrap();
    assert_eq!(start().unwrap_err().code, "EL-REMOTE-115");
    assert!(core.runs(&project).unwrap().is_empty());
    assert!(core.active_jobs().is_empty());
    let away = core.reconnect_run(&project, &RunId::new("run-1"), false);
    assert_eq!(away.unwrap_err().code, "EL-CORE-183");
    assert!(core.give_up_run(&project, &RunId::new("run-1")).is_err());
    assert!(core.leave_job(JobId(7)).is_err());
}
