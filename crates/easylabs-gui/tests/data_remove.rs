//! Removing a dataset of text in the area Data: only after a question that says what goes, what
//! stays and what cannot go on without it, and never while a run computes with it. The core is
//! the fake one; a removal that ends halfway comes from a source of the test.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TestSource, Window, all_labels, click, data_window, dataset, details_show, enabled, english,
    idle, pointer, press_button, rest, shown_containing, tiny_template, until,
};
use easylabs_egui_kit::{a11y, testing::assert_named};
use easylabs_gui::{App, CoreDatasets, DatasetSource};
use easylabs_i18n::Language;
use easylabs_workbench::{
    CoreFailure, CoreMethod, DatasetInfo, DatasetUse, FakeCore, SplitIntegrity,
};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const START: &str = "Remove dataset…";
const NOW: &str = "Remove the dataset";
const ADD: &str = "Add a text file…";
const EMPTY: &str = "What should your model learn from?";
const FILES: &str = "Files and checksums";

struct Lab {
    harness: Harness<'static, App>,
    core: Arc<FakeCore>,
}

/// The dataset `stories` with both parts.
fn stories() -> DatasetInfo {
    let verified = SplitIntegrity::Verified;
    dataset(
        "stories",
        &[("train", verified.clone()), ("validation", verified)],
    )
}

/// The area Data of a project with `datasets`.
fn lab(test: &str, language: Language, datasets: Vec<DatasetInfo>) -> Lab {
    let mut builder = tiny_template();
    for dataset in datasets {
        builder = builder.dataset(dataset);
    }
    let core = Arc::new(builder.build());
    let source = Arc::new(CoreDatasets::new(core.clone()));
    lab_on(test, language, source, core)
}

/// The area Data with the datasets of `source`.
fn lab_on(
    test: &str,
    language: Language,
    source: Arc<dyn DatasetSource>,
    core: Arc<FakeCore>,
) -> Lab {
    let scratch = scratch_folder(test);
    english(&scratch, |settings| settings.language = Some(language));
    let window = Window {
        core: Some(Arc::clone(&core)),
        ..Window::on(source)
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

    fn has_button(&self, label: &str) -> bool {
        self.harness
            .query_by_role_and_label(Role::Button, label)
            .is_some()
    }

    fn is_focused(&self, label: &str) -> bool {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .is_focused()
    }

    /// What the window said last.
    fn said(&self) -> String {
        a11y::announcement(&self.harness.ctx).unwrap_or_default()
    }

    fn removals(&self) -> usize {
        self.core.calls(CoreMethod::RemoveDataset)
    }
}

#[test]
fn a_dataset_is_removed_only_after_a_question_whose_safe_answer_has_the_focus() {
    let mut lab = lab("remove-asked", Language::En, vec![stories()]);
    click(&mut lab.harness, "stories");
    lab.expect(&["Deletes the copies in the project. Your own file stays."]);
    click(&mut lab.harness, START);
    lab.expect(&[
        "Remove “stories”? The copies in the project are deleted (2).",
        "The file you added the text from stays.",
        "No recipe and no run uses it.",
    ]);
    assert!(lab.is_focused("Keep"));
    assert_named(&lab.harness);

    click(&mut lab.harness, "Keep");
    assert_eq!(lab.removals(), 0);
    lab.expect_none(&["Remove “stories”?"]);
    assert!(lab.is_focused(START), "the way back to where it began");

    click(&mut lab.harness, START);
    click(&mut lab.harness, NOW);
    assert_eq!(lab.removals(), 1);
    assert_eq!(lab.said(), "“stories” is removed from the project.");
    lab.expect(&[EMPTY]);
    lab.expect_none(&["stories.json", "Train with this"]);
    assert!(lab.is_focused(ADD));
}

/// In a narrow window the details cover the list. Once their dataset is gone, the list is what is
/// left to look at.
#[test]
fn after_a_removal_in_a_narrow_window_the_list_is_in_front() {
    let mut lab = lab("remove-narrow", Language::En, vec![stories()]);
    lab.harness.set_size(vec2(640.0, 700.0));
    rest(&mut lab.harness);
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    click(&mut lab.harness, NOW);
    assert_eq!(lab.removals(), 1);
    lab.expect(&[EMPTY]);
    assert!(lab.is_focused(ADD));
}

/// In the simple view a dataset that has a title is called by it, from the list to the last word
/// about it.
#[test]
fn a_dataset_with_a_title_is_called_by_it() {
    let mut titled = stories();
    titled.manifest.title = Some("Example stories".to_owned());
    let mut lab = lab("remove-titled", Language::En, vec![titled]);
    click(&mut lab.harness, "Example stories");
    click(&mut lab.harness, START);
    lab.expect(&["Remove “Example stories”? The copies in the project are deleted (2)."]);
    click(&mut lab.harness, NOW);
    assert_eq!(lab.removals(), 1);
    assert_eq!(lab.said(), "“Example stories” is removed from the project.");
}

#[test]
fn the_question_says_what_cannot_go_on_without_the_dataset_and_what_stays() {
    let mut lab = lab("remove-used", Language::En, vec![stories()]);
    let named = |prefix: &str, count: usize| -> Vec<String> {
        (1..=count).map(|at| format!("{prefix}-{at}")).collect()
    };
    lab.core.fake_dataset_use(|used| {
        *used = DatasetUse {
            running: Vec::new(),
            unfinished: vec!["run-8".to_owned(), "group-1".to_owned()],
            finished: named("run", 7),
            recipes: vec!["recipes/default.json".to_owned()],
            kept: vec!["data/stories/validation.txt".to_owned()],
        };
    });
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    lab.expect(&[
        "The copies in the project are deleted (1).",
        "Recipes that name it and need another dataset afterwards: recipes/default.json",
        "Runs and groups of runs that cannot go on afterwards: run-8, group-1",
        "Finished runs keep their results.",
        // A long list is cut, and says so.
        "run-1, run-2, run-3, run-4, run-5 and 2 more",
        "Files that are in another place and stay: data/stories/validation.txt",
    ]);
    lab.expect_none(&["No recipe and no run uses it.", "run-6"]);
    assert_named(&lab.harness);
    // It is the person who decides.
    click(&mut lab.harness, NOW);
    assert_eq!(lab.removals(), 1);
}

/// A run is called here as in every list, by its day and time, and not by its folder.
#[test]
fn the_question_calls_a_run_by_its_day_and_time() {
    let mut lab = lab("remove-run-names", Language::En, vec![stories()]);
    lab.core.fake_dataset_use(|used| {
        used.unfinished = vec!["run-20260131-154500".to_owned()];
        used.finished = vec!["run-20260130-120000".to_owned()];
    });
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    let texts = lab.harness.state().texts();
    let (unfinished, finished) = (
        texts.run_name("run-20260131-154500"),
        texts.run_name("run-20260130-120000"),
    );
    lab.expect(&[&unfinished, &finished]);
    lab.expect_none(&["run-2026"]);

    // The one that is computing has its name in the sentence that refuses the question.
    click(&mut lab.harness, "Keep");
    lab.core
        .fake_dataset_use(|used| used.running.push("run-20260131-154500".to_owned()));
    click(&mut lab.harness, START);
    lab.expect(&[&unfinished]);
    lab.expect_none(&["run-2026"]);
}

#[test]
fn a_dataset_whose_files_are_gone_can_be_removed_and_says_that_no_file_goes() {
    let gone = dataset("recipes", &[("train", SplitIntegrity::Missing)]);
    let mut lab = lab("remove-missing", Language::En, vec![gone]);
    click(&mut lab.harness, "recipes");
    click(&mut lab.harness, START);
    lab.expect(&["None of its files is deleted."]);
    click(&mut lab.harness, NOW);
    lab.expect(&[EMPTY]);
}

#[test]
fn while_a_run_computes_with_a_dataset_the_window_says_so_instead_of_asking() {
    let mut lab = lab("remove-running", Language::En, vec![stories()]);
    lab.core
        .fake_dataset_use(|used| used.running.push("run-7".to_owned()));
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    lab.expect(&[
        "A run is computing with this dataset right now, so it cannot be removed: run-7.",
    ]);
    assert!(!lab.has_button(NOW) && !lab.has_button("Keep"));
    assert!(lab.is_focused("Close"));
    assert_named(&lab.harness);
    click(&mut lab.harness, "Close");
    assert!(lab.is_focused(START));
    assert_eq!(lab.removals(), 0);
}

#[test]
fn a_run_that_began_after_the_question_keeps_the_dataset() {
    let mut lab = lab("remove-began", Language::En, vec![stories()]);
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    lab.core
        .fake_dataset_use(|used| used.running.push("run-7".to_owned()));
    click(&mut lab.harness, NOW);
    assert_eq!(lab.said(), "The dataset was not removed");
    lab.expect(&[
        "The dataset was not removed",
        "The dataset “stories” was not removed: a run computes with it right now.",
        "Wait until the run is done, or pause it.",
    ]);
    assert!(details_show(&mut lab.harness, "run-7"));
    assert_named(&lab.harness);
    click(&mut lab.harness, "Close");
    lab.expect_none(&["a run computes with it right now"]);
    assert!(lab.has_button(START));
}

#[test]
fn a_changed_file_is_not_deleted_and_the_card_says_what_to_do() {
    let mut lab = lab("remove-changed", Language::En, vec![stories()]);
    let refused = CoreFailure::other(
        "EL-DATA-025",
        "\"data/stories/ideas.txt\" is not proven to be a file EasyLabs wrote",
    );
    lab.core
        .set_failure(CoreMethod::RemoveDataset, Some(refused));
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    click(&mut lab.harness, NOW);
    lab.expect(&[
        "one of its files was changed. So nothing was removed.",
        "The technical details name the file.",
    ]);
    assert!(details_show(&mut lab.harness, "data/stories/ideas.txt"));
    // Why it happened stands with the technical details, which are open now.
    lab.expect(&["EasyLabs only removes what it wrote itself"]);
    lab.expect_none(&["[missing"]);
}

#[test]
fn what_a_removal_that_ended_halfway_left_is_told_in_the_list_and_removed_from_there() {
    let source = TestSource::new(vec![stories()]);
    source.stop_removal.store(true, Ordering::SeqCst);
    let core = Arc::new(tiny_template().build());
    let mut lab = lab_on("remove-halfway", Language::En, source, core);
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    click(&mut lab.harness, NOW);
    lab.expect(&[
        "“stories” could not be removed completely",
        "“stories” was not finished: adding, dividing or removing it was interrupted.",
    ]);
    assert_eq!(lab.said(), "“stories” could not be removed completely");
    lab.expect_none(&[EMPTY, "Train with this"]);
    assert_named(&lab.harness);
    click(&mut lab.harness, "Remove what is left of “stories”");
    lab.expect(&[EMPTY]);
    lab.expect_none(&["could not be removed completely"]);
}

#[test]
fn another_dataset_can_be_looked_at_while_one_goes() {
    let other = dataset("poems", &[("train", SplitIntegrity::Verified)]);
    let mut lab = lab("remove-meanwhile", Language::En, vec![stories(), other]);
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    lab.core.hold(CoreMethod::RemoveDataset);
    // No waiting until the window is idle here: the removal is held.
    lab.harness
        .get_by_role_and_label(Role::Button, NOW)
        .scroll_to_me();
    rest(&mut lab.harness);
    lab.harness.get_by_role_and_label(Role::Button, NOW).click();
    until(&mut lab.harness, "it is being removed", |harness| {
        shown_containing(harness, "Removing “stories”…")
    });
    lab.harness
        .get_by_role_and_label(Role::Button, "poems")
        .click();
    rest(&mut lab.harness);
    lab.expect(&["Another dataset is being removed right now."]);
    assert!(!enabled(&lab.harness, START));

    lab.core.release(CoreMethod::RemoveDataset);
    idle(&mut lab.harness);
    // The one looked at stays, and its own button works again.
    pointer(&mut lab.harness, Role::DisclosureTriangle, FILES);
    lab.expect(&["data/poems/train.txt"]);
    assert!(!lab.has_button("stories"));
    assert!(enabled(&lab.harness, START));
}

#[test]
fn another_dataset_is_never_asked_about_with_the_question_of_the_first() {
    let other = dataset("poems", &[("train", SplitIntegrity::Verified)]);
    let mut lab = lab("remove-other", Language::En, vec![stories(), other]);
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    click(&mut lab.harness, "poems");
    assert!(!lab.has_button(NOW));
    click(&mut lab.harness, "stories");
    assert!(!lab.has_button(NOW), "the question was left behind");
}

#[test]
fn the_whole_way_goes_with_the_keyboard_alone() {
    let mut lab = lab("remove-keyboard", Language::En, vec![stories()]);
    press_button(&mut lab.harness, "stories");
    press_button(&mut lab.harness, START);
    press_button(&mut lab.harness, NOW);
    assert_eq!(lab.removals(), 1);
    lab.expect(&[EMPTY]);
}

#[test]
fn the_german_window_asks_in_german() {
    let mut lab = lab("remove-german", Language::De, vec![stories()]);
    lab.core.fake_dataset_use(|used| {
        used.recipes.push("recipes/default.json".to_owned());
        used.unfinished.push("run-8".to_owned());
        used.finished.push("run-1".to_owned());
    });
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, "Datensatz entfernen …");
    lab.expect(&[
        "„stories“ entfernen? Die Kopien im Projekt werden gelöscht (2).",
        "Die Datei, von der du den Text hinzugefügt hast, bleibt.",
        "Rezepte, die ihn nennen und danach einen anderen Datensatz brauchen: recipes/default.json",
        "Läufe und Gruppen von Läufen, die danach nicht mehr weitergehen: run-8",
        "Fertige Läufe behalten ihre Ergebnisse.",
    ]);
    assert!(lab.is_focused("Behalten"));
    lab.expect_none(&["[missing", "data.remove"]);
    assert_named(&lab.harness);
    click(&mut lab.harness, "Datensatz entfernen");
    assert_eq!(lab.said(), "„stories“ ist aus dem Projekt entfernt.");
}

/// Who looks at another dataset meanwhile still finds the reason at the one that stayed.
#[test]
fn why_a_dataset_was_not_removed_is_still_said_to_who_comes_back_to_it() {
    let other = dataset("poems", &[("train", SplitIntegrity::Verified)]);
    let mut lab = lab("remove-refused-away", Language::En, vec![stories(), other]);
    let why = "The dataset “stories” was not removed: a run computes with it right now.";
    let refused = CoreFailure::other("EL-CORE-030", "the run \"run-7\" computes with it now");
    lab.core
        .set_failure(CoreMethod::RemoveDataset, Some(refused));
    click(&mut lab.harness, "stories");
    click(&mut lab.harness, START);
    lab.core.hold(CoreMethod::RemoveDataset);
    // No waiting until the window is idle here: the removal is held.
    lab.harness
        .get_by_role_and_label(Role::Button, NOW)
        .scroll_to_me();
    rest(&mut lab.harness);
    lab.harness.get_by_role_and_label(Role::Button, NOW).click();
    until(&mut lab.harness, "it is being removed", |harness| {
        shown_containing(harness, "Removing “stories”…")
    });
    lab.harness
        .get_by_role_and_label(Role::Button, "poems")
        .click();
    rest(&mut lab.harness);
    lab.core.release(CoreMethod::RemoveDataset);
    idle(&mut lab.harness);
    lab.expect_none(&[why]);

    click(&mut lab.harness, "stories");
    lab.expect(&[why]);
    click(&mut lab.harness, "Close");
    lab.expect_none(&[why]);
}
