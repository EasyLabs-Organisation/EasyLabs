//! The program asks for a folder or a file with the dialogs of the system where it has them.
//! The other tests answer such questions themselves, so none of them would notice if the
//! program went back to a field for the path.

mod common;

use easylabs_gui::{FileDialogs, SystemFileDialogs};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

#[test]
fn the_program_asks_with_the_dialogs_of_the_system() {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs");
    let program = fs::read_to_string(program).expect("the source of the program is read");
    assert!(program.contains("SystemFileDialogs::default()"));
    assert!(
        program.contains(".set_window(cc)"),
        "a dialog that belongs to no window can open behind it"
    );
}

/// On Windows and on a Mac nothing is drawn in the window for it. On Linux that depends on the
/// desktop, which the tests of the dialogs themselves look at; elsewhere the window shows the field.
#[test]
fn the_window_draws_the_question_only_where_the_system_does_not() {
    let drawn_in_the_window = SystemFileDialogs::default().prompts().is_some();
    let asks_the_system = cfg!(any(windows, target_os = "macos"));
    if !cfg!(target_os = "linux") {
        assert_eq!(drawn_in_the_window, !asks_the_system);
    }
}

/// Only with these does Linux show the dialogs of the desktop, in front of the window, and know
/// which entry of its menu the window belongs to.
#[test]
fn the_window_is_built_for_the_desktops_of_linux() {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| fs::read_to_string(crate_folder.join(file)).unwrap();
    let line = |text: &str, starts: &str, holds: &[&str]| {
        text.lines()
            .any(|line| line.starts_with(starts) && holds.iter().all(|part| line.contains(part)))
    };
    let workspace = read("../../Cargo.toml");
    assert!(line(&workspace, "eframe = ", &["\"wayland\""]));
    let own = read("Cargo.toml");
    assert!(line(&own, "rfd = ", &["\"wayland\"", "\"xdg-portal\""]));
    assert!(read("src/main.rs").contains(".with_app_id(PROGRAM_NAME)"));
}

/// Dialogs that stay on the screen until they are answered, as those of the system do: nobody
/// can withdraw them. The test gives the answers, one for each dialog.
struct StaysOpen {
    opened: Arc<AtomicUsize>,
    answers: Mutex<Receiver<PathBuf>>,
}

impl FileDialogs for StaysOpen {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        // When the test ends, no answer comes any more and the dialog gives up.
        self.answers.lock().unwrap().recv().ok()
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

/// A double click is one wish: its second click comes before the dialog is there and keeps the
/// clicks from the window. A second dialog would stand beside the first, and the folder chosen in
/// the first would count for nothing.
#[test]
fn a_project_that_is_asked_for_twice_is_chosen_in_one_dialog() {
    let scratch = common::scratch_folder("dialog-twice");
    common::save_settings(&scratch, |_| {});
    let core = common::fake_core(Duration::ZERO);
    common::create_project(&core, &scratch);
    let (answer, answers) = channel();
    let opened = Arc::new(AtomicUsize::new(0));
    let dialogs = StaysOpen {
        opened: Arc::clone(&opened),
        answers: Mutex::new(answers),
    };
    let services = common::services(core, &scratch).with_files(Arc::new(dialogs));
    let mut harness = common::harness(services, common::WIDE);

    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run_steps(2);
    let since = Instant::now();
    while opened.load(Ordering::SeqCst) == 0 {
        assert!(since.elapsed() < common::PATIENCE, "no dialog opened");
        std::thread::sleep(Duration::from_millis(1));
    }
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run_steps(2);

    answer.send(common::project_folder(&scratch)).unwrap();
    common::settle(&mut harness, "the project chosen opens", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

/// Dialogs the system refuses to show: no answer, and the count says why.
#[derive(Default)]
struct DoesNotOpen(AtomicU64);

impl FileDialogs for DoesNotOpen {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.0.fetch_add(1, Ordering::SeqCst);
        None
    }

    fn pick_file(&self, title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        self.pick_folder(title)
    }

    fn not_opened(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[test]
fn a_dialog_that_does_not_open_is_said_in_the_status_bar() {
    let scratch = common::scratch_folder("dialog-refused");
    common::save_settings(&scratch, |_| {});
    let core = common::fake_core(Duration::ZERO);
    let services = common::services(core, &scratch).with_files(Arc::new(DoesNotOpen::default()));
    let mut harness = common::harness(services, common::WIDE);
    let said = "The window for choosing did not open.";
    assert!(harness.query_by_label_contains(said).is_none());

    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run_steps(2);
    common::wait_until_idle(&mut harness);
    harness.run_steps(2);
    let bar = harness
        .get_by_role_and_label(Role::Region, "Status bar")
        .rect();
    // The status node for screen readers says it, too.
    let shown = harness
        .query_all_by_label_contains(said)
        .any(|node| node.rect().is_positive() && bar.contains_rect(node.rect()));
    assert!(shown, "the status bar says why nothing opened");
}
