//! Starting on another machine while the project changes: nothing goes there that the window
//! did not show, and what the graph file lacks keeps no start off that saves it first.

mod common;
mod design_support;
mod train_support;

use design_support::{Design, MAIN, Setup, design, graph, node};
use easylabs_workbench::{
    CoreFailure, CoreMethod, FakeMachines, MachineConnection, MachineFacts, MachineInfo, SentFile,
    SentKind,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;

/// How the radio button of the machine is named.
const ATTIC: &str = "Attic at anna@lab.example";

fn attic() -> MachineInfo {
    MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: MachineConnection {
            name: "Attic".to_owned(),
            host: "lab.example".to_owned(),
            port: MachineConnection::SSH_PORT,
            user: "anna".to_owned(),
            key_file: None,
            folder: MachineConnection::usual_folder("anna"),
        },
        facts: Some(MachineFacts {
            system: "Linux".to_owned(),
            architecture: "x86_64".to_owned(),
            memory_mib: 32 * 1024,
            cards: Vec::new(),
            silent_driver: false,
        }),
    }
}

/// Files of a run, each of 1 KB.
fn files(names: &[&str]) -> Option<Vec<SentFile>> {
    let file = |name: &&str| SentFile {
        kind: SentKind::Run,
        file: (*name).to_owned(),
        bytes: 1024,
    };
    Some(names.iter().map(file).collect())
}

/// A window on Design whose graph got a block that is not saved, with the machine "Attic".
/// A run of the graph file needs two files.
fn changed_graph(test: &str) -> Design {
    let first = graph("model", vec![node("input_1", "std.input", &[], &[])]);
    let setup = Setup::new(first).on_core().core(|builder| {
        builder
            .recipe("recipes/default.json", train_support::recipe(5))
            .fake_machines(FakeMachines {
                machines: Some(vec![attic()]),
                files: files(&["recipe.json", MAIN]),
                ..FakeMachines::default()
            })
    });
    let mut design = design(test, setup);
    design.click(Role::Button, "Insert Linear");
    assert!(design.unsaved(), "the inserted block is not saved");
    design
}

/// The project needs a third file from now on: the source of a block of the project.
fn needs_a_block(design: &Design) {
    design
        .core
        .fake_machines(|set| set.files = files(&["recipe.json", MAIN, "blocks/my.block.rhai"]));
}

/// Chooses the machine in the recipe, behind the line of what few people change.
fn choose_attic(design: &mut Design) {
    design.click(Role::DisclosureTriangle, "More settings");
    design.click(Role::RadioButton, ATTIC);
}

/// The machines runs were started on.
fn started_on(design: &Design) -> Vec<String> {
    design.core.fake_machines(|set| set.started_on.clone())
}

/// The graph saved for the start needs a file the list on screen did not have.
#[test]
fn a_graph_saved_for_the_start_goes_nowhere_before_its_files_are_shown() {
    let mut design = changed_graph("elsewhere-save-start");
    design.press(Modifiers::CTRL, Key::Num4);
    choose_attic(&mut design);
    assert!(design.shown_containing("The start sends 2 files"));
    needs_a_block(&design);
    assert!(!design.shown("Save and start"), "nothing starts yet");
    assert!(design.shown_containing("this place shows what is sent to the machine"));
    design.click(Role::Button, "Save the graph");
    assert!(!design.unsaved(), "the graph is saved");
    assert!(design.shown_containing("The graph is saved. Look at what is sent"));
    assert!(!design.shown("Save the graph"));
    assert!(started_on(&design).is_empty(), "a file went there unseen");
    assert!(design.shown_containing("The start sends 3 files"));
    design.click(Role::Button, "Start training");
    assert_eq!(started_on(&design), ["Attic"]);
}

/// The graph file cannot be read for a run, the graph on screen can: saving it is the way out.
#[test]
fn a_graph_file_that_cannot_be_sent_does_not_keep_the_start_from_saving_it() {
    let mut design = changed_graph("elsewhere-broken-file");
    let broken = CoreFailure::other("EL-CORE-006", "the graph file names a block that is gone");
    design
        .core
        .set_failure(CoreMethod::FilesToSend, Some(broken));
    design.press(Modifiers::CTRL, Key::Num4);
    choose_attic(&mut design);
    assert!(design.shown_containing("It is not known what the start would send"));
    design.core.set_failure(CoreMethod::FilesToSend, None);
    design.click(Role::Button, "Save the graph");
    assert!(!design.unsaved(), "the graph is saved");
    assert!(design.shown_containing("The start sends 2 files"));
    design.click(Role::Button, "Start training");
    assert_eq!(started_on(&design), ["Attic"]);
}

/// In another area the list is not in sight, and what it names may have changed there.
#[test]
fn a_start_from_another_area_shows_first_what_goes_to_the_machine() {
    let mut design = changed_graph("elsewhere-other-area");
    design.press(Modifiers::CTRL, Key::S);
    design.press(Modifiers::CTRL, Key::Num4);
    choose_attic(&mut design);
    design.press(Modifiers::CTRL, Key::Num1);
    needs_a_block(&design);
    design.press(Modifiers::CTRL, Key::K);
    design
        .harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("start training");
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    assert!(started_on(&design).is_empty(), "a file went there unseen");
    assert!(design.shown_containing("The start sends 3 files"));
    design.click(Role::Button, "Start training");
    assert_eq!(started_on(&design), ["Attic"]);
}
