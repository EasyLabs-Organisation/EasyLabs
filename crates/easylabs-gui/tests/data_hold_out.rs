//! Holding a part back for checking in the area Data: what the form of a chosen file offers,
//! how much is in each part, a file that is too small or too large to be divided, and a new
//! dataset with both parts made of one that has only the part to train on. The core is the
//! fake one.

mod common;
mod data_support;

use common::scratch_folder;
use data_support::{
    TAKE, Window, all_labels, cancel_in_pane, click, data_window, dataset, details_show, enabled,
    english, idle, import_command, pointer, press_button, rest, shown, shown_containing, tab_to,
    text_file, tiny_template, until,
};
use easylabs_egui_kit::{a11y, testing::assert_named};
use easylabs_gui::{App, CoreDatasets, UiTexts};
use easylabs_i18n::Language;
use easylabs_workbench::{
    Arrangement, CoreFailure, CoreMethod, DatasetInfo, FakeCore, FakeCoreBuilder, FakeHoldOut,
    FakeMedia, HeldOut, HoldOut, MediaDatasetInfo, MediaDatasets, MediaKind, SplitIntegrity,
};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::PathBuf;
use std::sync::Arc;

const ADD: &str = "Add a text file…";
const SWITCH: &str = "Keep a part as unseen data";
const ADVANCED: &str = "Advanced: share and seed";
const SHARE: &str = "Unseen data, in percent";
const SEED: &str = "Seed";
const START: &str = "Keep a part as unseen data…";
const NAME: &str = "Name of the new dataset";
const MAKE: &str = "Make the new dataset";
const UNDO: &str = "Undo adding “poems”";
/// Where the share is chosen, said where nobody is asked for it.
const OTHER_SHARE: &str = "You can choose how much stays unseen when you add a file";

/// A window on the area Data of a project with `story`, whose only part is `train`, if a test
/// wants a dataset, and a file the dialog chooses.
struct Lab {
    harness: Harness<'static, App>,
    core: Arc<FakeCore>,
    file: PathBuf,
}

fn story() -> DatasetInfo {
    dataset("story", &[("train", SplitIntegrity::NotChecked)])
}

fn lab(test: &str, language: Language, datasets: Vec<DatasetInfo>, set: FakeHoldOut) -> Lab {
    lab_on(test, language, datasets, |core| core.fake_hold_out(set))
}

/// The same with the fake core changed by `change`. The form that says what is done with a chosen
/// file is there for experts.
fn lab_on(
    test: &str,
    language: Language,
    datasets: Vec<DatasetInfo>,
    change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder,
) -> Lab {
    lab_in(Arrangement::Expert, test, language, datasets, change)
}

/// The same in `arrangement`.
fn lab_in(
    arrangement: Arrangement,
    test: &str,
    language: Language,
    datasets: Vec<DatasetInfo>,
    change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder,
) -> Lab {
    let scratch = scratch_folder(test);
    english(&scratch, |settings| {
        settings.language = Some(language);
        settings.workspace.arrangement = arrangement;
    });
    let file = text_file(&scratch, "poems.txt", &["Roses are red."]);
    let mut builder = change(tiny_template().command(import_command()));
    for dataset in datasets {
        let name = dataset.manifest.name.clone();
        let entries = vec!["Once upon a time".to_owned()];
        builder = builder
            .dataset(dataset)
            .dataset_preview(&name, "train", entries);
    }
    let core = Arc::new(builder.build());
    let window = Window {
        file: Some(file.clone()),
        core: Some(Arc::clone(&core)),
        ..Window::on(Arc::new(CoreDatasets::new(core.clone())))
    };
    let harness = data_window(&scratch, window);
    Lab {
        harness,
        core,
        file,
    }
}

fn empty(test: &str) -> Lab {
    lab(test, Language::En, Vec::new(), FakeHoldOut::default())
}

fn with_story(test: &str) -> Lab {
    let mut lab = lab(test, Language::En, vec![story()], FakeHoldOut::default());
    pointer(&mut lab.harness, Role::Button, "story");
    lab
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

    /// The files the core took in, each with what was to be held back.
    fn imports(&self) -> Vec<(PathBuf, Option<HoldOut>)> {
        self.core.fake_hold_out(|set| set.imports.clone())
    }

    /// The datasets a part was taken from, each with the name of the new one.
    fn parts(&self) -> Vec<(String, String, HoldOut)> {
        self.core.fake_hold_out(|set| set.parts.clone())
    }

    fn has_button(&self, label: &str) -> bool {
        self.harness
            .query_by_role_and_label(Role::Button, label)
            .is_some()
    }

    fn is_on(&self) -> bool {
        let switch = self.harness.get_by_role_and_label(Role::CheckBox, SWITCH);
        switch.accesskit_node().toggled() == Some(Toggled::True)
    }

    /// Clicks the button `label` without waiting for the work it starts, until `shown` shows.
    #[track_caller]
    fn click_until(&mut self, label: &str, shown: &str) {
        let button = self.harness.get_by_role_and_label(Role::Button, label);
        button.scroll_to_me();
        rest(&mut self.harness);
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        until(&mut self.harness, shown, |harness| {
            shown_containing(harness, shown)
        });
    }

    /// Replaces the name of the new dataset by `name`.
    fn name(&mut self, name: &str) {
        let field = self.harness.get_by_role_and_label(Role::TextInput, NAME);
        field.scroll_to_me();
        field.focus();
        rest(&mut self.harness);
        self.harness.key_press_modifiers(common::CTRL, Key::A);
        rest(&mut self.harness);
        self.harness
            .get_by_role_and_label(Role::TextInput, NAME)
            .type_text(name);
        rest(&mut self.harness);
    }

    /// Types `number` into the field `label` with the keyboard alone.
    #[track_caller]
    fn number(&mut self, label: &str, number: &str) {
        tab_to(&mut self.harness, Role::SpinButton, label);
        self.harness
            .get_by_role_and_label(Role::SpinButton, label)
            .type_text(number);
        rest(&mut self.harness);
        self.harness.key_press(Key::Enter);
        rest(&mut self.harness);
    }

    fn command_line(&self) -> String {
        self.harness.state().command_line().unwrap_or_default()
    }

    /// What a screen reader heard last.
    fn said(&self) -> String {
        a11y::announcement(&self.harness.ctx).unwrap_or_default()
    }
}

#[test]
fn a_chosen_file_has_a_tenth_held_back_and_the_window_says_why_and_how_much() {
    let mut lab = empty("hold-out-usual");
    click(&mut lab.harness, ADD);
    lab.expect(&[
        "Add “poems.txt”",
        "Size: 14 bytes",
        "10% of the entries are put aside, and your model never learns from them.",
        ADVANCED,
    ]);
    assert!(lab.is_on());
    assert!(shown(&lab.harness, SHARE), "experts see the fold open");
    assert_eq!(
        lab.said(),
        "“poems.txt” is chosen. You can add the file now."
    );
    assert!(lab.imports().is_empty(), "nothing is added unasked");
    assert_named(&lab.harness);

    click(&mut lab.harness, TAKE);
    let expected = (lab.file.clone(), Some(HoldOut::default()));
    assert_eq!(lab.imports(), vec![expected]);
    lab.expect(&[
        "Unseen data",
        "For learning: 900 entries",
        "For checking: 100 entries",
        "in blocks of 4 lines",
        "Measure your model on this part after the training",
    ]);
    lab.expect_none(&[OTHER_SHARE]);
    // Experts see beside each part the name it has in the files.
    for name in ["train", "validation"] {
        assert!(shown(&lab.harness, name), "{name}");
    }
    assert_eq!(
        lab.said(),
        "“poems” was added. Entries for learning: 900. Entries for checking: 100."
    );
    assert!(!lab.has_button(TAKE) && !lab.has_button(START));
    let line = lab.command_line();
    for part in ["data-import", "--name poems", "--held-out 10", "--seed 0"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert_named(&lab.harness);
}

#[test]
fn switched_off_the_file_is_added_whole_and_what_is_missed_is_said() {
    let mut lab = empty("hold-out-off");
    click(&mut lab.harness, ADD);
    pointer(&mut lab.harness, Role::CheckBox, SWITCH);
    assert!(!lab.is_on());
    lab.expect(&["Without unseen data you will not see later whether your model really learns"]);
    lab.expect_none(&["10% of the entries"]);
    click(&mut lab.harness, TAKE);
    assert_eq!(lab.imports(), vec![(lab.file.clone(), None)]);
    assert_eq!(lab.said(), "“poems” was added.");
    lab.expect(&["This dataset has no unseen data."]);
    assert!(enabled(&lab.harness, START), "it can still be done");
    let line = lab.command_line();
    assert!(line.contains("--held-out 0"), "{line}");
    assert!(!line.contains("--seed"), "{line}");
}

#[test]
fn share_and_seed_are_set_with_the_keyboard_alone() {
    let mut lab = empty("hold-out-keyboard");
    press_button(&mut lab.harness, ADD);
    lab.number(SHARE, "25");
    lab.number(SEED, "7");
    lab.expect(&["25% of the entries are put aside"]);
    assert_named(&lab.harness);
    press_button(&mut lab.harness, TAKE);
    let expected = HoldOut {
        seed: 7,
        per_mille: 250,
    };
    assert_eq!(lab.imports(), vec![(lab.file.clone(), Some(expected))]);
    lab.expect(&["For checking: 250 entries"]);
}

#[test]
fn a_share_no_part_can_have_is_held_inside_its_bounds() {
    for (typed, per_mille) in [("0", 10), ("400", 990)] {
        let mut lab = empty(&format!("hold-out-bounds-{typed}"));
        press_button(&mut lab.harness, ADD);
        lab.number(SHARE, typed);
        press_button(&mut lab.harness, TAKE);
        let asked = lab.imports()[0].1.map(|asked| asked.per_mille);
        assert_eq!(asked, Some(per_mille), "{typed}");
    }
}

#[test]
fn a_file_too_small_is_added_whole_and_the_window_says_so() {
    let set = FakeHoldOut {
        answer: Some(HeldOut::TooFew { units: 1 }),
        ..FakeHoldOut::default()
    };
    let mut lab = lab("hold-out-small", Language::En, Vec::new(), set);
    click(&mut lab.harness, ADD);
    click(&mut lab.harness, TAKE);
    lab.expect(&[
        "Too small to divide: the file is very short or repeats itself.",
        "You can train with it.",
    ]);
    assert!(
        lab.said()
            .contains("“poems” was added. Too small to divide")
    );
    // Trying again would end the same way.
    assert!(!lab.has_button(START));
    assert!(enabled(&lab.harness, "Train with this"));
}

#[test]
fn a_file_too_large_is_added_whole_with_the_numbers() {
    let set = FakeHoldOut {
        answer: Some(HeldOut::TooMany {
            entries: 9_000_000,
            most: 1_000_000,
        }),
        ..FakeHoldOut::default()
    };
    let mut lab = lab("hold-out-large", Language::En, Vec::new(), set);
    click(&mut lab.harness, ADD);
    click(&mut lab.harness, TAKE);
    lab.expect(&[
        "the file has 9,000,000 entries",
        "the limits of this project allow at most 1,000,000",
        "limits that allow more memory",
    ]);
    assert!(enabled(&lab.harness, START), "another profile may allow it");
}

#[test]
fn another_file_keeps_what_was_set_and_a_discarded_one_is_not_added() {
    let mut lab = empty("hold-out-other");
    click(&mut lab.harness, ADD);
    pointer(&mut lab.harness, Role::CheckBox, SWITCH);
    click(&mut lab.harness, "Choose another file");
    assert!(!lab.is_on(), "the choice stays");
    click(&mut lab.harness, "Do not add it");
    assert!(!lab.has_button(TAKE));
    assert!(lab.has_button(ADD));
    assert!(lab.imports().is_empty());
}

#[test]
fn after_a_form_is_left_the_button_that_opened_it_has_the_keyboard_focus() {
    // The button stands in the empty list, and above the datasets.
    for mut lab in [empty("hold-out-focus-empty"), with_story("hold-out-focus")] {
        press_button(&mut lab.harness, ADD);
        press_button(&mut lab.harness, "Do not add it");
        let add = lab.harness.get_by_role_and_label(Role::Button, ADD);
        assert!(add.is_focused());
        // So Enter opens the form again.
        lab.harness.key_press(Key::Enter);
        rest(&mut lab.harness);
        idle(&mut lab.harness);
        assert!(lab.has_button(TAKE));
    }
    // A new dataset made of one that is there.
    let mut lab = with_story("hold-out-focus-existing");
    press_button(&mut lab.harness, START);
    press_button(&mut lab.harness, "Never mind");
    let start = lab.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.is_focused());
}

#[test]
fn a_failed_import_put_away_gives_the_keyboard_focus_back() {
    let mut lab = empty("hold-out-focus-failed");
    let failure = CoreFailure::other("EL-DATA-052", "no room");
    lab.core
        .set_failure(CoreMethod::ImportDataset, Some(failure));
    press_button(&mut lab.harness, ADD);
    press_button(&mut lab.harness, TAKE);
    lab.expect(&["The file could not be added"]);
    press_button(&mut lab.harness, "Close");
    let add = lab.harness.get_by_role_and_label(Role::Button, ADD);
    assert!(add.is_focused());
}

#[test]
fn a_cancelled_import_leaves_the_file_chosen_as_it_was_set() {
    let mut lab = empty("hold-out-cancel");
    click(&mut lab.harness, ADD);
    lab.number(SHARE, "30");
    lab.core.hold(CoreMethod::ImportDataset);
    lab.click_until(TAKE, "Adding the file…");
    assert!(!lab.has_button(TAKE));
    cancel_in_pane(&mut lab.harness);
    lab.expect(&[
        "Adding the file was cancelled.",
        "What should your model learn from?",
    ]);
    lab.core.release(CoreMethod::ImportDataset);
    click(&mut lab.harness, TAKE);
    lab.expect(&["For checking: 300 entries"]);
}

#[test]
fn a_dataset_without_a_part_for_checking_gives_a_new_one_with_both() {
    let mut lab = with_story("hold-out-existing");
    lab.expect(&["This dataset has no unseen data."]);
    click(&mut lab.harness, START);
    lab.expect(&[
        "This makes a new dataset with two parts: 10% for checking, the rest for learning.",
        "“story” stays as it is.",
        "a model that has learned from “story” already knows everything in it",
    ]);
    let field = lab.harness.get_by_role_and_label(Role::TextInput, NAME);
    assert!(field.is_focused());
    assert_eq!(field.value().as_deref(), Some("story_parts"));
    assert_named(&lab.harness);

    click(&mut lab.harness, MAKE);
    let expected = (
        "story".to_owned(),
        "story_parts".to_owned(),
        HoldOut::default(),
    );
    assert_eq!(lab.parts(), vec![expected]);
    assert_eq!(
        lab.said(),
        "“story_parts” was made. Entries for learning: 900. Entries for checking: 100."
    );
    // The new dataset is chosen; the old one is in the list as before.
    lab.expect(&["For checking: 100 entries"]);
    assert!(lab.has_button("story_parts"));
    pointer(&mut lab.harness, Role::Button, "story");
    lab.expect(&["This dataset has no unseen data."]);
    assert!(enabled(&lab.harness, START));
}

#[test]
fn the_name_of_the_new_dataset_has_to_be_free_and_one_every_system_takes() {
    let other = dataset("story_parts", &[("train", SplitIntegrity::NotChecked)]);
    let datasets = vec![story(), other];
    let test = "hold-out-name";
    let mut lab = lab(test, Language::En, datasets, FakeHoldOut::default());
    pointer(&mut lab.harness, Role::Button, "story");
    click(&mut lab.harness, START);
    let field = lab.harness.get_by_role_and_label(Role::TextInput, NAME);
    assert_eq!(field.value().as_deref(), Some("story_parts_2"));
    for (typed, reason) in [
        ("Story", "The project already has this name."),
        ("two words", "This name does not work."),
    ] {
        lab.name(typed);
        lab.expect(&[reason]);
        assert!(!enabled(&lab.harness, MAKE), "{typed}");
    }
    lab.name("tales");
    click(&mut lab.harness, MAKE);
    assert_eq!(lab.parts()[0].1, "tales");
}

/// Pictures, sounds and videos lie beside the text: a name of theirs is not free either, nor one
/// that a stopped import of them left behind.
#[test]
fn the_name_of_a_media_dataset_is_taken_too() {
    let pictures = MediaDatasetInfo {
        name: "story_parts".to_owned(),
        files: 3,
        bytes: 2048,
        kinds: vec![(MediaKind::Image, 3)],
        problem: None,
        beyond: None,
    };
    let media = FakeMedia {
        list: Some(MediaDatasets {
            datasets: vec![pictures],
            unfinished: vec!["birds".to_owned()],
        }),
        ..FakeMedia::default()
    };
    let test = "hold-out-media-name";
    let mut lab = lab_on(test, Language::En, vec![story()], |core| {
        core.fake_media(media)
    });
    pointer(&mut lab.harness, Role::Button, "story");
    click(&mut lab.harness, START);
    let field = lab.harness.get_by_role_and_label(Role::TextInput, NAME);
    assert_eq!(field.value().as_deref(), Some("story_parts_2"));
    for typed in ["Story_Parts", "birds"] {
        lab.name(typed);
        lab.expect(&["The project already has this name."]);
        assert!(!enabled(&lab.harness, MAKE), "{typed}");
    }
}

#[test]
fn a_dataset_that_cannot_be_divided_says_why_and_stays() {
    let mut lab = with_story("hold-out-failed");
    let failure = CoreFailure::other("EL-DATA-040", "1 unit was found");
    lab.core.set_failure(CoreMethod::HoldOutPart, Some(failure));
    click(&mut lab.harness, START);
    click(&mut lab.harness, MAKE);
    lab.expect(&[
        "The dataset could not be divided",
        "This dataset is too small to divide, or it repeats itself.",
        "This dataset is unchanged.",
    ]);
    assert!(details_show(&mut lab.harness, "EL-DATA-040"));
    assert_named(&lab.harness);
    // The words of the announcement stay in the status bar; the card goes.
    click(&mut lab.harness, "Close");
    assert!(!lab.has_button("Close"));
    lab.expect_none(&[
        "This dataset is too small to divide, or it repeats itself.",
        "This dataset is unchanged.",
    ]);
    lab.core.set_failure(CoreMethod::HoldOutPart, None);
    click(&mut lab.harness, MAKE);
    lab.expect(&["For checking: 100 entries"]);
}

#[test]
fn dividing_shows_that_it_works_and_can_be_cancelled() {
    let mut lab = with_story("hold-out-divide-cancel");
    click(&mut lab.harness, START);
    lab.core.hold(CoreMethod::HoldOutPart);
    lab.click_until(MAKE, "Dividing “story”…");
    assert!(!lab.has_button(MAKE));
    cancel_in_pane(&mut lab.harness);
    lab.expect(&["Dividing was cancelled. Nothing was changed."]);
    assert!(!lab.has_button("story_parts"));
    // The form is as it was, and can be left.
    assert!(enabled(&lab.harness, MAKE));
    click(&mut lab.harness, "Never mind");
    assert!(!lab.has_button(MAKE));
    let start = lab.harness.get_by_role_and_label(Role::Button, START);
    assert!(start.is_focused());
}

#[test]
fn a_dataset_whose_file_changed_is_not_divided() {
    let changed = SplitIntegrity::Changed {
        expected: "a".repeat(64),
        found: "b".repeat(64),
    };
    for (test, state) in [("changed", changed), ("missing", SplitIntegrity::Missing)] {
        let test = format!("hold-out-{test}");
        let datasets = vec![dataset("story", &[("train", state)])];
        let mut lab = lab(&test, Language::En, datasets, FakeHoldOut::default());
        pointer(&mut lab.harness, Role::Button, "story");
        lab.expect(&["This works once the files of the dataset are again as they were added."]);
        assert!(!enabled(&lab.harness, START));
    }
}

#[test]
fn a_dataset_with_both_parts_shows_their_sizes() {
    let both = [
        ("train", SplitIntegrity::Verified),
        ("validation", SplitIntegrity::Verified),
    ];
    let datasets = vec![dataset("tales", &both)];
    let test = "hold-out-both";
    let mut lab = lab(test, Language::En, datasets, FakeHoldOut::default());
    pointer(&mut lab.harness, Role::Button, "tales");
    lab.expect(&["For learning: 2.0 KB", "For checking: 2.0 KB"]);
    assert!(!lab.has_button(START));
}

#[test]
fn the_german_window_says_it_in_german() {
    let test = "hold-out-german";
    let mut lab = lab(test, Language::De, vec![story()], FakeHoldOut::default());
    click(&mut lab.harness, "Textdatei hinzufügen …");
    lab.expect(&[
        "„poems.txt“ hinzufügen",
        "Einen Teil als ungesehene Daten zurückhalten",
        "10 % der Einträge bleiben beiseite, und dein Modell lernt nie daraus.",
        "Erweitert: Anteil und Startwert",
    ]);
    assert_named(&lab.harness);
    click(&mut lab.harness, "Diese Datei hinzufügen");
    lab.expect(&[
        "Zum Lernen: 900 Einträge",
        "Zum Prüfen: 100 Einträge",
        "Geteilt wurde in Blöcken von 4 Zeilen",
    ]);
    pointer(&mut lab.harness, Role::Button, "story");
    click(
        &mut lab.harness,
        "Einen Teil als ungesehene Daten zurückhalten …",
    );
    lab.expect(&["„story“ bleibt, wie er ist."]);
    click(&mut lab.harness, "Neuen Datensatz anlegen");
    let done = "„story_parts“ ist angelegt. Einträge zum Lernen: 900.";
    assert!(lab.said().contains(done), "{}", lab.said());
    lab.expect_none(&["[missing"]);
    assert_named(&lab.harness);
    idle(&mut lab.harness);
}

/// The area as most people see it: a chosen file is taken in at once.
fn simple(test: &str, datasets: Vec<DatasetInfo>) -> Lab {
    let set = |core: FakeCoreBuilder| core.fake_hold_out(FakeHoldOut::default());
    lab_in(Arrangement::Simple, test, Language::En, datasets, set)
}

#[test]
fn a_chosen_file_is_added_at_once_with_a_tenth_held_back() {
    let mut lab = simple("add-at-once", Vec::new());
    click(&mut lab.harness, ADD);
    let expected = (lab.file.clone(), Some(HoldOut::default()));
    assert_eq!(lab.imports(), vec![expected]);
    assert!(!lab.has_button(TAKE));
    assert!(!shown(&lab.harness, SHARE), "there is nothing to fill in");
    lab.expect(&[
        "“poems” was added.",
        "For learning: 900 entries",
        OTHER_SHARE,
    ]);
    // What a part is for is enough here; its name in the files is for experts.
    for name in ["train", "validation"] {
        assert!(!shown(&lab.harness, name), "{name}");
    }
    assert!(lab.has_button(UNDO));
    assert_named(&lab.harness);
}

/// The way to another share is of use right after a file was added, for which nobody was asked. It
/// goes with "Undo", and beside data that was there already it never stands.
#[test]
fn another_share_is_spoken_of_only_right_after_a_file_was_added() {
    let parts = [
        ("train", SplitIntegrity::Verified),
        ("validation", SplitIntegrity::Verified),
    ];
    let mut lab = simple("share-just-added", vec![dataset("tales", &parts)]);
    lab.expect(&["For checking"]);
    lab.expect_none(&[OTHER_SHARE]);
    click(&mut lab.harness, ADD);
    lab.expect(&["“poems” was added.", OTHER_SHARE]);
    assert!(lab.has_button(UNDO));
    for area in [Key::Num1, Key::Num3] {
        common::press(&mut lab.harness, Modifiers::CTRL, area);
    }
    lab.expect(&["For checking"]);
    lab.expect_none(&[OTHER_SHARE]);
}

/// A dataset with nothing held back has a button for that, which asks for the share itself.
#[test]
fn a_dataset_with_one_part_is_not_sent_away_for_the_share() {
    let mut lab = simple("one-part-share", vec![story()]);
    pointer(&mut lab.harness, Role::Button, "story");
    lab.expect(&["This dataset has no unseen data."]);
    assert!(lab.has_button(START));
    lab.expect_none(&[OTHER_SHARE]);
}

/// Whoever follows the sentence types these words into the search.
#[test]
fn the_way_to_another_share_calls_the_arrangement_what_the_search_does() {
    for language in [Language::En, Language::De] {
        let texts = UiTexts::new(language).unwrap();
        let way = texts.text("data.hold_out.other_share");
        let arrangement = texts.text("setting.arrangement_expert");
        assert!(way.contains(&arrangement), "{arrangement}: {way}");
    }
}

#[test]
fn a_name_that_is_taken_leads_to_the_dataset_that_has_it() {
    let poems = dataset("poems", &[("train", SplitIntegrity::Verified)]);
    let mut lab = simple("add-taken", vec![story(), poems]);
    let failure = CoreFailure::other("EL-DATA-013", "the project has a dataset of that name");
    lab.core
        .set_failure(CoreMethod::ImportDataset, Some(failure));
    click(&mut lab.harness, ADD);
    lab.expect(&[
        "The file could not be added",
        "Look at the existing dataset.",
    ]);
    click(&mut lab.harness, "Show the existing one");
    lab.expect_none(&["The file could not be added"]);
    let row = lab.harness.get_by_role_and_label(Role::Button, "poems");
    assert!(row.is_focused());
}
