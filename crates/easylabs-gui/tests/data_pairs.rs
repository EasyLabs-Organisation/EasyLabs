//! What the area Data says about a dataset of preference pairs: how many there are, how long
//! they are, which length wins, what that means for a training, and every state of reading
//! them. The core is the fake one.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TestSource, Window, cancel_in_pane, click, data_window_busy, dataset, details_show, english,
    idle, pointer, shown_containing, tiny_template, until,
};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_ir::{DatasetFormat, SCHEMA_VERSION};
use easylabs_workbench::{
    CoreFailure, CoreMethod, DatasetInfo, FakeCore, FakePreference, LengthSummary,
    PreferenceDescription, PreferenceInfo, SplitIntegrity,
};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;

const TITLE: &str = "Pairs of answers: preferred and rejected";
const READING: &str = "Reading the pairs…";
const AGAIN: &str = "Read the pairs again";

/// The dataset `answers` with the part `train` in the state `state`.
fn answers(format: DatasetFormat, state: SplitIntegrity) -> DatasetInfo {
    let mut made = dataset("answers", &[("train", state)]);
    made.manifest.format = format;
    made
}

fn lines() -> DatasetInfo {
    answers(DatasetFormat::JsonLines, SplitIntegrity::Verified)
}

/// The part `name` with `pairs` pairs: `longer` whose preferred answer is the longer one, and
/// `shorter` whose preferred answer is the shorter one.
fn part(name: &str, pairs: u64, longer: u64, shorter: u64) -> PreferenceDescription {
    let length = |min: u64, max: u64, mean: u64| LengthSummary {
        min,
        max,
        total: mean * pairs,
        buckets: Vec::new(),
    };
    PreferenceDescription {
        schema_version: SCHEMA_VERSION,
        dataset: "answers".to_owned(),
        split: name.to_owned(),
        pairs,
        distinct_prompts: pairs,
        duplicate_pairs: 0,
        prompt: length(4, 40, 12),
        chosen: length(2, 90, 30),
        rejected: length(1, 60, 20),
        chosen_longer: longer,
        rejected_longer: shorter,
        hints: Vec::new(),
    }
}

/// What the core says of `answers` with the parts `splits`.
fn described(splits: Vec<PreferenceDescription>) -> FakePreference {
    FakePreference {
        datasets: Some(vec![PreferenceInfo {
            dataset: "answers".to_owned(),
            splits,
        }]),
    }
}

/// A window on the area Data with `dataset` in the list, and its core.
fn opened(
    test: &str,
    language: Language,
    dataset: DatasetInfo,
    preference: FakePreference,
) -> (Harness<'static, App>, Arc<FakeCore>) {
    let (mut harness, core) = opened_busy(test, language, dataset, preference, |_| {});
    idle(&mut harness);
    (harness, core)
}

/// The same with the core changed by `change` before the window opens, without waiting for the
/// work it begins: the only dataset opens by itself, and its pairs are read.
fn opened_busy(
    test: &str,
    language: Language,
    dataset: DatasetInfo,
    preference: FakePreference,
    change: impl FnOnce(&FakeCore),
) -> (Harness<'static, App>, Arc<FakeCore>) {
    let scratch = scratch_folder(test);
    english(&scratch, |settings| settings.language = Some(language));
    let core = Arc::new(tiny_template().fake_preference(preference).build());
    change(&core);
    let window = Window {
        core: Some(Arc::clone(&core)),
        ..Window::on(TestSource::new(vec![dataset]))
    };
    (data_window_busy(&scratch, window), core)
}

#[track_caller]
fn expect(harness: &Harness<'_, App>, texts: &[&str]) {
    for text in texts {
        assert!(shown_containing(harness, text), "nothing shows “{text}”");
    }
}

#[test]
fn the_pairs_are_counted_and_what_they_mean_is_said() {
    let splits = vec![part("train", 200, 160, 30), part("validation", 20, 9, 9)];
    let (mut harness, _) = opened("pairs-ready", Language::En, lines(), described(splits));
    pointer(&mut harness, Role::Button, "answers");
    expect(
        &harness,
        &[
            TITLE,
            "For learning",
            "Pairs: 200",
            "Length of the preferred answers: 2 to 90 characters, 30 on average",
            "The preferred answer is the longer one: in 160 pairs (80%)",
            "For checking",
            "What this means for the training",
            "In 80% of the pairs the preferred answer is the longer one.",
            "The longest question and the longest answer have 130 characters together.",
            "Pairs for checking: 20.",
        ],
    );
    assert!(!shown_containing(&harness, "pairs are few"));
    assert_named(&harness);
}

#[test]
fn few_pairs_repeated_ones_and_a_missing_part_are_named() {
    let mut train = part("train", 12, 6, 5);
    train.duplicate_pairs = 2;
    let preference = described(vec![train]);
    let (mut harness, _) = opened("pairs-few", Language::En, lines(), preference);
    pointer(&mut harness, Role::Button, "answers");
    expect(
        &harness,
        &[
            "Sometimes the preferred answer is the longer one, sometimes not.",
            "12 pairs are few.",
            "Pairs that occur more than once: 2.",
            "You will not see how often the model picks the preferred answer before and after.",
            "You can change that further up under “Unseen data”.",
        ],
    );
    // The way it names is there.
    let start = "Keep a part as unseen data…";
    let start = harness.query_by_role_and_label(Role::Button, start);
    assert!(start.is_some());
}

#[test]
fn with_few_pairs_held_back_the_result_is_called_rough() {
    for (held_back, points) in [(10, Some("10")), (49, Some("2")), (50, None)] {
        let splits = vec![
            part("train", 200, 100, 90),
            part("validation", held_back, 5, 5),
        ];
        let test = format!("pairs-held-{held_back}");
        let (mut harness, _) = opened(&test, Language::En, lines(), described(splits));
        pointer(&mut harness, Role::Button, "answers");
        expect(&harness, &["Pairs for checking:"]);
        let rough = "A single pair already changes the result by about";
        match points {
            Some(points) => expect(&harness, &[&format!("{rough} {points} percentage points")]),
            None => assert!(!shown_containing(&harness, rough)),
        }
    }
}

#[test]
fn shorter_answers_that_win_most_pairs_are_named_too() {
    let preference = described(vec![part("train", 400, 40, 300)]);
    let (mut harness, _) = opened("pairs-shorter", Language::En, lines(), preference);
    pointer(&mut harness, Role::Button, "answers");
    let line = "In 75% of the pairs the preferred answer is the shorter one.";
    expect(&harness, &[line]);
}

#[test]
fn the_german_window_says_it_in_german() {
    let preference = described(vec![part("train", 1200, 1000, 100)]);
    let (mut harness, _) = opened("pairs-german", Language::De, lines(), preference);
    pointer(&mut harness, Role::Button, "answers");
    expect(
        &harness,
        &[
            "Antwortpaare: bevorzugt und abgelehnt",
            "Paare: 1.200",
            "Bei 83 % der Paare ist die bevorzugte Antwort die längere.",
            "Ändern kannst du das weiter oben unter „Ungesehene Daten“.",
        ],
    );
    assert_named(&harness);
}

#[test]
fn reading_can_be_cancelled_and_done_again() {
    let preference = described(vec![part("train", 200, 100, 90)]);
    let hold = |core: &FakeCore| core.hold(CoreMethod::DescribePreferences);
    let (mut harness, core) = opened_busy("pairs-cancel", Language::En, lines(), preference, hold);
    until(&mut harness, "the pairs are being read", |harness| {
        shown_containing(harness, READING)
    });
    cancel_in_pane(&mut harness);
    expect(&harness, &["The pairs were not read to the end."]);
    assert!(!shown_containing(&harness, READING));
    core.release(CoreMethod::DescribePreferences);
    click(&mut harness, AGAIN);
    expect(&harness, &["For learning"]);
    assert!(!shown_containing(&harness, AGAIN));
}

#[test]
fn pairs_that_cannot_be_read_are_a_card_and_are_read_again() {
    for method in [
        CoreMethod::PreferenceDatasets,
        CoreMethod::DescribePreferences,
    ] {
        let preference = described(vec![part("train", 200, 100, 90)]);
        let test = format!("pairs-failed-{method:?}");
        let failure = CoreFailure::other("EL-DATA-011", "the folder data cannot be read");
        let fail = |core: &FakeCore| core.set_failure(method, Some(failure));
        let (mut harness, core) = opened_busy(&test, Language::En, lines(), preference, fail);
        idle(&mut harness);
        pointer(&mut harness, Role::Button, "answers");
        expect(&harness, &["The pairs could not be read"]);
        assert!(details_show(&mut harness, "EL-DATA-011"));
        assert_named(&harness);
        core.set_failure(method, None);
        click(&mut harness, AGAIN);
        expect(&harness, &["For learning"]);
        assert!(!shown_containing(&harness, "The pairs could not be read"));
    }
}

/// Only a dataset that holds pairs gets the section; the core is not even asked of one that
/// cannot hold any, or whose file is missing.
#[test]
fn a_dataset_without_pairs_shows_nothing_of_them() {
    let known = || described(vec![part("train", 200, 100, 90)]);
    let none = FakePreference {
        datasets: Some(Vec::new()),
    };
    let text = answers(DatasetFormat::Text, SplitIntegrity::Verified);
    let missing = answers(DatasetFormat::JsonLines, SplitIntegrity::Missing);
    for (name, dataset, preference, asked) in [
        ("others", lines(), none, 1),
        ("not-offered", lines(), FakePreference::default(), 1),
        ("text", text, known(), 0),
        ("missing", missing, known(), 0),
    ] {
        let test = format!("pairs-none-{name}");
        let (mut harness, core) = opened(&test, Language::En, dataset, preference);
        pointer(&mut harness, Role::Button, "answers");
        idle(&mut harness);
        assert!(!shown_containing(&harness, TITLE), "{name}");
        assert_eq!(core.calls(CoreMethod::PreferenceDatasets), asked, "{name}");
        assert_eq!(core.calls(CoreMethod::DescribePreferences), 0, "{name}");
    }
}
