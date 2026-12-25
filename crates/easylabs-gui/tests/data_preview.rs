//! The preview of the area Data and the split into words: entries shown as plain text with
//! hidden characters written out and long entries cut, another part chosen by keyboard, a
//! preview cancelled, and the words of the entries counted by pointer and by keyboard.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TestSource, Window, all_labels, cancel_in_pane, click, data_window, data_window_busy, dataset,
    english, pointer, press_button, press_fold, shown, shown_containing, until,
};
use easylabs_egui_kit::testing::assert_idle;
use easylabs_gui::DataViewLimits;
use easylabs_workbench::SplitIntegrity;
use egui::accesskit::Role;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn story_source() -> Arc<TestSource> {
    let source = TestSource::new(vec![dataset(
        "story",
        &[
            ("train", SplitIntegrity::Verified),
            ("validation", SplitIntegrity::Verified),
        ],
    )]);
    let long = "word ".repeat(100);
    source.entries(
        "story",
        "train",
        &[
            "The cat, the hat.",
            "a\u{202e}b and \u{1b}[31mred",
            &long,
            "Über 2 Katzen!",
        ],
    );
    source.entries("story", "validation", &["Checked apart."]);
    source
}

#[test]
fn entries_are_plain_text_with_hidden_characters_written_out_and_bounded() {
    let scratch = scratch_folder("preview-safe");
    english(&scratch, |_| {});
    let window = Window {
        limits: DataViewLimits {
            preview_items: 3,
            entry_chars: 40,
            ..DataViewLimits::default()
        },
        ..Window::on(story_source())
    };
    let mut harness = data_window(&scratch, window);
    pointer(&mut harness, Role::Button, "story");
    assert!(
        shown(&harness, "3 of 4 entries"),
        "{:?}",
        all_labels(&harness)
    );
    assert!(shown(&harness, "The cat, the hat."));
    assert!(shown(&harness, "a[U+202E]b and [U+001B][31mred"));
    assert!(!shown_containing(&harness, "\u{202e}"));
    assert!(!shown_containing(&harness, "\u{1b}"));
    assert!(shown(&harness, "… 460 more characters not shown"));
    assert!(!shown(&harness, "Über 2 Katzen!"));
    assert!(shown(
        &harness,
        "Entries are shown as plain text. Hidden characters appear as [U+…]."
    ));
    assert_idle(&mut harness);
}

#[test]
fn another_part_is_chosen_with_the_keyboard() {
    let scratch = scratch_folder("preview-part");
    english(&scratch, |_| {});
    let source = story_source();
    let mut harness = data_window(&scratch, Window::on(source.clone()));
    press_button(&mut harness, "story");
    assert!(shown(&harness, "The cat, the hat."));
    press_button(&mut harness, "Show the entries: For checking");
    assert!(shown(&harness, "Checked apart."));
    assert!(!shown(&harness, "The cat, the hat."));
    let calls = source.calls();
    assert!(
        calls.contains(&"preview story/validation 20".to_owned()),
        "{calls:?}"
    );
}

/// The entries are lines of the file; a model that trains on text reads across them.
#[test]
fn the_preview_does_not_claim_that_the_model_reads_entry_by_entry() {
    let scratch = scratch_folder("preview-pieces");
    english(&scratch, |_| {});
    let mut harness = data_window(&scratch, Window::on(story_source()));
    click(&mut harness, "story");
    assert!(shown_containing(&harness, "one per line of the file"));
    assert!(shown_containing(&harness, "pieces of a fixed length"));
}

#[test]
fn a_preview_can_be_cancelled_and_read_again() {
    let scratch = scratch_folder("preview-cancel");
    english(&scratch, |_| {});
    let source = story_source();
    source.hold_preview.store(true, Ordering::SeqCst);
    // The only dataset opens by itself, and its first entries are read.
    let mut harness = data_window_busy(&scratch, Window::on(source.clone()));
    until(&mut harness, "the preview loads", |harness| {
        shown(harness, "Reading the first entries…")
    });
    // The window keeps drawing while the source holds the preview.
    let started = std::time::Instant::now();
    for _ in 0..5 {
        harness.step();
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    cancel_in_pane(&mut harness);
    assert!(!shown(&harness, "The cat, the hat."));
    source.hold_preview.store(false, Ordering::SeqCst);
    click(&mut harness, "Show the first entries");
    assert!(shown(&harness, "The cat, the hat."));
}

#[test]
fn the_entries_are_split_into_words_by_pointer() {
    let scratch = scratch_folder("words-pointer");
    english(&scratch, |_| {});
    let source = TestSource::new(vec![dataset(
        "story",
        &[("train", SplitIntegrity::Verified)],
    )]);
    source.entries("story", "train", &["The cat, the hat.", "Über 2 Katzen!"]);
    let mut harness = data_window(&scratch, Window::on(source));
    pointer(&mut harness, Role::Button, "story");
    pointer(
        &mut harness,
        Role::DisclosureTriangle,
        "Most frequent words",
    );
    click(&mut harness, "Split into words");
    assert!(
        shown(&harness, "7 words, 6 different, in 2 entries"),
        "{:?}",
        all_labels(&harness)
    );
    assert!(shown(&harness, "the"));
    assert!(shown(&harness, "über"));
    assert_idle(&mut harness);
}

#[test]
fn the_entries_are_split_into_words_by_keyboard() {
    let scratch = scratch_folder("words-keyboard");
    english(&scratch, |_| {});
    let source = TestSource::new(vec![dataset(
        "story",
        &[("train", SplitIntegrity::Verified)],
    )]);
    source.entries("story", "train", &["one two two"]);
    let mut harness = data_window(&scratch, Window::on(source));
    press_button(&mut harness, "story");
    press_fold(&mut harness, "Most frequent words");
    press_button(&mut harness, "Split into words");
    assert!(shown(&harness, "3 words, 2 different, in 1 entry"));
    press_button(&mut harness, "Split again");
    assert!(shown(&harness, "3 words, 2 different, in 1 entry"));
}

#[test]
fn splitting_waits_for_entries() {
    let scratch = scratch_folder("words-empty");
    english(&scratch, |_| {});
    let source = TestSource::new(vec![dataset(
        "empty",
        &[("train", SplitIntegrity::Verified)],
    )]);
    let mut harness = data_window(&scratch, Window::on(source));
    pointer(&mut harness, Role::Button, "empty");
    assert!(shown(&harness, "This part has no entries"));
    pointer(
        &mut harness,
        Role::DisclosureTriangle,
        "Most frequent words",
    );
    assert!(!data_support::enabled(&harness, "Split into words"));
}
