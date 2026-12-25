//! Dragging a text file onto the window: what it says while the file hovers, and what
//! dropping it does on the area Data, from another area, without a project and with a dialog
//! on screen.

mod common;
mod data_support;

use common::{CTRL, WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use data_support::{
    TestSource, Window, data_window, english, idle, rest, shown, shown_containing, text_file,
};
use easylabs_egui_kit::testing::assert_idle;
use easylabs_gui::{App, Areas, DataArea};
use easylabs_workbench::Area;
use egui::{DroppedFile, DroppedFileHandle, HoveredFile, Key};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A file as the system hands it over.
#[derive(Debug)]
struct Dropped(PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// Lets go of `files` over the window and waits for what follows.
fn drop_files(harness: &mut Harness<'_, App>, files: &[&Path]) {
    harness.input_mut().dropped_files = files
        .iter()
        .map(|file| -> DroppedFileHandle { Arc::new(Dropped(file.to_path_buf())) })
        .collect();
    rest(harness);
    idle(harness);
}

#[test]
fn a_dropped_text_file_is_added_once() {
    let scratch = scratch_folder("drop-text");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    drop_files(&mut harness, &[&file]);
    assert_eq!(source.names(), vec!["notes".to_owned()]);
    assert_eq!(source.imports.load(Ordering::SeqCst), 1);
    assert!(shown(&harness, "first line"));
}

#[test]
fn another_kind_of_file_or_two_files_change_nothing_and_say_why() {
    let scratch = scratch_folder("drop-wrong");
    english(&scratch, |_| {});
    let picture = text_file(&scratch, "cat.png", &["not a picture"]);
    let first = text_file(&scratch, "one.txt", &["one"]);
    let second = text_file(&scratch, "two.txt", &["two"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    drop_files(&mut harness, &[&picture]);
    assert!(shown_containing(
        &harness,
        "Only text files (.txt or .jsonl) work here."
    ));
    drop_files(&mut harness, &[&first, &second]);
    assert!(shown_containing(&harness, "One file at a time, please."));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
}

#[test]
fn from_another_area_the_dropped_text_goes_on_to_train() {
    let scratch = scratch_folder("drop-elsewhere");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    harness.key_press_modifiers(CTRL, Key::Num2);
    rest(&mut harness);
    idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Design);
    drop_files(&mut harness, &[&file]);
    assert_eq!(source.names(), vec!["notes".to_owned()]);
    assert_eq!(harness.state().state().area, Area::Train);
}

#[test]
fn without_a_project_nothing_is_added_and_the_window_says_why() {
    let scratch = scratch_folder("drop-no-project");
    save_settings(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let data = DataArea::with_source(source.clone());
    let areas = Areas::standard().with(Box::new(data));
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = harness_with(services, areas, WIDE);
    harness.key_press_modifiers(CTRL, Key::Num3);
    rest(&mut harness);
    drop_files(&mut harness, &[&file]);
    assert!(shown_containing(&harness, "Open a project first."));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
}

#[test]
fn with_a_dialog_on_screen_nothing_happens() {
    let scratch = scratch_folder("drop-dialog");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    harness.key_press_modifiers(CTRL, Key::K);
    rest(&mut harness);
    drop_files(&mut harness, &[&file]);
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
}

/// The settings lie over the areas, and a file is not taken in behind them. Whoever drops one is
/// told what to do, and it helps. A file that is of no use anyway is told apart at once.
#[test]
fn with_the_settings_open_the_window_says_what_to_do_first() {
    let scratch = scratch_folder("drop-settings");
    english(&scratch, |_| {});
    let picture = text_file(&scratch, "cat.png", &["not a picture"]);
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    harness.key_press_modifiers(CTRL, Key::Comma);
    rest(&mut harness);
    idle(&mut harness);
    assert!(!harness.state().state().dialogs.is_empty());

    drop_files(&mut harness, &[&picture]);
    assert!(shown_containing(
        &harness,
        "Only text files (.txt or .jsonl) work here."
    ));
    drop_files(&mut harness, &[&file]);
    assert!(shown_containing(
        &harness,
        "Close the window in front first."
    ));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);

    harness.key_press(Key::Escape);
    rest(&mut harness);
    idle(&mut harness);
    assert!(harness.state().state().dialogs.is_empty());
    drop_files(&mut harness, &[&file]);
    assert_eq!(source.names(), vec!["notes".to_owned()]);
}

#[test]
fn while_a_file_hovers_the_window_says_what_letting_go_does() {
    let scratch = scratch_folder("drop-hover");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line"]);
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    harness.input_mut().hovered_files = vec![HoveredFile {
        path: Some(file),
        ..HoveredFile::default()
    }];
    rest(&mut harness);
    assert!(shown(&harness, "Drop to add “notes.txt”"));
    harness.input_mut().hovered_files.clear();
    rest(&mut harness);
    assert!(!shown(&harness, "Drop to add “notes.txt”"));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
    assert_idle(&mut harness);
}
