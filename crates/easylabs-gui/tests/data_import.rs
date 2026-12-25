//! Adding a file as a dataset: by pointer and by keyboard, with progress while the window
//! keeps drawing, cancelled without a trace, refused before the core sees it (a folder, a
//! file too large), a dialog left without a choice, and a failure of the core with its code.
//! What the form of the chosen file holds back for checking is in `data_hold_out.rs`. The form is
//! there for experts; in the simple arrangement a chosen file is taken in at once.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TAKE, TestSource, Window, add_file, all_labels, cancel_in_pane, click, data_window,
    data_window_busy, dataset, details_show, english, idle, import_command, press_button, rest,
    shown, shown_containing, text_file, tiny_template, until,
};
use easylabs_egui_kit::testing::assert_idle;
use easylabs_gui::DataViewLimits;
use easylabs_workbench::{AppSettings, Arrangement, SplitIntegrity};
use egui::accesskit::Role;
use egui::{ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A fake core that knows the command that adds a file, so that the window can show its line.
fn core_with_import() -> Arc<easylabs_workbench::FakeCore> {
    Arc::new(tiny_template().command(import_command()).build())
}

/// The arrangement in which the form says first what is done with a chosen file.
fn expert(settings: &mut AppSettings) {
    settings.workspace.arrangement = Arrangement::Expert;
}

#[test]
fn a_file_is_added_by_pointer_and_chosen() {
    let scratch = scratch_folder("import-pointer");
    english(&scratch, expert);
    let file = text_file(&scratch, "notes.txt", &["first line", "second line"]);
    let source = TestSource::new(Vec::new());
    let window = Window {
        file: Some(file.clone()),
        core: Some(core_with_import()),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    assert!(shown(&harness, "Add “notes.txt”"));
    assert!(source.names().is_empty(), "nothing is added unasked");
    click(&mut harness, TAKE);
    assert_eq!(source.names(), vec!["notes".to_owned()]);
    assert!(shown(&harness, "first line"), "{:?}", all_labels(&harness));
    assert!(shown(&harness, "2 of 2 entries"));
    assert!(shown_containing(&harness, "“notes” was added."));
    let line = harness.state().command_line().unwrap_or_default();
    assert!(line.starts_with("easylabs data-import"), "{line}");
    assert!(line.contains("notes.txt"), "{line}");
    // Nothing was written next to the file that was chosen.
    let beside: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(beside.len(), 1);
    assert_idle(&mut harness);
}

#[test]
fn a_file_is_added_with_the_keyboard_alone() {
    let scratch = scratch_folder("import-keyboard");
    english(&scratch, expert);
    let file = text_file(&scratch, "poems.txt", &["Roses are red."]);
    let source = TestSource::new(vec![dataset(
        "stories",
        &[("train", SplitIntegrity::Verified)],
    )]);
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    press_button(&mut harness, "Add a text file…");
    // The button that adds the chosen file has the keyboard focus already.
    let take = harness.get_by_role_and_label(Role::Button, TAKE);
    assert!(take.is_focused());
    harness.key_press(egui::Key::Enter);
    rest(&mut harness);
    idle(&mut harness);
    assert_eq!(
        source.names(),
        vec!["stories".to_owned(), "poems".to_owned()]
    );
    assert!(shown(&harness, "Roses are red."));
}

#[test]
fn the_import_shows_progress_keeps_drawing_and_can_be_cancelled() {
    let scratch = scratch_folder("import-cancel");
    english(&scratch, expert);
    let file = text_file(&scratch, "big.txt", &["line"]);
    let source = TestSource::new(Vec::new());
    source.hold_import.store(true, Ordering::SeqCst);
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    harness.get_by_role_and_label(Role::Button, TAKE).click();
    until(&mut harness, "the import shows its progress", |harness| {
        shown(harness, "Adding the file…")
    });
    // While the source holds the import, frames go on and none waits for it.
    let mut slowest = Duration::ZERO;
    for _ in 0..10 {
        let started = Instant::now();
        harness.step();
        slowest = slowest.max(started.elapsed());
    }
    assert!(slowest < Duration::from_secs(1), "a frame took {slowest:?}");
    assert_eq!(source.imports.load(Ordering::SeqCst), 1);
    cancel_in_pane(&mut harness);
    assert!(source.names().is_empty());
    assert!(shown(&harness, "What should your model learn from?"));
    assert!(shown_containing(
        &harness,
        "Adding the file was cancelled. Nothing was changed."
    ));
    assert!(!shown(&harness, "The file could not be added"));
    // The file stays chosen, so that it can be added after all.
    source.hold_import.store(false, Ordering::SeqCst);
    click(&mut harness, TAKE);
    assert_eq!(source.names(), vec!["big".to_owned()]);
}

#[test]
fn closing_waits_until_the_file_is_taken_in() {
    let scratch = scratch_folder("import-close");
    english(&scratch, expert);
    let file = text_file(&scratch, "big.txt", &["line"]);
    let source = TestSource::new(Vec::new());
    source.hold_import.store(true, Ordering::SeqCst);
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    harness.get_by_role_and_label(Role::Button, TAKE).click();
    until(&mut harness, "the source takes the file in", |_| {
        source.imports.load(Ordering::SeqCst) == 1
    });
    let commands = |harness: &egui_kittest::Harness<'_, easylabs_gui::App>| {
        let output = harness.output().viewport_output.get(&ViewportId::ROOT);
        output.map_or_else(Vec::new, |viewport| viewport.commands.clone())
    };
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    assert!(
        commands(&harness).contains(&ViewportCommand::CancelClose),
        "the window stays open while the file is written into the project"
    );
    source.hold_import.store(false, Ordering::SeqCst);
    until(
        &mut harness,
        "the window closes once the file is in",
        |harness| commands(harness).contains(&ViewportCommand::Close),
    );
    assert_eq!(source.names().len(), 1);
}

#[test]
fn a_folder_is_refused_before_the_core_sees_it() {
    let scratch = scratch_folder("import-folder");
    english(&scratch, |_| {});
    let source = TestSource::new(Vec::new());
    let window = Window {
        file: Some(scratch.clone()),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    assert!(shown(&harness, "The file could not be added"));
    assert!(
        details_show(&mut harness, "EL-GUI-101"),
        "{:?}",
        all_labels(&harness)
    );
    assert!(shown(&harness, "The path you chose is not a file."));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
    click(&mut harness, "Close");
    assert!(!shown(&harness, "The file could not be added"));
}

#[test]
fn a_file_too_large_is_refused_before_it_is_read() {
    let scratch = scratch_folder("import-large");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "huge.txt", &[&"x".repeat(2 * 1024 * 1024)]);
    let source = TestSource::new(Vec::new());
    let window = Window {
        file: Some(file),
        limits: DataViewLimits {
            max_import_bytes: 1024 * 1024,
            ..DataViewLimits::default()
        },
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    assert!(details_show(&mut harness, "EL-GUI-102"));
    assert!(shown(
        &harness,
        "The file is larger than EasyLabs takes in."
    ));
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
}

#[test]
fn a_dialog_without_a_choice_changes_nothing() {
    let scratch = scratch_folder("import-none");
    english(&scratch, |_| {});
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    click(&mut harness, "Add a text file…");
    assert_eq!(source.imports.load(Ordering::SeqCst), 0);
    assert!(!shown(&harness, "The file could not be added"));
    assert!(shown(&harness, "What should your model learn from?"));
}

#[test]
fn a_failure_of_the_core_is_explained_with_its_code() {
    let scratch = scratch_folder("import-failed");
    english(&scratch, expert);
    let file = text_file(&scratch, "bom.txt", &["\u{feff}text"]);
    let source = TestSource::new(Vec::new());
    source.fail_import.store(true, Ordering::SeqCst);
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    add_file(&mut harness);
    assert!(shown(&harness, "The file could not be added"));
    assert!(details_show(&mut harness, "EL-DATA-102"));
    source.fail_import.store(false, Ordering::SeqCst);
    click(&mut harness, "Choose another file");
    assert!(!shown(&harness, "The file could not be added"));
    click(&mut harness, TAKE);
    assert_eq!(source.names(), vec!["bom".to_owned()]);
    assert!(!shown(&harness, "The file could not be added"));
}

#[test]
fn the_action_of_the_palette_adds_a_file() {
    let scratch = scratch_folder("import-palette");
    english(&scratch, expert);
    let file = text_file(&scratch, "palette.txt", &["from the palette"]);
    let source = TestSource::new(Vec::new());
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window_busy(&scratch, window);
    idle(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::K);
    rest(&mut harness);
    harness.get_by_role(Role::TextInput).type_text("Import");
    rest(&mut harness);
    harness.key_press(egui::Key::Enter);
    rest(&mut harness);
    idle(&mut harness);
    click(&mut harness, TAKE);
    assert_eq!(source.names(), vec!["palette".to_owned()]);
}

#[test]
fn what_was_just_added_is_taken_back_without_a_question() {
    let scratch = scratch_folder("import-undo");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "notes.txt", &["first line", "second line"]);
    let source = TestSource::new(Vec::new());
    let window = Window {
        file: Some(file.clone()),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    click(&mut harness, "Add a text file…");
    assert_eq!(
        source.names(),
        vec!["notes".to_owned()],
        "no form in between"
    );
    assert!(!shown(&harness, TAKE));
    assert!(shown(&harness, "first line"), "{:?}", all_labels(&harness));
    click(&mut harness, "Undo adding “notes”");
    assert!(source.names().is_empty(), "{:?}", source.names());
    assert!(!shown(&harness, "Undo adding “notes”"));
    assert!(shown(&harness, "What should your model learn from?"));
    assert!(file.is_file(), "the file it came from stays");
    assert_idle(&mut harness);
}

#[test]
fn a_cancelled_import_leads_back_to_the_button_that_adds_a_file() {
    let scratch = scratch_folder("import-cancel-simple");
    english(&scratch, |_| {});
    let file = text_file(&scratch, "big.txt", &["line"]);
    let source = TestSource::new(Vec::new());
    source.hold_import.store(true, Ordering::SeqCst);
    let window = Window {
        file: Some(file),
        ..Window::on(source.clone())
    };
    let mut harness = data_window(&scratch, window);
    harness
        .get_by_role_and_label(Role::Button, "Add a text file…")
        .click();
    until(&mut harness, "the import shows its progress", |harness| {
        shown(harness, "Adding the file…")
    });
    cancel_in_pane(&mut harness);
    assert!(source.names().is_empty());
    assert!(shown_containing(&harness, "Adding the file was cancelled."));
    let add = harness.get_by_role_and_label(Role::Button, "Add a text file…");
    assert!(add.is_focused());
}
