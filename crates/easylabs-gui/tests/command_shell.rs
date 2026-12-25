//! The command line in the status bar says which shell it is written for, so that it is not
//! pasted into another one, and none is shown while something it needs is not chosen yet. It
//! is there for those who arrange the window themselves.

mod common;

use common::{WIDE, harness, press, save_settings, scratch_folder, services};
use easylabs_api::{CommandLevel, CommandSpec};
use easylabs_core::command_specs;
use easylabs_gui::App;
use easylabs_workbench::{Area, Arrangement, FakeCore, FakeCoreBuilder};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;

/// A window in `arrangement` that has shown the area Compare, which names the command that
/// lists the runs.
fn window(test: &str, arrangement: Arrangement) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = arrangement;
    });
    let core = Arc::new(
        FakeCore::builder()
            .command(CommandSpec {
                id: "runs".to_owned(),
                level: CommandLevel::Read,
                title: "Runs".to_owned(),
                summary: "Lists the runs.".to_owned(),
                arguments: Vec::new(),
            })
            .build(),
    );
    let mut harness = harness(services(core, &scratch), WIDE);
    common::wait_until_idle(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    harness
}

#[test]
fn the_command_line_names_its_shell() {
    let harness = window("command-shell", Arrangement::Expert);
    let group = harness.get_by_role_and_label(Role::Group, "Command line");
    let description = group.accesskit_node().description().unwrap_or_default();
    let shell = if cfg!(windows) { "PowerShell" } else { "POSIX" };
    assert!(
        description.contains("easylabs runs") && description.contains(shell),
        "{description}"
    );
    assert!(description.contains("cmd.exe"), "{description}");
}

/// In the fixed arrangement the line is not in the way; the palette still copies it.
#[test]
fn the_fixed_arrangement_does_not_show_the_command_line() {
    let harness = window("command-fixed", Arrangement::Simple);
    let shown = harness.query_by_role_and_label(Role::Group, "Command line");
    assert!(shown.is_none());
    assert_eq!(
        harness.state().command_line().as_deref(),
        Some("easylabs runs")
    );
}

/// The list of runs needs a project and a new project needs a folder. That nobody chose one
/// yet is no fault, so the window does not report it as one.
#[test]
fn a_command_that_still_lacks_what_it_needs_is_not_shown() {
    let scratch = scratch_folder("command-lacks");
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    // The commands of the program, with what each of them needs.
    let core = command_specs()
        .into_iter()
        .fold(FakeCore::builder(), FakeCoreBuilder::command)
        .build();
    let mut harness = harness(services(Arc::new(core), &scratch), WIDE);
    common::wait_until_idle(&mut harness);
    for (key, area) in [(Key::Num5, Area::Compare), (Key::N, Area::Start)] {
        press(&mut harness, Modifiers::CTRL, key);
        assert_eq!(harness.state().state().area, area);
        assert_eq!(harness.state().command_line(), None, "{area:?}");
        let refused = harness.query_all_by_label_contains("EL-WB-").count();
        assert_eq!(refused, 0, "{area:?}");
    }
}
