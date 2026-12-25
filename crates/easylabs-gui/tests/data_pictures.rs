//! How the area Data looks: pictures of its main states in English and German, light and
//! dark, wide and in the smallest window; nothing leaves the window or its pane at any
//! allowed size; every control has a name.

mod common;
mod data_support;
mod pictures_support;

use common::{save_settings, scratch_folder};
use data_support::{TestSource, Window, data_window, dataset, idle, pointer, text_file};
use easylabs_gui::UiTexts;
use easylabs_i18n::Language;
use easylabs_workbench::{Arrangement, DatasetUse, SplitIntegrity};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Harness, SnapshotResults};
use pictures_support::{
    LOOKS, Look, NOWHERE, SIZES, WIDE_DE, assert_every_control_named, assert_inside,
    assert_no_raw_texts, resize, snap,
};
use std::sync::Arc;

/// Short stories in two parts and recipes whose file is missing.
fn stories() -> Arc<TestSource> {
    let source = TestSource::new(vec![
        dataset(
            "stories",
            &[
                ("train", SplitIntegrity::Verified),
                ("validation", SplitIntegrity::NotChecked),
            ],
        ),
        dataset("recipes", &[("train", SplitIntegrity::Missing)]),
    ]);
    let entries = [
        "Once upon a time a fox lived at the edge of a quiet wood.",
        "The fox liked to count the stars before it went to sleep.",
        "One night a star was missing, and the fox set out to find it.",
        "It asked the owl, the river and the old oak tree.",
        "At dawn the star was back, and the fox slept until noon.",
        "A small mouse found a red button in the grass.",
        "She carried it home and used it as a table.",
        "Her friends came to dinner and admired the shiny table.",
    ];
    source.entries("stories", "train", &entries);
    source
}

/// A wide window on Data in the language and theme of `look`, with the project in a
/// folder that is the same everywhere. The file dialog gives the file "poems.txt".
fn window(
    test: &str,
    look: Look,
    source: Arc<TestSource>,
    expert: bool,
) -> Harness<'static, easylabs_gui::App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        look.apply(settings);
        if expert {
            settings.workspace.arrangement = Arrangement::Expert;
        }
    });
    let window = Window {
        file: Some(text_file(&scratch, "poems.txt", &["Roses are red."])),
        folder: Some(NOWHERE.into()),
        size: pictures_support::WIDE,
        ..Window::on(source)
    };
    data_window(&scratch, window)
}

/// The text of `key` in `language`.
fn text(language: Language, key: &str) -> String {
    UiTexts::new(language).unwrap().text(key)
}

/// Chooses the stories, and splits their first entries into words.
fn stories_with_words(harness: &mut Harness<'static, easylabs_gui::App>, language: Language) {
    pointer(harness, Role::Button, "stories");
    idle(harness);
    // Only experts see the fold of the words open.
    if harness
        .query_by_role_and_label(Role::Button, &text(language, "data.words.count"))
        .is_none()
    {
        let fold = text(language, "data.words.title");
        pointer(harness, Role::DisclosureTriangle, &fold);
    }
    let count = text(language, "data.words.count");
    let button = harness.get_by_role_and_label(Role::Button, &count);
    button.scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, &count).click();
    idle(harness);
    // Back to the top of the pane, as a person sees it after choosing.
    harness
        .get_by_role_and_label(Role::Heading, "stories")
        .scroll_to_me();
    harness.run();
}

#[test]
fn pictures_of_the_main_states() {
    let mut results = SnapshotResults::new();
    for look in LOOKS {
        let mut harness = window("data-pictures", look, stories(), false);
        stories_with_words(&mut harness, look.language);
        resize(&mut harness, look.size);
        snap(
            &mut results,
            &mut harness,
            &format!("data_main_{}", look.name),
        );
    }

    let mut empty = window(
        "data-pictures-empty",
        WIDE_DE,
        TestSource::new(Vec::new()),
        false,
    );
    snap(&mut results, &mut empty, "data_empty_wide_de");

    let mut problem = window("data-pictures-problem", WIDE_DE, stories(), false);
    pointer(&mut problem, Role::Button, "recipes");
    idle(&mut problem);
    snap(&mut results, &mut problem, "data_problem_wide_de");

    let mut expert = window("data-pictures-expert", LOOKS[0], stories(), true);
    stories_with_words(&mut expert, Language::En);
    // The lower part of the pane: the words found and the open fold of the bounds.
    let fold = text(Language::En, "data.settings.title");
    expert
        .query_all_by_label(&fold)
        .next()
        .expect("the fold of the bounds")
        .scroll_to_me();
    expert.run();
    snap(&mut results, &mut expert, "data_expert_wide_en");
}

/// The name of a value stands at the height of the button or field beside it, not above it.
#[test]
fn a_name_stands_beside_the_middle_of_its_control() {
    for look in [LOOKS[0], WIDE_DE] {
        let language = look.language;
        let mut harness = window("data-names", look, stories(), true);
        stories_with_words(&mut harness, language);
        let texts = UiTexts::new(language).unwrap();
        let checksum = texts.text("data.detail.col_checksum");
        let part = texts.text("data.part.learn");
        let copy = texts.format("data.detail.copy_checksum", &[("part", &part)]);
        let entries = texts.text("data.settings.preview_items");
        for (name, role, control) in [
            (&checksum, Role::Button, &copy),
            (&entries, Role::SpinButton, &entries),
        ] {
            let label = harness
                .query_all_by_role_and_label(Role::Label, name)
                .next()
                .expect("the value has a name");
            let control = harness.get_by_role_and_label(role, control);
            let (label, control) = (label.rect(), control.rect());
            let apart = label.center().y - control.center().y;
            assert!(apart.abs() < 2.0, "{name}: {label:?}, {control:?}");
        }
    }
}

#[test]
fn nothing_leaves_the_window_at_any_allowed_size() {
    for language in [Language::En, Language::De] {
        for expert in [false, true] {
            let look = Look {
                language,
                ..LOOKS[0]
            };
            let mut harness = window("data-layout", look, stories(), expert);
            stories_with_words(&mut harness, language);
            for size in SIZES {
                resize(&mut harness, size);
                assert_inside(
                    &harness,
                    size,
                    &format!("Data, {language:?}, expert {expert}"),
                );
            }
        }
    }
    let mut empty = window(
        "data-layout-empty",
        WIDE_DE,
        TestSource::new(Vec::new()),
        false,
    );
    for size in SIZES {
        resize(&mut empty, size);
        assert_inside(&empty, size, "Data without datasets");
    }
}

/// The form of a file that was chosen, in the list, and that of a new dataset with a part
/// for checking, in the details: both are open, fit at every size and name their controls.
#[test]
fn the_forms_of_the_part_for_checking_fit_and_name_their_controls() {
    for language in [Language::En, Language::De] {
        for expert in [false, true] {
            let look = Look {
                language,
                ..LOOKS[0]
            };
            let story = dataset("story", &[("train", SplitIntegrity::Verified)]);
            let source = TestSource::new(vec![story]);
            let mut harness = window("data-forms", look, source, expert);
            for label in ["story", &text(language, "data.hold_out.start")] {
                pointer(&mut harness, Role::Button, label);
            }
            let mut forms = vec!["data.hold_out.make"];
            // The form of a chosen file is there for experts; otherwise it is taken in at once.
            if expert {
                let add = text(language, "data.list.add_file");
                pointer(&mut harness, Role::Button, &add);
                forms.push("data.add.take");
            }
            for key in forms {
                let label = text(language, key);
                let button = harness.query_by_role_and_label(Role::Button, &label);
                assert!(button.is_some(), "{label}");
            }
            // Back to the top of the pane, as in the other states.
            harness
                .get_by_role_and_label(Role::Heading, "story")
                .scroll_to_me();
            harness.run();
            for size in SIZES {
                resize(&mut harness, size);
                let what = format!("the forms, {language:?}, expert {expert}");
                assert_inside(&harness, size, &what);
                assert_every_control_named(&harness);
                assert_no_raw_texts(&harness, &["data.", "media."]);
            }
        }
    }
}

/// The question before a dataset is removed, with everything it can say, and the reason why the
/// dataset stays while a run computes with it: both fit at every size and name their controls.
#[test]
fn the_question_before_a_dataset_is_removed_fits_and_names_its_controls() {
    let names = |start: &str| -> Vec<String> {
        (1..=7)
            .map(|at| format!("{start}-20260131-15450{at}"))
            .collect()
    };
    let asked = DatasetUse {
        running: Vec::new(),
        unfinished: names("run"),
        finished: names("run"),
        recipes: names("recipes/a_recipe_with_a_long_name"),
        kept: vec!["data/a_file_with_a_long_name_in_another_place.jsonl".to_owned()],
    };
    let refused = DatasetUse {
        running: names("run"),
        ..DatasetUse::default()
    };
    for language in [Language::En, Language::De] {
        for (used, answer) in [
            (&asked, "data.remove.now"),
            (&refused, "media.window.close"),
        ] {
            let look = Look {
                language,
                ..LOOKS[0]
            };
            let source = stories();
            source.used_by(used.clone());
            let mut harness = window("data-removal", look, source, false);
            pointer(&mut harness, Role::Button, "stories");
            pointer(
                &mut harness,
                Role::Button,
                &text(language, "data.remove.start"),
            );
            let answer = text(language, answer);
            let button = harness.query_by_role_and_label(Role::Button, &answer);
            assert!(button.is_some(), "{answer}");
            // Back to the top of the pane, as in the other states.
            harness
                .get_by_role_and_label(Role::Heading, "stories")
                .scroll_to_me();
            harness.run();
            for size in SIZES {
                resize(&mut harness, size);
                let what = format!("the question before a removal, {language:?}");
                assert_inside(&harness, size, &what);
                assert_every_control_named(&harness);
                assert_no_raw_texts(&harness, &["data.", "media."]);
            }
        }
    }
}

#[test]
fn every_control_is_named_in_every_state() {
    for language in [Language::En, Language::De] {
        let look = Look {
            language,
            ..LOOKS[0]
        };
        let mut empty = window("data-a11y-empty", look, TestSource::new(Vec::new()), false);
        assert_every_control_named(&empty);
        assert_no_raw_texts(&empty, &["data."]);
        resize(&mut empty, pictures_support::SMALLEST);
        assert_every_control_named(&empty);

        let mut harness = window("data-a11y", look, stories(), true);
        assert_every_control_named(&harness);
        stories_with_words(&mut harness, language);
        assert_every_control_named(&harness);
        assert_no_raw_texts(&harness, &["data."]);
        pointer(&mut harness, Role::Button, "recipes");
        idle(&mut harness);
        assert_every_control_named(&harness);
        assert_no_raw_texts(&harness, &["data."]);
    }
}
