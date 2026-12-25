//! A lesson whose areas the window cannot show is a preview. The window says so where it is; the
//! texts say what becomes of a task EasyLabs cannot check.

mod common;

use common::{detail, step_text};
use easylabs_learn::{Catalog, Language, Place};

#[test]
fn a_lesson_names_the_places_it_needs_and_which_of_them_are_missing() {
    let catalog = Catalog::builtin().expect("built in");
    let first = catalog.lesson("first-model").expect("lesson 1");
    assert_eq!(
        first.places(),
        [
            Place::Start,
            Place::Design,
            Place::Data,
            Place::Train,
            Place::TryOut
        ]
    );
    // A window that has built only the area Start shows every lesson as a preview.
    let only_start = |place: Place| place == Place::Start;
    for lesson in catalog.lessons() {
        assert!(
            !lesson.missing_places(only_start).is_empty(),
            "{} needs more than Start",
            lesson.id
        );
    }
    assert_eq!(
        first.missing_places(only_start),
        [Place::Design, Place::Data, Place::Train, Place::TryOut]
    );
    // Paper needs nothing from the window, and a window with every area misses nothing.
    let own_loss = catalog.lesson("own-loss").expect("lesson 5");
    assert!(!own_loss.places().contains(&Place::Paper));
    assert!(own_loss.missing_places(|_| true).is_empty());
}

#[test]
fn the_first_lesson_says_what_becomes_of_a_task_easylabs_cannot_check() {
    let catalog = Catalog::builtin().expect("built in");
    for (language, words) in [
        (
            Language::En,
            [
                "checks by itself",
                "Where it cannot, it says so",
                "by hand",
                "marked",
            ],
        ),
        (
            Language::De,
            [
                "prüft EasyLabs von selbst",
                "Wo nicht, sagt es das",
                "von Hand",
                "gekennzeichnet",
            ],
        ),
    ] {
        let areas = step_text(&catalog, "first-model", "areas", language);
        for word in words {
            assert!(areas.contains(word), "{language:?}: {word}: {areas}");
        }
    }
}

#[test]
fn components_that_do_not_ship_yet_are_not_promised() {
    // The texts say what EasyLabs cannot do so far; they announce nothing.
    let catalog = Catalog::builtin().expect("built in");
    for entry in ["npu", "cuda"] {
        for (language, word) in [(Language::En, "so far"), (Language::De, "bisher")] {
            let text = detail(&catalog, entry, language);
            assert!(text.contains(word), "{entry} {language:?}: {text}");
            assert!(!text.contains("in the settings"), "{entry}: {text}");
            assert!(!text.contains("in den Einstellungen"), "{entry}: {text}");
        }
    }
}
