//! Datasets of text that are there and cannot be used, in the area Data: a damaged one stands
//! in the list with the reason, a stopped import with the button that removes what it left,
//! and a name such a rest holds is freed from where it was refused. The core is the fake one.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TAKE, Window, all_labels, click, data_window, dataset, details_show, english, idle, keys,
    pointer, press_button, rest, shown_containing, text_file, tiny_template,
};
use easylabs_egui_kit::{a11y, testing::assert_named};
use easylabs_gui::{App, CoreDatasets};
use easylabs_i18n::Language;
use easylabs_workbench::{
    Arrangement, CoreFailure, CoreMethod, DamagedDataset, DatasetInfo, FakeCore, FakeHoldOut,
    SplitIntegrity, UnusableDatasets,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;

const EMPTY: &str = "What should your model learn from?";
const DAMAGED: &str = "This dataset cannot be used";

struct Lab {
    harness: Harness<'static, App>,
    core: Arc<FakeCore>,
}

/// What cannot be used: `damaged`, whose manifests are not readable, and `unfinished`.
fn unusable(damaged: &[&str], unfinished: &[&str]) -> UnusableDatasets {
    let damaged = damaged.iter().map(|name| DamagedDataset {
        name: (*name).to_owned(),
        problem: CoreFailure::other("EL-IR-003", "expected value at line 1 column 1"),
        removable: true,
    });
    UnusableDatasets {
        damaged: damaged.collect(),
        unfinished: unfinished.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// The area Data of a project with `datasets` and `unusable`; the file dialog chooses
/// `poems.txt`.
fn lab(
    test: &str,
    language: Language,
    datasets: Vec<DatasetInfo>,
    unusable: UnusableDatasets,
) -> Lab {
    lab_in(Arrangement::Simple, test, language, datasets, unusable)
}

/// The same in `arrangement`.
fn lab_in(
    arrangement: Arrangement,
    test: &str,
    language: Language,
    datasets: Vec<DatasetInfo>,
    unusable: UnusableDatasets,
) -> Lab {
    let scratch = scratch_folder(test);
    english(&scratch, |settings| {
        settings.language = Some(language);
        settings.workspace.arrangement = arrangement;
    });
    let file = text_file(&scratch, "poems.txt", &["Roses are red."]);
    let mut builder = tiny_template()
        .fake_hold_out(FakeHoldOut::default())
        .fake_unusable(unusable);
    for dataset in datasets {
        builder = builder.dataset(dataset);
    }
    let core = Arc::new(builder.build());
    let window = Window {
        file: Some(file),
        core: Some(Arc::clone(&core)),
        ..Window::on(Arc::new(CoreDatasets::new(core.clone())))
    };
    let harness = data_window(&scratch, window);
    Lab { harness, core }
}

impl Lab {
    #[track_caller]
    fn expect(&self, texts: &[&str]) {
        for text in texts {
            assert!(
                shown_containing(&self.harness, text),
                "not shown: {text}\n{:#?}",
                all_labels(&self.harness)
            );
        }
    }

    #[track_caller]
    fn expect_none(&self, texts: &[&str]) {
        for text in texts {
            assert!(!shown_containing(&self.harness, text), "shown: {text}");
        }
    }

    /// Clicks the topmost button `label`: the one of a card, when a row offers the same step.
    #[track_caller]
    fn click_first(&mut self, label: &str) {
        for click in [false, true] {
            let first = self
                .harness
                .query_all_by_role_and_label(Role::Button, label)
                .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
                .unwrap_or_else(|| panic!("no button {label}"));
            if click {
                first.click();
            } else {
                first.scroll_to_me();
            }
            rest(&mut self.harness);
        }
        idle(&mut self.harness);
    }

    fn unfinished(&self) -> Vec<String> {
        self.core.fake_unusable(|set| set.unfinished.clone())
    }
}

#[test]
fn a_project_with_only_a_damaged_dataset_is_not_called_empty() {
    let mut lab = lab(
        "unusable-damaged",
        Language::En,
        Vec::new(),
        unusable(&["old"], &[]),
    );
    lab.expect(&["old", DAMAGED]);
    lab.expect_none(&[EMPTY]);
    assert_named(&lab.harness);
    click(&mut lab.harness, "old");
    lab.expect(&[
        "A file is not valid JSON",
        "EasyLabs has not removed anything.",
    ]);
    assert!(details_show(&mut lab.harness, "EL-IR-003"));
    assert_named(&lab.harness);
}

#[test]
fn a_damaged_dataset_is_removed_after_a_question_that_says_its_files_were_not_checked() {
    for (language, name, start, keep, now, question, empty) in [
        (
            Language::En,
            "old",
            "Remove dataset…",
            "Keep",
            "Remove the dataset",
            "Remove “old”? EasyLabs cannot read its description, so it cannot check",
            EMPTY,
        ),
        (
            Language::De,
            "alt",
            "Datensatz entfernen …",
            "Behalten",
            "Datensatz entfernen",
            "„alt“ entfernen? EasyLabs kann seine Beschreibung nicht lesen und deshalb nicht",
            "Woraus soll dein Modell lernen?",
        ),
    ] {
        let test = format!("unusable-removed-{name}");
        let mut lab = lab(&test, language, Vec::new(), unusable(&[name], &[]));
        click(&mut lab.harness, name);
        click(&mut lab.harness, start);
        lab.expect(&[question]);
        lab.expect_none(&["[missing"]);
        assert_named(&lab.harness);

        // The answer that keeps it has the focus and changes nothing.
        let safe = lab.harness.get_by_role_and_label(Role::Button, keep);
        assert!(safe.is_focused());
        click(&mut lab.harness, keep);
        assert_eq!(lab.core.calls(CoreMethod::RemoveDataset), 0);
        lab.expect_none(&[question]);

        click(&mut lab.harness, start);
        click(&mut lab.harness, now);
        assert_eq!(lab.core.calls(CoreMethod::RemoveDataset), 1);
        lab.expect(&[empty]);
        assert!(lab.core.fake_unusable(|set| set.damaged.is_empty()));
    }
}

#[test]
fn a_dataset_that_only_cannot_be_opened_right_now_offers_no_removal() {
    let mut found = unusable(&["old"], &[]);
    found.damaged[0].removable = false;
    let mut lab = lab("unusable-held", Language::En, Vec::new(), found);
    click(&mut lab.harness, "old");
    lab.expect(&["EasyLabs has not removed anything."]);
    lab.expect_none(&["Remove dataset…"]);
}

#[test]
fn a_damaged_dataset_with_a_file_of_the_person_stays_and_says_why() {
    let mut lab = lab(
        "unusable-foreign-file",
        Language::En,
        Vec::new(),
        unusable(&["old"], &[]),
    );
    let failure = CoreFailure::other("EL-DATA-025", "data/old/ideas.txt");
    lab.core
        .set_failure(CoreMethod::RemoveDataset, Some(failure));
    click(&mut lab.harness, "old");
    click(&mut lab.harness, "Remove dataset…");
    click(&mut lab.harness, "Remove the dataset");
    lab.expect(&[
        "The dataset was not removed",
        "holds a file that does not belong to it",
        DAMAGED,
    ]);
    assert_named(&lab.harness);
}

#[test]
fn a_damaged_dataset_and_a_good_one_are_chosen_in_turn() {
    let good = dataset("tales", &[("train", SplitIntegrity::Verified)]);
    let mut lab = lab(
        "unusable-turn",
        Language::En,
        vec![good],
        unusable(&["old"], &[]),
    );
    // Beside a damaged one, the only good one does not open by itself.
    lab.expect(&["Choose a dataset"]);
    press_button(&mut lab.harness, "old");
    lab.expect(&["EasyLabs has not removed anything."]);
    click(&mut lab.harness, "tales");
    lab.expect_none(&["EasyLabs has not removed anything."]);
    lab.expect(&["This dataset has no unseen data."]);
    // The good one can be left for the damaged one and chosen again.
    click(&mut lab.harness, "old");
    lab.expect_none(&["This dataset has no unseen data."]);
    click(&mut lab.harness, "tales");
    lab.expect(&["This dataset has no unseen data."]);
}

#[test]
fn what_a_stopped_import_left_is_listed_and_removed_with_its_button() {
    let left = unusable(&[], &["story", "tales"]);
    let mut lab = lab("unusable-stopped", Language::En, Vec::new(), left);
    lab.expect(&["“story” was not finished", "“tales” was not finished"]);
    lab.expect_none(&[EMPTY]);
    assert_named(&lab.harness);

    // One that cannot be removed says so and stays.
    let failure = CoreFailure::other("EL-DATA-025", "data/story/notes.md");
    lab.core
        .set_failure(CoreMethod::RemoveMediaLeftovers, Some(failure));
    click(&mut lab.harness, "Remove what is left of “story”");
    lab.expect(&[
        "What is left could not be removed",
        "“story” was not finished",
    ]);
    lab.core.set_failure(CoreMethod::RemoveMediaLeftovers, None);
    click(&mut lab.harness, "Close");

    click(&mut lab.harness, "Remove what is left of “story”");
    assert_eq!(lab.unfinished(), ["tales"]);
    lab.expect_none(&["“story” was not finished"]);
    press_button(&mut lab.harness, "Remove what is left of “tales”");
    lab.expect(&[EMPTY]);
    let said = a11y::announcement(&lab.harness.ctx).unwrap_or_default();
    assert!(said.contains("What was left is removed."), "{said}");
}

#[test]
fn a_file_refused_for_a_rest_can_be_added_once_the_rest_is_removed_from_the_card() {
    // Experts: the form of the file stands between the choice and the import.
    let mut lab = lab_in(
        Arrangement::Expert,
        "unusable-refused",
        Language::En,
        Vec::new(),
        unusable(&[], &[]),
    );
    click(&mut lab.harness, "Add a text file…");
    // An import in another window is stopped while the file is looked at.
    lab.core
        .fake_unusable(|set| set.unfinished.push("poems".to_owned()));
    click(&mut lab.harness, TAKE);
    lab.expect(&[
        "The file could not be added",
        "The dataset “poems” was not finished",
        "Choose “Remove what is left of ‘poems’”",
    ]);
    assert!(details_show(&mut lab.harness, "EL-DATA-019"));
    lab.click_first("Remove what is left of “poems”");
    assert!(lab.unfinished().is_empty());
    lab.expect_none(&["The file could not be added"]);
    // The form of the file is there again, as it was set.
    click(&mut lab.harness, TAKE);
    lab.expect(&["For checking: 100 entries"]);
}

#[test]
fn a_part_refused_for_a_rest_can_be_held_back_once_the_rest_is_removed_from_the_card() {
    let good = dataset("story", &[("train", SplitIntegrity::Verified)]);
    let mut lab = lab(
        "unusable-parts",
        Language::En,
        vec![good],
        unusable(&[], &[]),
    );
    click(&mut lab.harness, "story");
    click(&mut lab.harness, "Keep a part as unseen data…");
    lab.core
        .fake_unusable(|set| set.unfinished.push("story_parts".to_owned()));
    click(&mut lab.harness, "Make the new dataset");
    lab.expect(&[
        "The dataset could not be divided",
        "The dataset “story_parts” was not finished",
    ]);
    // The row in the list and the card offer the same step; the card stands in the other pane.
    let label = "Remove what is left of “story_parts”";
    lab.click_first(label);
    assert!(lab.unfinished().is_empty());
}

#[test]
fn the_action_removes_every_rest_of_text() {
    let left = unusable(&[], &["story", "tales"]);
    let mut lab = lab("unusable-action", Language::En, Vec::new(), left);
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::K);
    rest(&mut lab.harness);
    let field = lab.harness.get_by_role(Role::TextInput);
    field.type_text("Remove what is left");
    rest(&mut lab.harness);
    keys(&mut lab.harness, Modifiers::NONE, Key::Enter);
    assert!(lab.unfinished().is_empty(), "{:?}", lab.unfinished());
    lab.expect(&[EMPTY]);
}

#[test]
fn the_german_window_says_it_in_german() {
    let left = unusable(&["alt"], &["story"]);
    let mut lab = lab("unusable-german", Language::De, Vec::new(), left);
    lab.expect(&["„story“ ist nicht fertig geworden"]);
    pointer(&mut lab.harness, Role::Button, "alt");
    lab.expect(&["EasyLabs hat nichts entfernt."]);
    lab.expect_none(&["[missing"]);
    assert_named(&lab.harness);
}
