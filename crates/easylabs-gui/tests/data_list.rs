//! The area Data, its list and its details: the honest note while the core cannot work with
//! datasets, the empty state, the datasets with the state of their parts, choosing one by
//! pointer and by keyboard, a failed reading and reading again, names from outside with
//! their hidden characters, and the gateway of a core as source.

mod common;
mod data_support;

use common::{PATIENCE, scratch_folder};
use data_support::{
    TestSource, Window, all_labels, cancel_in_pane, click, data_window, data_window_busy, dataset,
    description_of, details_show, enabled, english, idle, keys, pointer, press_button, press_fold,
    press_space, rest, shown, shown_containing, tab_to, tiny_template, until,
};
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::testing::assert_idle;
use easylabs_gui::CoreDatasets;
use easylabs_workbench::{Area, CoreMethod, SplitIntegrity};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A file with other content, as the core says it.
fn changed() -> SplitIntegrity {
    SplitIntegrity::Changed {
        expected: format!("sha256 {}", "ab".repeat(32)),
        found: format!("sha256 {}", "cd".repeat(32)),
    }
}

fn two_datasets() -> Arc<TestSource> {
    let source = TestSource::new(vec![
        dataset(
            "stories",
            &[
                ("train", SplitIntegrity::Verified),
                ("validation", SplitIntegrity::Verified),
            ],
        ),
        dataset(
            "recipes",
            &[
                ("train", changed()),
                ("validation", SplitIntegrity::Missing),
                ("extra", SplitIntegrity::NotChecked),
            ],
        ),
    ]);
    source.entries("stories", "train", &["Once upon a time.", "The end."]);
    source.entries("recipes", "train", &["Mix flour and water."]);
    source
}

#[test]
fn without_a_source_both_panes_say_datasets_come_with_the_core() {
    let scratch = scratch_folder("data-unavailable");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::as_shipped());
    assert_eq!(harness.state().state().area, Area::Data);
    let notes = harness
        .root()
        .query_all_by_label("Datasets come with the computing core")
        .count();
    assert!(
        notes >= 2,
        "one note in each pane: {:?}",
        all_labels(&harness)
    );
    assert!(!shown_containing(&harness, "not built yet"));
    assert!(!shown(&harness, "Add a text file…"));
    // The action of the palette is answered honestly, not with "not built".
    keys(&mut harness, Modifiers::CTRL, Key::K);
    harness.get_by_role(Role::TextInput).type_text("Import");
    rest(&mut harness);
    keys(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(!shown_containing(&harness, "not built"));
    assert_idle(&mut harness);
}

#[test]
fn an_empty_project_offers_to_add_a_file_and_rests() {
    let scratch = scratch_folder("data-empty");
    english(&scratch, |_| {});
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    assert!(shown(&harness, "What should your model learn from?"));
    assert!(shown(&harness, "Add a text file…"));
    assert!(shown(&harness, "Your text appears here"));
    assert_eq!(source.calls(), vec!["datasets".to_owned()]);
    assert_idle(&mut harness);
}

#[test]
fn the_datasets_are_listed_with_their_parts_and_state() {
    let scratch = scratch_folder("data-listed");
    english(&scratch, |_| {});
    let harness = data_window(&scratch, Window::on(two_datasets()));
    assert!(
        shown(&harness, "Choose a dataset"),
        "it is the person who chooses"
    );
    assert_eq!(description_of(&harness, "stories"), "2 parts · Verified");
    assert_eq!(description_of(&harness, "recipes"), "3 parts · Missing");
    // Only what is wrong with the files is marked.
    assert!(shown(&harness, "Missing"), "{:?}", all_labels(&harness));
    assert!(!shown(&harness, "Verified"));
    assert!(shown(&harness, "2 datasets"), "{:?}", all_labels(&harness));
}

/// With a single dataset there is nothing to choose: its details are there at once, and are read
/// once. In a narrow window the list stays in front, and the keyboard stays where it was.
#[test]
fn the_only_dataset_opens_by_itself() {
    let scratch = scratch_folder("data-only-one");
    english(&scratch, |_| {});
    let source = TestSource::new(vec![dataset(
        "stories",
        &[("train", SplitIntegrity::Verified)],
    )]);
    source.entries("stories", "train", &["Once upon a time."]);
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    assert!(
        shown(&harness, "Once upon a time."),
        "{:?}",
        all_labels(&harness)
    );
    assert!(enabled(&harness, "Train with this"));
    let row = harness.get_by_role_and_label(Role::Button, "stories");
    assert!(!row.is_focused());
    assert_idle(&mut harness);
    // Choosing it all the same reads nothing a second time.
    pointer(&mut harness, Role::Button, "stories");
    let read = vec!["datasets".to_owned(), "preview stories/train 20".to_owned()];
    assert_eq!(source.calls(), read);

    let scratch = scratch_folder("data-only-one-narrow");
    english(&scratch, |_| {});
    let window = Window {
        size: vec2(640.0, 700.0),
        ..Window::on(source)
    };
    let mut harness = data_window(&scratch, window);
    assert!(
        enabled(&harness, "Add a text file…"),
        "the list is in front"
    );
    assert!(!shown(&harness, "Once upon a time."));
    press_button(&mut harness, "stories");
    assert!(shown(&harness, "Once upon a time."));
}

/// The one that is left after another was removed is the only one, too.
#[test]
fn what_is_left_as_the_only_dataset_opens_as_well() {
    let scratch = scratch_folder("data-only-one-left");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::on(two_datasets()));
    press_button(&mut harness, "recipes");
    press_button(&mut harness, "Remove dataset…");
    press_button(&mut harness, "Remove the dataset");
    assert!(
        shown(&harness, "Once upon a time."),
        "{:?}",
        all_labels(&harness)
    );
    let add = harness.get_by_role_and_label(Role::Button, "Add a text file…");
    assert!(add.is_focused(), "the keyboard is where the removal led to");
}

#[test]
fn a_dataset_chosen_by_pointer_shows_its_parts_and_a_warning() {
    let scratch = scratch_folder("data-pointer");
    english(&scratch, |_| {});
    let source = two_datasets();
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    pointer(&mut harness, Role::Button, "recipes");
    for column in ["Part", "File", "Size", "Checksum", "State"] {
        assert!(shown(&harness, column), "column {column}");
    }
    for state in ["Changed", "Missing", "Not checked yet"] {
        assert!(shown(&harness, state), "state {state}");
    }
    assert!(shown(&harness, "data/recipes/train.txt"));
    assert!(shown(&harness, "2.0 KB"));
    assert!(
        shown(&harness, "abababababab…"),
        "short checksum in the simple view"
    );
    assert!(shown(&harness, "A part of this dataset is not as it was"));
    assert!(shown(&harness, "Mix flour and water."));
    assert!(
        source
            .calls()
            .contains(&"preview recipes/train 20".to_owned())
    );
    assert_idle(&mut harness);
}

/// A part that is not checked yet has the button for that beside its state. What was read stays
/// in view meanwhile, and the window says what came of it.
#[test]
fn a_part_not_checked_yet_is_checked_with_the_button_beside_it() {
    const CHECK: &str = "Check now: For learning";
    let stories = |state| vec![dataset("stories", &[("train", state)])];
    for (test, state, now, said) in [
        (
            "data-check-good",
            SplitIntegrity::Verified,
            "Verified",
            "“stories” is checked: every file is as it was added.",
        ),
        (
            "data-check-changed",
            changed(),
            "Changed",
            "“stories” is checked: a file was changed or is gone.",
        ),
        (
            "data-check-not-possible",
            SplitIntegrity::NotChecked,
            "Not checked yet",
            "“stories” could not be checked completely: a file cannot be read, or something in \
             it does not belong there.",
        ),
    ] {
        let scratch = scratch_folder(test);
        english(&scratch, |_| {});
        let source = TestSource::new(stories(SplitIntegrity::NotChecked));
        source.entries("stories", "train", &["Once upon a time."]);
        let mut harness = data_window(&scratch, Window::on(source.clone()));
        press_button(&mut harness, "stories");
        press_fold(&mut harness, "Files and checksums");
        assert!(shown(&harness, "Not checked yet"));

        source.holds(stories(state));
        source.hold_listing.store(true, Ordering::SeqCst);
        tab_to(&mut harness, Role::Button, CHECK);
        harness.key_press(Key::Enter);
        until(&mut harness, "the files are being checked", |harness| {
            shown(harness, "Checking…")
        });
        assert!(!enabled(&harness, "Checking…"));
        assert!(shown(&harness, "Once upon a time."), "it stays in view");
        source.hold_listing.store(false, Ordering::SeqCst);
        idle(&mut harness);
        assert!(shown(&harness, now), "{now}: {:?}", all_labels(&harness));
        assert_eq!(a11y::announcement(&harness.ctx).as_deref(), Some(said));
        // The button may be gone: the keyboard goes on at the dataset.
        let row = harness.get_by_role_and_label(Role::Button, "stories");
        assert!(row.is_focused());
        assert_idle(&mut harness);
    }
}

/// A check of small files is over before the window draws again: the button for it still has the
/// keyboard then, and is gone. The keyboard goes on at the dataset all the same.
#[test]
fn the_keyboard_goes_on_at_the_dataset_after_a_check_that_took_no_time() {
    let stories = |state| vec![dataset("stories", &[("train", state)])];
    let scratch = scratch_folder("data-check-quick");
    english(&scratch, |_| {});
    let source = TestSource::new(stories(SplitIntegrity::NotChecked));
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    press_button(&mut harness, "stories");
    press_fold(&mut harness, "Files and checksums");
    source.holds(stories(SplitIntegrity::Verified));
    tab_to(&mut harness, Role::Button, "Check now: For learning");
    let enter = |pressed| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // One frame begins the check, and the next one comes after its end.
    harness.input_mut().events.push(enter(true));
    harness.step();
    let started = Instant::now();
    while harness.state().is_busy() {
        assert!(started.elapsed() < PATIENCE, "the check ends");
        std::thread::sleep(Duration::from_millis(2));
    }
    harness.input_mut().events.push(enter(false));
    idle(&mut harness);
    assert!(shown(&harness, "Verified"), "{:?}", all_labels(&harness));
    let row = harness.get_by_role_and_label(Role::Button, "stories");
    assert!(row.is_focused());
}

/// Stopped, the check changes nothing, and it can be asked for again.
#[test]
fn a_check_that_is_stopped_leaves_everything_as_it_was() {
    let scratch = scratch_folder("data-check-stopped");
    english(&scratch, |_| {});
    let part = ("train", SplitIntegrity::NotChecked);
    let source = TestSource::new(vec![dataset("stories", &[part])]);
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    press_button(&mut harness, "stories");
    press_fold(&mut harness, "Files and checksums");
    source.hold_listing.store(true, Ordering::SeqCst);
    let check = "Check now: For learning";
    tab_to(&mut harness, Role::Button, check);
    harness.key_press(Key::Enter);
    let stop = |harness: &egui_kittest::Harness<'_, easylabs_gui::App>| {
        let bar = harness.get_by_role_and_label(Role::Region, "Status bar");
        let stop = bar.query_by_role_and_label(Role::Button, "Cancel");
        if let Some(stop) = &stop {
            stop.click();
        }
        stop.is_some()
    };
    until(&mut harness, "the status bar can stop the check", stop);
    idle(&mut harness);
    assert!(shown(&harness, "Not checked yet"));
    assert!(enabled(&harness, check));
}

/// The core compares the size of a file before it reads it for its checksum: the details name
/// what was compared, and a size is not called a checksum.
#[test]
fn the_details_of_a_changed_part_name_what_differs() {
    let resized = SplitIntegrity::Changed {
        expected: "123 bytes".to_owned(),
        found: "120 bytes".to_owned(),
    };
    let checksums = format!(
        "train: expected sha256 {}, found sha256 {}",
        "ab".repeat(32),
        "cd".repeat(32)
    );
    let sizes = "train: expected 123 bytes, found 120 bytes".to_owned();
    for (test, state, said) in [
        ("data-details-checksum", changed(), checksums),
        ("data-details-size", resized, sizes),
    ] {
        let scratch = scratch_folder(test);
        english(&scratch, |_| {});
        let source = TestSource::new(vec![dataset("recipes", &[("train", state)])]);
        let mut harness = data_window(&scratch, Window::on(source));
        pointer(&mut harness, Role::Button, "recipes");
        assert!(
            details_show(&mut harness, &said),
            "not shown: {said}\n{:#?}",
            all_labels(&harness)
        );
    }
}

#[test]
fn a_dataset_is_chosen_with_the_keyboard_alone() {
    let scratch = scratch_folder("data-keyboard");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::on(two_datasets()));
    press_button(&mut harness, "stories");
    assert!(shown(&harness, "Once upon a time."));
    assert!(shown(&harness, "Format: Text, one entry per line"));
    press_space(&mut harness, "recipes");
    assert!(shown(&harness, "Mix flour and water."));
    assert!(!shown(&harness, "Once upon a time."));
}

#[test]
fn a_failed_reading_shows_its_code_and_reads_again() {
    let scratch = scratch_folder("data-failed");
    english(&scratch, |_| {});
    let source = two_datasets();
    source.fail_listing.store(true, Ordering::SeqCst);
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    assert!(shown(&harness, "The datasets could not be read"));
    assert!(
        details_show(&mut harness, "EL-DATA-011"),
        "{:?}",
        all_labels(&harness)
    );
    source.fail_listing.store(false, Ordering::SeqCst);
    click(&mut harness, "Read again");
    assert!(shown(&harness, "stories"));
    assert_eq!(source.calls().len(), 2);
}

#[test]
fn reading_can_be_cancelled_and_started_again() {
    let scratch = scratch_folder("data-cancel-list");
    english(&scratch, |_| {});
    let source = two_datasets();
    source.hold_listing.store(true, Ordering::SeqCst);
    let mut harness = data_window_busy(&scratch, Window::on(source.clone()));
    until(&mut harness, "the reading shows", |harness| {
        shown(harness, "Reading the datasets of the project…")
    });
    cancel_in_pane(&mut harness);
    assert!(shown(&harness, "Reading was stopped"));
    assert!(!shown(&harness, "stories"));
    assert_idle(&mut harness);
    source.hold_listing.store(false, Ordering::SeqCst);
    click(&mut harness, "Read again");
    assert!(shown(&harness, "stories"));
}

#[test]
fn names_from_outside_show_their_hidden_characters() {
    let scratch = scratch_folder("data-hidden");
    english(&scratch, |_| {});
    let tricky = "invoice\u{202e}txt.exe";
    let mut made = dataset(tricky, &[("train", SplitIntegrity::Verified)]);
    made.manifest.splits[0].file = "../../outside/secret.txt".to_owned();
    let source = TestSource::new(vec![made]);
    source.entries(tricky, "train", &["plain"]);
    let mut harness = data_window(&scratch, Window::on(source));
    assert!(shown(&harness, "invoice[U+202E]txt.exe"));
    assert!(!shown_containing(&harness, "\u{202e}"));
    pointer(&mut harness, Role::Button, "invoice[U+202E]txt.exe");
    assert!(shown(&harness, "Outside the project, not read: secret.txt"));
    assert!(!shown_containing(&harness, "../../outside"));
}

#[test]
fn the_gateway_of_a_core_is_a_source() {
    let scratch = scratch_folder("data-gateway");
    english(&scratch, |_| {});
    let core = Arc::new(
        tiny_template()
            .dataset_preview("poems", "train", vec!["Roses are red.".to_owned()])
            .build(),
    );
    let source = Arc::new(CoreDatasets::new(core.clone()));
    let window = Window {
        core: Some(core.clone()),
        ..Window::on(source)
    };
    let mut harness = data_window(&scratch, window);
    pointer(&mut harness, Role::Button, "poems");
    assert!(shown(&harness, "Roses are red."));
    assert!(shown(&harness, "1 of 1 entry"));
    assert_eq!(core.calls(CoreMethod::Datasets), 1);
    assert_eq!(core.calls(CoreMethod::PreviewDataset), 1);
    idle(&mut harness);
}

#[test]
fn the_empty_list_leads_to_ready_made_stories_and_adds_nothing() {
    let scratch = scratch_folder("data-ready-made");
    english(&scratch, |_| {});
    let source = TestSource::new(Vec::new());
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    pointer(&mut harness, Role::Button, "Look at ready-made stories…");
    assert_eq!(harness.state().state().area, Area::Library);
    assert_eq!(source.calls(), vec!["datasets".to_owned()]);
}
