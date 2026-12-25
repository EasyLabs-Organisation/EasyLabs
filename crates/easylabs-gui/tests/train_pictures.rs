//! How the area Train looks: pictures of its main states in English and German, light and
//! dark, wide and in the smallest window; nothing leaves the window or its pane at any
//! allowed size; every control has a name.

mod common;
mod pictures_support;
mod train_support;

use easylabs_gui::UiTexts;
use easylabs_i18n::Language;
use easylabs_ir::Event;
use easylabs_workbench::{CoreFailure, FakeCoreBuilder, FakeStart, JobEnd, JobMessage};
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::SnapshotResults;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use pictures_support::{
    LOOKS, Look, NOWHERE, SIZES, WIDE, WIDE_DE, assert_every_control_named, assert_in_view,
    assert_inside, assert_no_raw_texts, resize, snap,
};
use train_support::{
    Lab, Setup, checkpoint, interrupted, lab, standard, started, step, unfolded_lab,
    with_real_commands,
};

/// The text of `key` in `language`.
fn text(language: Language, key: &str) -> String {
    UiTexts::new(language).unwrap().text(key)
}

/// The area Train in `look`, with an earlier run that can go on.
fn train(test: &str, look: Look, expert: bool) -> Lab {
    let setup = Setup {
        language: look.language,
        steps: 200,
        expert,
        folder: Some(NOWHERE.into()),
        look: Some(Box::new(move |settings| look.apply(settings))),
        core: Some(Box::new(with_real_commands)),
        ..Setup::default()
    };
    let mut lab = lab(test, setup, |core, recipe| {
        let (entry, log) = interrupted("run-0", 40);
        standard(core, recipe).with_run(entry, log, Some(200))
    });
    resize(&mut lab.harness, look.size);
    lab
}

/// A loss that falls quickly first and then slowly, with a little noise that is the same
/// on every computer.
fn loss_at(step: u64) -> f64 {
    let x = step as f64;
    let wobble = ((x * 0.7).sin() + (x * 1.3).cos()) * 0.03;
    2.6 * (-x / 35.0).exp() + 0.45 + wobble
}

/// Starts a run and lets it go 120 of 200 steps, with a checkpoint at step 100.
fn running(lab: &mut Lab, language: Language) {
    lab.click(&text(language, "train.recipe.start"));
    let mut messages = vec![started("run-1", 0)];
    for at in 1..=120 {
        messages.push(step(at, loss_at(at)));
        if at == 100 {
            messages.push(checkpoint(at));
        }
    }
    lab.clock.advance(90_000);
    lab.send(0, messages);
    common::wait_until_idle(&mut lab.harness);
    // The click on Start scrolled the recipe down to it: back to its first lines. Where a small
    // window shows one pane at a time, the run has come to the front instead.
    let first = text(language, "train_data.title");
    let curve = text(language, "train.curve.title");
    match lab.harness.query_by_role_and_label(Role::Heading, &first) {
        Some(first) => first.scroll_to_me(),
        None => assert!(
            lab.harness
                .query_by_role_and_label(Role::Image, &curve)
                .is_some()
        ),
    }
    common::wait_until_idle(&mut lab.harness);
}

/// Lets the run of [`running`] do the rest of its steps.
fn finish(lab: &mut Lab) {
    let mut rest = Vec::new();
    for at in 121..=200 {
        rest.push(step(at, loss_at(at)));
    }
    rest.push(JobMessage::Event(Event::Finished {
        step: 200,
        loss: loss_at(200),
    }));
    rest.push(JobMessage::Ended(JobEnd::Finished));
    lab.send(0, rest);
    common::wait_until_idle(&mut lab.harness);
}

#[test]
fn pictures_of_the_main_states() {
    let mut results = SnapshotResults::new();
    for look in LOOKS {
        let mut lab = train("train-pictures", look, false);
        running(&mut lab, look.language);
        snap(
            &mut results,
            &mut lab.harness,
            &format!("train_running_{}", look.name),
        );
    }

    let mut ready = train("train-pictures-ready", WIDE_DE, false);
    snap(&mut results, &mut ready.harness, "train_ready_wide_de");

    let mut finished = train("train-pictures-finished", WIDE_DE, false);
    running(&mut finished, Language::De);
    finish(&mut finished);
    snap(
        &mut results,
        &mut finished.harness,
        "train_finished_wide_de",
    );

    let mut expert = train("train-pictures-expert", LOOKS[0], true);
    running(&mut expert, Language::En);
    // The expert view opens the folds: show the more settings of the recipe and how the
    // curve is drawn.
    for label in ["Dataset file", "Logarithmic loss axis"] {
        expert
            .harness
            .get_all_by_label(label)
            .next()
            .expect("the expert view shows the setting")
            .scroll_to_me();
        common::wait_until_idle(&mut expert.harness);
    }
    snap(&mut results, &mut expert.harness, "train_expert_wide_en");
}

/// Fails unless the curve of the run on screen and the button `button` above it are in view as
/// a whole, and what the loss means stands below both.
#[track_caller]
fn assert_curve_in_view(lab: &Lab, language: Language, button: &str, what: &str) {
    let title = text(language, "train.curve.title");
    let curve = lab.harness.get_by_role_and_label(Role::Image, &title);
    let button = text(language, button);
    let button = lab.harness.get_by_role_and_label(Role::Button, &button);
    assert_in_view(&lab.harness, &title, curve.rect(), what);
    assert_in_view(&lab.harness, &title, button.rect(), what);
    assert!(button.rect().bottom() <= curve.rect().top(), "{what}");
    let meaning = text(language, "train.loss_note.meaning");
    let meaning = lab
        .harness
        .query_all_by_label_contains(&meaning)
        .next()
        .expect("what the loss means is said");
    assert!(curve.rect().bottom() <= meaning.rect().top(), "{what}");
}

/// The curve is why a person looks at a run: in a window of a common size all of it is in view
/// without scrolling, with the buttons of the run above it. What explains the run stands below.
#[test]
fn the_curve_of_a_run_is_in_view_before_its_explanations() {
    for look in [LOOKS[0], WIDE_DE] {
        let language = look.language;
        let mut lab = train("train-curve-in-view", look, false);
        running(&mut lab, language);
        for size in [WIDE, vec2(1024.0, 700.0)] {
            resize(&mut lab.harness, size);
            let what = format!("running, {language:?}, {size:?}");
            assert_curve_in_view(&lab, language, "train.run.pause", &what);
        }
        finish(&mut lab);
        for size in [WIDE, vec2(1024.0, 700.0)] {
            resize(&mut lab.harness, size);
            let what = format!("finished, {language:?}, {size:?}");
            assert_curve_in_view(&lab, language, "train.run.evaluate", &what);
        }
    }
}

/// The pane of the runs is low: what stands above the list leaves the runs their room.
#[test]
fn both_runs_of_a_project_are_in_view_with_what_can_be_done_with_them() {
    for (look, pane) in [(LOOKS[0], "Runs"), (WIDE_DE, "Läufe")] {
        let mut lab = train("train-runs-in-view", look, false);
        running(&mut lab, look.language);
        finish(&mut lab);
        let texts = UiTexts::new(look.language).unwrap();
        let go_on = texts.format("train.runs.resume", &[("run", "run-0")]);
        let button = lab.harness.get_by_role_and_label(Role::Button, &go_on);
        assert_in_view(&lab.harness, pane, button.rect(), &go_on);
    }
}

/// One button stands below the recipe and does not move: the key that starts a run is told where
/// it is pointed at and to assistive technology, and the recipe is offered to be saved, beside it,
/// only once it has something to save.
#[test]
fn the_start_button_stands_alone_until_the_recipe_has_something_to_save() {
    for (look, words) in [(LOOKS[0], "Shortcut: "), (WIDE_DE, "Tastenkürzel: ")] {
        let mut lab = train("train-start-alone", look, false);
        let start = text(look.language, "train.recipe.start");
        let save = text(look.language, "train.recipe.save");
        for size in [WIDE, vec2(1024.0, 700.0)] {
            resize(&mut lab.harness, size);
            let button = lab.harness.get_by_role_and_label(Role::Button, &start);
            let told = button.accesskit_node().description().unwrap_or_default();
            assert!(told.starts_with(words), "{told}");
            assert!(!lab.shows(words), "{size:?}: the key takes no line");
            assert!(!lab.shows(&save), "{size:?}: there is nothing to save");
        }
        resize(&mut lab.harness, WIDE);
        let place = |lab: &Lab, label: &str| {
            let button = lab.harness.get_by_role_and_label(Role::Button, label);
            assert!(!button.accesskit_node().is_disabled(), "{label}");
            button.rect()
        };
        let before = place(&lab, &start);
        change_steps(&mut lab, look.language);
        let (now, beside) = (place(&lab, &start), place(&lab, &save));
        assert_eq!(now, before, "the start button moved");
        assert!(beside.left() >= now.right() && beside.top() < now.bottom());
        lab.click(&save);
        assert!(!lab.shows(&save), "it is saved");
        assert_eq!(place(&lab, &start), before);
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
            let mut lab = train("train-layout", look, expert);
            for size in SIZES {
                resize(&mut lab.harness, size);
                assert_inside(
                    &lab.harness,
                    size,
                    &format!("Train ready, {language:?}, expert {expert}"),
                );
            }
            resize(&mut lab.harness, look.size);
            running(&mut lab, language);
            for size in SIZES {
                resize(&mut lab.harness, size);
                assert_inside(
                    &lab.harness,
                    size,
                    &format!("Train running, {language:?}, expert {expert}"),
                );
            }
        }
    }
}

#[test]
fn every_control_is_named_in_every_state() {
    for language in [Language::En, Language::De] {
        for expert in [false, true] {
            let look = Look {
                language,
                ..LOOKS[0]
            };
            let mut lab = train("train-a11y", look, expert);
            assert_every_control_named(&lab.harness);
            assert_no_raw_texts(&lab.harness, &["train."]);
            running(&mut lab, language);
            assert_every_control_named(&lab.harness);
            assert_no_raw_texts(&lab.harness, &["train."]);
            resize(&mut lab.harness, pictures_support::SMALLEST);
            assert_every_control_named(&lab.harness);
        }
    }
}

/// Changes the steps of the recipe.
fn change_steps(lab: &mut Lab, language: Language) {
    let steps = text(language, "train.field.steps");
    lab.harness
        .get_by_role_and_label(Role::TextInput, &steps)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, &steps)
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, &steps)
        .type_text("77");
    lab.harness.run();
    lab.harness.key_press(Key::Tab);
    common::wait_until_idle(&mut lab.harness);
}

/// Changes the steps of the recipe and saves it, after `before` changed what the save meets.
/// Then the card with the title at `card` is in view.
fn save_changed_recipe(lab: &mut Lab, language: Language, card: &str, before: impl FnOnce(&Lab)) {
    change_steps(lab, language);
    before(lab);
    lab.click(&text(language, "train.recipe.save"));
    // The card stands at the top of the recipe.
    lab.harness
        .get_by_role_and_label(Role::Group, &text(language, card))
        .scroll_to_me();
    common::wait_until_idle(&mut lab.harness);
}

#[test]
fn pictures_of_a_recipe_that_was_not_saved() {
    let mut results = SnapshotResults::new();
    for look in [LOOKS[0], WIDE_DE] {
        let mut changed = train("train-pictures-recipe-changed", look, false);
        let card = "train.recipe.changed_title";
        save_changed_recipe(&mut changed, look.language, card, |lab| {
            lab.source.recipes.lock().unwrap().insert(
                train_support::RECIPE_FILE.to_owned(),
                train_support::recipe(5),
            );
        });
        snap(
            &mut results,
            &mut changed.harness,
            &format!("train_recipe_changed_{}", look.name),
        );

        let mut failed = train("train-pictures-recipe-failed", look, false);
        let card = "train.recipe.failed_title";
        save_changed_recipe(&mut failed, look.language, card, |lab| {
            *lab.source.save_failure.lock().unwrap() =
                Some(CoreFailure::other("EL-IR-223", "the disk is full"));
        });
        snap(
            &mut results,
            &mut failed.harness,
            &format!("train_recipe_failed_{}", look.name),
        );
    }
}

/// What is folded in the recipe until somebody opens it, opened by hand.
#[test]
fn pictures_of_the_unfolded_choices() {
    let mut results = SnapshotResults::new();
    for look in [LOOKS[0], WIDE_DE] {
        let setup = Setup {
            language: look.language,
            steps: 200,
            folder: Some(NOWHERE.into()),
            look: Some(Box::new(move |settings| look.apply(settings))),
            core: Some(Box::new(|core: FakeCoreBuilder| {
                with_real_commands(core).fake_start(FakeStart {
                    choices: Some(Vec::new()),
                    ..FakeStart::default()
                })
            })),
            ..Setup::default()
        };
        let mut lab = unfolded_lab("train-pictures-unfolded", setup, standard);
        resize(&mut lab.harness, look.size);
        snap(
            &mut results,
            &mut lab.harness,
            &format!("train_unfolded_{}", look.name),
        );
    }
}
