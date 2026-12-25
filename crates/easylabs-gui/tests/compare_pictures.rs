//! How the area Compare looks: pictures of its main states in English and German, light
//! and dark, wide and in the smallest window; nothing leaves the window or its pane at any
//! allowed size; every control has a name.

mod common;
mod compare_support;
mod pictures_support;

use compare_support::{MadeRun, Setup, choose, open, recipe, run};
use easylabs_i18n::Language;
use easylabs_workbench::Arrangement;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Harness, SnapshotResults};
use pictures_support::{
    LOOKS, Look, NOWHERE, SIZES, WIDE_DE, assert_every_control_named, assert_in_view,
    assert_inside, assert_no_raw_texts, resize, snap,
};

/// A loss curve of `steps` steps that falls to `last`, with a little noise that is the same
/// on every computer.
fn losses(steps: u64, last: f64, phase: f64) -> Vec<f64> {
    (1..=steps)
        .map(|at| {
            let x = at as f64;
            let wobble = ((x * 0.9 + phase).sin()) * 0.04;
            (3.2 - last) * (-x / 18.0).exp() + last + wobble
        })
        .collect()
}

/// Two variants with two seeds each: a base learning rate and a faster one.
fn runs() -> Vec<MadeRun> {
    vec![
        run("base-1", recipe(1, 0.001), &losses(80, 1.31, 0.0)),
        run("base-2", recipe(2, 0.001), &losses(80, 1.34, 1.0)),
        run("fast-1", recipe(1, 0.003), &losses(80, 1.12, 2.0)),
        run("fast-2", recipe(2, 0.003), &losses(80, 1.16, 3.0)),
    ]
}

/// The area Compare in `look`.
fn compare(test: &str, look: Look, expert: bool) -> Harness<'static, easylabs_gui::App> {
    compare_runs(test, look, expert, runs())
}

/// The area Compare in `look`, with `runs` in the project.
fn compare_runs(
    test: &str,
    look: Look,
    expert: bool,
    runs: Vec<MadeRun>,
) -> Harness<'static, easylabs_gui::App> {
    let setup = Setup {
        settings: Box::new(move |settings| {
            look.apply(settings);
            if expert {
                settings.workspace.arrangement = Arrangement::Expert;
            }
        }),
        folder: Some(NOWHERE.into()),
        ..Setup::new(runs)
    };
    let (mut harness, _core) = open(test, setup);
    resize(&mut harness, look.size);
    compare_support::wait(&mut harness);
    harness
}

/// Chooses three runs: two seeds of the base and one of the faster variant.
fn three_chosen(harness: &mut Harness<'static, easylabs_gui::App>, language: Language) {
    for run in ["base-1", "base-2", "fast-1"] {
        choose(harness, run);
    }
    compare_support::wait(harness);
    // Back to the top of the table, as a person sees it after choosing.
    let more = easylabs_gui::UiTexts::new(language)
        .unwrap()
        .text("compare.table.more");
    harness
        .get_by_role_and_label(Role::Button, &more)
        .scroll_to_me();
    harness.run();
}

#[test]
fn pictures_of_the_main_states() {
    let mut results = SnapshotResults::new();
    for look in LOOKS {
        let mut harness = compare("compare-pictures", look, false);
        three_chosen(&mut harness, look.language);
        snap(
            &mut results,
            &mut harness,
            &format!("compare_chosen_{}", look.name),
        );
    }
    let mut none = compare("compare-pictures-none", WIDE_DE, false);
    snap(&mut results, &mut none, "compare_none_wide_de");

    let mut expert = compare("compare-pictures-expert", LOOKS[0], true);
    three_chosen(&mut expert, Language::En);
    snap(&mut results, &mut expert, "compare_expert_wide_en");
}

/// While runs are compared, every run of a small project stays in view in the table, with the
/// box that chooses it, and below the table the plot with its whole legend.
#[test]
fn the_runs_of_a_small_project_and_the_legend_are_in_view_while_they_are_compared() {
    for (look, table, curves, plot) in [
        (
            LOOKS[0],
            "Run table",
            "Curves",
            "Loss curves of the selected runs",
        ),
        (
            WIDE_DE,
            "Lauftabelle",
            "Kurven",
            "Verlustkurven der gewählten Läufe",
        ),
    ] {
        let mut harness = compare("compare-in-view", look, false);
        three_chosen(&mut harness, look.language);
        for run in runs() {
            let name = run.summary.run.as_str();
            let row = harness.get_by_role_and_label(Role::CheckBox, name).rect();
            assert_in_view(&harness, table, row, name);
        }
        let drawn = harness.get_by_role_and_label(Role::Image, plot).rect();
        assert_in_view(&harness, curves, drawn, plot);
        for run in ["base-1 · ", "base-2 · ", "fast-1 · "] {
            let entry = harness
                .query_all_by_label_contains(run)
                .next()
                .expect("the legend names every chosen run");
            assert_in_view(&harness, curves, entry.rect(), run);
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
            let mut harness = compare("compare-layout", look, expert);
            for size in SIZES {
                resize(&mut harness, size);
                assert_inside(
                    &harness,
                    size,
                    &format!("Compare, none chosen, {language:?}, expert {expert}"),
                );
            }
            resize(&mut harness, look.size);
            three_chosen(&mut harness, look.language);
            for size in SIZES {
                resize(&mut harness, size);
                compare_support::wait(&mut harness);
                assert_inside(
                    &harness,
                    size,
                    &format!("Compare, three chosen, {language:?}, expert {expert}"),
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
            let mut harness = compare("compare-a11y", look, expert);
            assert_every_control_named(&harness);
            assert_no_raw_texts(&harness, &["compare."]);
            three_chosen(&mut harness, look.language);
            assert_every_control_named(&harness);
            assert_no_raw_texts(&harness, &["compare."]);
            resize(&mut harness, pictures_support::SMALLEST);
            compare_support::wait(&mut harness);
            assert_every_control_named(&harness);
        }
    }
}

/// In the smallest window the filter for the state begins a row of its own: its name and its
/// box stand on one middle line there too.
#[test]
fn the_name_of_the_state_filter_stands_beside_the_middle_of_its_box() {
    for look in LOOKS {
        // From eight runs on the search and the filters are offered.
        let mut many = runs();
        many.extend((3..=6).map(|seed| {
            let name = format!("base-{seed}");
            run(&name, recipe(seed, 0.001), &losses(80, 1.3, 4.0))
        }));
        let harness = compare_runs("compare-state-filter", look, false, many);
        let state = easylabs_gui::UiTexts::new(look.language)
            .unwrap()
            .text("compare.table.col_status");
        let field = harness.get_by_role_and_label(Role::ComboBox, &state).rect();
        let name = harness
            .query_all_by_role(Role::Label)
            .filter(|node| node.value().as_deref() == Some(state.as_str()))
            .map(|node| node.rect())
            .find(|name| name.right() <= field.left() && name.bottom() > field.top() - 1.0)
            .expect("the name stands left of its box");
        assert!(
            (name.center().y - field.center().y).abs() <= 1.0,
            "{}: the name at {name:?}, its box at {field:?}",
            look.name
        );
    }
}
