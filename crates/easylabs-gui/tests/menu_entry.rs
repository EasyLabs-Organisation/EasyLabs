//! The entry in the menu of a Linux desktop: offered at the first start with the tick set,
//! made and removed in the settings, and never written without a word of the person. The files
//! are the same on every system, so the tests run on every one; only the program itself asks
//! whether it runs on Linux.

mod common;

use common::{WIDE, fake_core, harness, press, scratch_folder, services, wait_until_idle};
use easylabs_gui::{App, MenuEntry, MenuState};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::fs;
use std::path::Path;
use std::time::Duration;

const OFFER: &str = "Add EasyLabs to the menu of the system";

/// The entry for a program in the folder `name` of `scratch`.
fn entry_for(scratch: &Path, name: &str) -> MenuEntry {
    let program = scratch.join(name).join("easylabs-gui");
    MenuEntry::new(&scratch.join("data"), program)
}

/// The names of the files in the folder of the applications.
fn files(entry: &MenuEntry) -> Vec<String> {
    let Ok(folder) = fs::read_dir(entry.file().parent().unwrap()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = folder
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[track_caller]
fn click(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(role, label).click();
    wait_until_idle(harness);
}

/// Draws until the window shows `text`.
#[track_caller]
fn wait_for(harness: &mut Harness<'_, App>, text: &str) {
    for _ in 0..500 {
        harness.step();
        if harness.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("nothing shows “{text}”");
}

/// The settings open in a window that has `entry` to make.
fn settings(scratch: &Path, entry: &MenuEntry) -> Harness<'static, App> {
    common::save_settings(scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), scratch).with_menu_entry(entry.clone());
    let mut harness = harness(services, WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    // The part about the menu stands among all settings.
    click(&mut harness, Role::Button, "Show all settings");
    harness
}

#[test]
fn the_entry_and_its_symbol_come_and_go_together() {
    let scratch = scratch_folder("menu-files");
    let entry = entry_for(&scratch, "Meine Programme (jörg)");
    assert_eq!(entry.state(), MenuState::Missing);
    entry.remove().expect("nothing there is nothing wrong");

    entry.make().unwrap();
    assert_eq!(files(&entry), ["easylabs-gui.desktop", "easylabs-gui.png"]);
    assert_eq!(entry.state(), MenuState::Here);
    let symbol = fs::read(entry.symbol()).unwrap();
    assert!(symbol.starts_with(b"\x89PNG"));

    // The same EasyLabs unpacked elsewhere sees that the entry is not its own, and takes it.
    let other = entry_for(&scratch, "elsewhere");
    assert_eq!(other.state(), MenuState::Elsewhere);
    other.make().unwrap();
    assert_eq!(other.state(), MenuState::Here);
    assert_eq!(entry.state(), MenuState::Elsewhere);

    // Files of other programs beside it stay.
    let foreign = entry.file().with_file_name("other.desktop");
    fs::write(&foreign, "[Desktop Entry]\n").unwrap();
    entry.remove().unwrap();
    assert_eq!(files(&entry), ["other.desktop"]);
    assert_eq!(entry.state(), MenuState::Missing);
}

#[test]
fn a_menu_that_cannot_be_written_says_so_with_its_code() {
    let scratch = scratch_folder("menu-refused");
    fs::write(scratch.join("data"), "a file where the folder should be").unwrap();
    let entry = entry_for(&scratch, "here");
    let error = entry.make().unwrap_err();
    assert_eq!(error.code(), "EL-GUI-019");
}

#[test]
fn the_first_start_makes_the_entry_unless_the_tick_is_taken_away() {
    for wanted in [true, false] {
        let scratch = scratch_folder(&format!("menu-first-start-{wanted}"));
        let entry = entry_for(&scratch, "here");
        let services = services(fake_core(Duration::ZERO), &scratch).with_menu_entry(entry.clone());
        let mut harness = harness(services, WIDE);
        let tick = harness.get_by_role_and_label(Role::CheckBox, OFFER);
        assert_eq!(tick.accesskit_node().toggled(), Some(Toggled::True));
        if !wanted {
            click(&mut harness, Role::CheckBox, OFFER);
        }
        assert!(
            files(&entry).is_empty(),
            "nothing is written before the start"
        );
        click(&mut harness, Role::Button, "Start EasyLabs");
        if wanted {
            wait_for(&mut harness, "EasyLabs is in the menu now.");
            assert_eq!(entry.state(), MenuState::Here);
        } else {
            assert!(files(&entry).is_empty(), "{:?}", files(&entry));
        }
    }
}

#[test]
fn a_first_start_that_cannot_write_the_entry_says_why() {
    let scratch = scratch_folder("menu-first-start-refused");
    fs::write(scratch.join("data"), "a file where the folder should be").unwrap();
    let entry = entry_for(&scratch, "here");
    let services = services(fake_core(Duration::ZERO), &scratch).with_menu_entry(entry);
    let mut harness = harness(services, WIDE);
    click(&mut harness, Role::Button, "Start EasyLabs");
    wait_for(&mut harness, "EL-GUI-019");
    let notices = harness.state().notices();
    assert!(
        notices.iter().any(|notice| notice.contains("EL-GUI-019")),
        "{notices:?}"
    );
}

#[test]
fn the_settings_make_the_entry_and_take_it_away() {
    let scratch = scratch_folder("menu-settings");
    let entry = entry_for(&scratch, "here");
    let mut harness = settings(&scratch, &entry);
    wait_for(&mut harness, "EasyLabs is not in the menu.");
    click(&mut harness, Role::Button, "Add to the menu");
    wait_for(&mut harness, "EasyLabs is in the menu.");
    assert_eq!(entry.state(), MenuState::Here);
    click(&mut harness, Role::Button, "Remove from the menu");
    wait_for(&mut harness, "EasyLabs is not in the menu.");
    assert!(files(&entry).is_empty(), "{:?}", files(&entry));
}

#[test]
fn an_entry_of_another_folder_can_start_this_one_instead() {
    let scratch = scratch_folder("menu-elsewhere");
    entry_for(&scratch, "an older one").make().unwrap();
    let entry = entry_for(&scratch, "here");
    let mut harness = settings(&scratch, &entry);
    wait_for(&mut harness, "belongs to EasyLabs in another folder");
    click(&mut harness, Role::Button, "Have it start this EasyLabs");
    wait_for(&mut harness, "EasyLabs is in the menu.");
    assert_eq!(entry.state(), MenuState::Here);
}

#[test]
fn where_there_is_no_menu_nothing_speaks_of_one() {
    let scratch = scratch_folder("menu-none");
    let first = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert!(first.query_by_label(OFFER).is_none());

    common::save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, Role::Button, "Show all settings");
    assert!(harness.query_by_label("Menu of the system").is_none());
}
