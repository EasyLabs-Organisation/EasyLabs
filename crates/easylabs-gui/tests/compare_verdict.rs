//! The honesty of the area Compare, end to end: no winner without the footing for one, the
//! design asked for when seeds are shared, values that are not numbers shown as such and
//! kept out of the statistics, smoothing marked, and what the core cannot hand out yet
//! said plainly.

mod common;
mod compare_support;

use compare_support::{
    MadeRun, OTHER_SHA, Setup, choose, graph, open, open_details, other_graph, recipe, run,
    run_with, shows, variant, without_seconds,
};
use easylabs_api::{BlockKind, BlockSpec, GradientCheck};
use easylabs_egui_kit::testing::{assert_idle, assert_named};
use easylabs_gui::areas::{CompareArea, KnownRunGraphs};
use easylabs_ir::{BlockId, BlockSource, Graph, LoraSpec, LoraTarget, StartWeights};
use easylabs_workbench::{Acceptance, Arrangement, BlockInfo, RunId};
use egui::accesskit::Role;
use egui::{Key, Rect};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;

/// Chooses the runs and opens how sure the result is, where the statistics stand.
fn choose_all(harness: &mut egui_kittest::Harness<'_, easylabs_gui::App>, names: &[&str]) {
    for name in names {
        choose(harness, name);
    }
    open_details(harness);
}

const SIX: [&str; 6] = ["a-1", "a-2", "a-3", "b-1", "b-2", "b-3"];

/// Two variants with the same seeds 1, 2 and 3. Their runs differ pair by pair by about one,
/// but not by exactly the same amount.
fn two_variants() -> Vec<compare_support::MadeRun> {
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    runs.extend(variant("b", 0.003, &[2.0, 2.2, 1.95]));
    runs
}

/// Opens the settings of the statistics, where how runs with the same seed hang together can
/// be said.
fn open_advanced(harness: &mut egui_kittest::Harness<'_, easylabs_gui::App>) {
    let title = "Advanced: settings of the statistics";
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, title)
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, title)
        .click();
    compare_support::wait(harness);
}

#[test]
fn the_same_seeds_count_as_pairs_without_a_question() {
    let (mut harness, _core) = open("verdict-design", Setup::new(two_variants()));
    choose_all(&mut harness, &SIX);
    assert!(shows(&harness, "Variant A: a-1, a-2, a-3 (seeds 1, 2, 3)"));
    assert!(shows(
        &harness,
        "Variant A has the lower loss, by more than the spread between seeds (0.1323)."
    ));
    assert!(shows(
        &harness,
        "Both variants have the same seeds, so each run was compared with its partner."
    ));
    assert!(!shows(
        &harness,
        "Do runs with the same seed belong together in pairs?"
    ));
    // Who sees it otherwise says so in the settings of the statistics.
    open_advanced(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, "Nothing to do with each other (Welch test)")
        .click();
    compare_support::wait(&mut harness);
    assert!(shows(
        &harness,
        "Welch interval for the difference of the means"
    ));
    assert!(!shows(
        &harness,
        "so each run was compared with its partner"
    ));
    assert_idle(&mut harness);
    assert_named(&harness);
}

/// The result names the variant by what sets it apart, without any further click.
#[test]
fn the_better_variant_is_named_by_its_setting() {
    let (mut harness, _core) = open("verdict-named", Setup::new(two_variants()));
    for name in SIX {
        choose(&mut harness, name);
    }
    assert!(shows(&harness, "Learning rate 0.001 does better"));
}

/// The green line and the table below it have the numbers of one computation: the gap lies
/// between the means, and how far runs of one variant lie apart between their lowest and their
/// highest. The numbers of a column have as many digits as each other, and the table keeps its
/// form beside the curves.
#[test]
fn the_card_says_the_numbers_behind_the_better_variant() {
    let (mut harness, _core) = open("verdict-numbers", Setup::new(two_variants()));
    for name in SIX {
        choose(&mut harness, name);
    }
    assert!(shows(
        &harness,
        "The gap is larger than the variation between runs. It is 1.05. Runs of the same variant \
         differ by at most 0.25."
    ));
    for said in [
        "Mean loss at the end",
        "Lowest to highest",
        "Runs",
        "1.0000",
        "0.9000 to 1.1000",
        "2.0500",
        "1.9500 to 2.2000",
    ] {
        let shown = harness.query_all_by_label(said).next();
        assert!(shown.is_some(), "“{said}” is shown");
    }
    // The table of the runs has a column of that name too, higher up.
    let lines = |title: &str| -> Vec<Rect> {
        let titles = harness.query_all_by_label(title);
        titles.map(|title| title.rect()).collect()
    };
    let titles = lines("Mean loss at the end")[0].y_range();
    let mut variants = lines("Variant").into_iter();
    assert!(variants.any(|title| titles.contains(title.center().y)));
    // Which rule decides is one sentence, behind the question how sure this is.
    let rule = "One variant is called better than another only when both have at least 3 runs, \
                the gap is larger than the larger of their two standard deviations, and its \
                interval at 95% confidence leaves out 0.";
    assert!(!shows(&harness, rule));
    open_details(&mut harness);
    assert!(shows(&harness, rule));
}

/// A run that stopped early has no loss at the end of the others: all are read at the last step
/// every run has, and the title of the column says which one.
#[test]
fn the_mean_names_its_step_where_a_run_stopped_early() {
    let mut runs = two_variants();
    // It started and made three of its four steps.
    runs[0].log.events.truncate(4);
    let (mut harness, _core) = open("verdict-stopped-early", Setup::new(runs));
    for name in SIX {
        choose(&mut harness, name);
    }
    let shown = |title: &str| harness.query_all_by_label(title).next().is_some();
    assert!(shown("Mean loss at step 3"));
    assert!(!shown("Mean loss at the end"));
}

#[test]
fn the_design_can_be_stated_by_keyboard() {
    let (mut harness, _core) = open("verdict-design-keys", Setup::new(two_variants()));
    choose_all(&mut harness, &SIX);
    open_advanced(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, "Nothing to do with each other (Welch test)")
        .focus();
    harness.key_press(Key::Enter);
    compare_support::wait(&mut harness);
    assert!(shows(
        &harness,
        "Welch interval for the difference of the means"
    ));
    harness
        .get_by_role_and_label(Role::Button, "Two and two belong together (paired t-test)")
        .focus();
    harness.key_press(Key::Enter);
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "paired t interval of the differences"));
    assert!(shows(&harness, "Pairs by seed used: 3"));
    // The interval is about the pairs: their means are named next to it.
    assert!(shows(
        &harness,
        "Over the 3 pairs with the same seed, which the interval is about"
    ));
}

#[test]
fn one_run_per_variant_never_names_a_winner() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(2, 0.003), &[4.0, 3.0, 2.0, 0.1]),
    ];
    let (mut harness, _core) = open("verdict-single", Setup::new(runs));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(&harness, "Only partly comparable"));
    assert!(shows(&harness, "A variant has only one run."));
    assert!(shows(
        &harness,
        "each variant needs at least 3 runs with different seeds."
    ));
    assert!(!shows(&harness, "has the lower loss"));
    // The observed difference is shown next to it, without a verdict.
    assert!(shows(&harness, "Observed: B minus A = -0.9"));
}

/// Three variants, each trained twice with the same seed: nothing can be said about them. The
/// result does not claim that they hardly differ.
#[test]
fn more_than_two_variants_that_cannot_be_judged_are_not_decided() {
    let runs = [("a", 0.001), ("b", 0.003), ("c", 0.01)]
        .into_iter()
        .flat_map(|(name, lr)| {
            [1, 2].map(|number| {
                let id = format!("{name}-{number}");
                run(&id, recipe(1, lr), &[4.0, 3.0, 2.0, 1.0])
            })
        })
        .collect();
    let (mut harness, _core) = open("verdict-three-open", Setup::new(runs));
    for name in ["a-1", "a-2", "b-1", "b-2", "c-1", "c-2"] {
        choose(&mut harness, name);
    }
    assert!(shows(&harness, "Not decided yet"));
    assert!(shows(
        &harness,
        "Not established: two runs of variant A have the same seed"
    ));
    assert!(!shows(&harness, "No clear difference"));
}

/// A run that is there twice keeps its variant from a verdict, however many others come. The card
/// names the one to untick, for two variants and for more of them, and it goes on from there.
#[test]
fn the_card_names_the_run_to_untick_where_one_is_there_twice() {
    for names in [
        &["a-1", "again", "b-1"][..],
        &["a-1", "again", "b-1", "c-1"][..],
    ] {
        let runs = vec![
            run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            run("again", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            run("b-1", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5]),
            run("c-1", recipe(1, 0.01), &[4.0, 3.0, 2.0, 0.5]),
        ];
        let test = format!("verdict-twice-{}", names.len());
        let (mut harness, _core) = open(&test, Setup::new(runs));
        for name in names {
            choose(&mut harness, name);
        }
        assert!(shows(&harness, "Not decided yet"), "{names:?}");
        assert!(shows(&harness, "Untick here: a-1."), "{names:?}");
        choose(&mut harness, "a-1");
        assert!(!shows(&harness, "Untick here"), "{names:?}");
        harness.get_by_role_and_label(Role::Button, "Start the missing runs");
    }
}

/// Two runs with the same seed, as a person compares them first: which test to use is not
/// asked, because no answer could lead to a verdict yet.
#[test]
fn the_test_is_asked_for_only_once_every_variant_has_enough_runs() {
    let question = "Do runs with the same seed belong together in pairs?";
    let (mut harness, _core) = open("verdict-not-asked", Setup::new(two_variants()));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(!shows(&harness, question));
    assert!(!shows(
        &harness,
        "Nothing to do with each other (Welch test)"
    ));
    assert!(shows(&harness, "One run per variant proves nothing"));
    choose_all(&mut harness, &["a-2", "a-3", "b-2"]);
    open_advanced(&mut harness);
    assert!(!shows(&harness, question), "variant B still lacks a run");
    choose_all(&mut harness, &["b-3"]);
    assert!(shows(&harness, question));
    assert!(!shows(&harness, "One run per variant proves nothing"));
}

#[test]
fn runs_on_other_data_are_not_directly_comparable() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run_with("b-1", recipe(2, 0.001), &[4.0, 3.0, 2.0, 0.5], |manifest| {
            manifest.dataset_sha256 = OTHER_SHA.into();
        }),
    ];
    let (mut harness, _core) = open("verdict-data", Setup::new(runs));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(&harness, "Not directly comparable"));
    assert!(shows(
        &harness,
        "Variants A and B were trained on different data."
    ));
    assert!(shows(&harness, "No numbers"));
    assert!(!shows(&harness, "has the lower loss"));
}

#[test]
fn a_value_that_is_not_a_number_is_shown_as_such_and_kept_out_of_the_statistics() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(2, 0.003), &[4.0, 3.0, 2.0, f64::NAN]),
    ];
    let (mut harness, _core) = open("verdict-nan", Setup::new(runs));
    choose_all(&mut harness, &["a-1", "b-1"]);
    // The last loss of b-1 is NaN, and it says so instead of showing a number.
    assert!(shows(&harness, "NaN (not a number)"));
    assert!(shows(
        &harness,
        "Values that are not a number or infinite: 1."
    ));
    assert!(shows(
        &harness,
        "Losses that are not a number or infinite: b-1."
    ));
    assert!(shows(&harness, "The files of run b-1 do not hold together"));
    assert!(!shows(&harness, "has the lower loss"));
    assert_idle(&mut harness);
}

#[test]
fn without_the_graph_of_a_run_the_statistics_say_they_are_not_available_yet() {
    let mut setup = Setup::new(two_variants());
    setup.graphs_known = false;
    setup.core = Box::new(|core| core.set_project_graph(other_graph()));
    let (mut harness, _core) = open("verdict-no-graph", setup);
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(&harness, "The statistics are not available yet"));
    assert!(shows(
        &harness,
        "Graph of a-1: not available. The run holds no copy of its graph, and the graph file of the project has changed since the run"
    ));
    // The curves and the settings are shown all the same.
    assert!(shows(
        &harness,
        "A · Learning rate 0.001 · Seed 1 · a-1 · solid line, circles"
    ));
    assert!(shows(&harness, "Learning rate (lr)"));
}

/// With one run of each there is no winner, and the card says at once what is missing; the
/// statistics need no look for that.
#[test]
fn the_card_says_what_is_open_and_what_it_was_measured_on() {
    let (mut harness, _core) = open("verdict-card", Setup::new(two_variants()));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    assert!(shows(&harness, "Not decided yet"));
    assert!(shows(
        &harness,
        "With 3 runs per variant you will know more."
    ));
    assert!(shows(&harness, "Measured on the training data."));
    assert!(!shows(&harness, "What the statistics say"));
    // What gets the missing runs stands first; the check stays beside it.
    for button in ["Start the missing runs", "Check on unseen data"] {
        harness.get_by_role_and_label(Role::Button, button);
    }
}

#[test]
fn the_card_says_why_runs_on_other_data_cannot_be_compared() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run_with("b-1", recipe(2, 0.001), &[4.0, 3.0, 2.0, 0.5], |manifest| {
            manifest.dataset_sha256 = OTHER_SHA.into();
        }),
    ];
    let (mut harness, _core) = open("verdict-card-data", Setup::new(runs));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    assert!(shows(&harness, "Not directly comparable"));
    assert!(shows(&harness, "The runs were trained on different data"));
    assert!(!shows(&harness, "What the statistics say"));
}

#[test]
fn the_graph_file_of_the_project_is_used_only_with_the_fingerprint_the_run_pins() {
    let mut setup = Setup::new(two_variants());
    setup.graphs_known = false;
    let (mut harness, _core) = open("verdict-project-graph", setup);
    choose_all(&mut harness, &SIX);
    // The fake core holds no graph file, so the graph cannot be had at all.
    assert!(shows(&harness, "The statistics are not available yet"));
    assert!(shows(
        &harness,
        "the graph file of the project could not be read"
    ));
}

#[test]
fn smoothing_is_for_experts_and_always_marked() {
    let mut setup = Setup::new(two_variants());
    setup.settings = Box::new(|settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let (mut harness, _core) = open("verdict-smoothing", setup);
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(!shows(&harness, "Smoothed curves"));
    harness
        .get_by_role_and_label(Role::Button, "Exponential")
        .click();
    compare_support::wait(&mut harness);
    assert!(shows(
        &harness,
        "Smoothed curves (exponential, span 10 measured points)."
    ));
    assert!(shows(
        &harness,
        "Smoothed: exponential, span 10 measured points"
    ));
    assert!(shows(
        &harness,
        "The verdict always uses the losses as they are."
    ));
    assert_idle(&mut harness);
}

#[test]
fn the_simple_view_keeps_the_axis_and_the_smoothing_folded_away() {
    let (mut harness, _core) = open("verdict-simple", Setup::new(two_variants()));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Exponential")
            .is_none()
    );
    let fold = "Display: axis and smoothing";
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, fold)
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, fold)
        .click();
    compare_support::wait(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Exponential");
    harness.get_by_role_and_label(Role::Button, "Logarithmic");
}

#[test]
fn block_sources_are_said_to_be_compared_by_checksum_only() {
    let (mut harness, _core) = open("verdict-sources", Setup::new(two_variants()));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(
        &harness,
        "the table says that a source changed, not which lines did"
    ));
}

/// A block the window knows, called `title`.
fn known(id: &str, kind: BlockKind, title: &str) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec::native(id, kind, title, "A block."),
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

/// The run `name` with the optimizer `id`.
fn optimized(name: &str, id: &str) -> MadeRun {
    let mut recipe = recipe(1, 0.001);
    recipe.optimizer.id = BlockId::new(id);
    run(name, recipe, &[4.0, 3.0, 2.0, 1.0])
}

/// What the window says over the text `text`, also to a screen reader.
#[track_caller]
fn said_over(harness: &egui_kittest::Harness<'_, easylabs_gui::App>, text: &str) -> Option<String> {
    let shown = harness.query_all_by_label(text).next();
    let shown = shown.unwrap_or_else(|| panic!("“{text}” is not shown"));
    shown.accesskit_node().description()
}

/// What sets the runs apart is said as the recipe says it: a block by its title. The id, which
/// is what the file has, shows over it. A block nobody knows any more is called by its id.
#[test]
fn a_block_is_called_by_its_title_with_its_id_over_it() {
    let runs = vec![
        optimized("a-1", "std.adamw"),
        optimized("b-1", "std.sgd"),
        optimized("c-1", "my.gone"),
    ];
    let mut setup = Setup::new(runs);
    setup.core = Box::new(|core| {
        core.set_blocks(vec![
            known("std.adamw", BlockKind::Optimizer, "AdamW"),
            known("std.sgd", BlockKind::Optimizer, "SGD"),
        ]);
    });
    let (mut harness, _core) = open("verdict-block-titles", setup);
    choose_all(&mut harness, &["a-1", "b-1", "c-1"]);
    for (called, over) in [
        ("AdamW", Some("std.adamw")),
        ("SGD", Some("std.sgd")),
        ("my.gone", None),
    ] {
        assert_eq!(said_over(&harness, called).as_deref(), over, "{called}");
        // The names of the variants say it as well.
        let variant = format!("Optimizer {called}");
        assert!(shows(&harness, &variant), "“{variant}” is shown");
    }
    assert!(!shows(&harness, "std."));
}

/// Without their ids nothing would tell these two runs apart.
#[test]
fn two_blocks_of_one_title_are_told_apart_by_their_ids() {
    let runs = vec![optimized("a-1", "std.sgd"), optimized("b-1", "my.sgd")];
    let mut setup = Setup::new(runs);
    setup.core = Box::new(|core| {
        core.set_blocks(vec![
            known("std.sgd", BlockKind::Optimizer, "SGD"),
            known("my.sgd", BlockKind::Optimizer, "SGD"),
        ]);
    });
    let (mut harness, _core) = open("verdict-one-title", setup);
    choose_all(&mut harness, &["a-1", "b-1"]);
    for called in ["SGD (std.sgd)", "SGD (my.sgd)"] {
        said_over(&harness, called);
        let variant = format!("Optimizer {called}");
        assert!(shows(&harness, &variant), "“{variant}” is shown");
    }
}

/// The block an adapter is limited to, the sources of blocks and the lines about the graphs say
/// titles as well; over each stands the same with the ids of the files.
#[test]
fn adapters_sources_and_graphs_name_blocks_by_their_titles() {
    // The other graph embeds with a block of its own, and its last node has another name.
    let text = String::from_utf8(graph().to_json().unwrap()).unwrap();
    let text = text.replace("std.embedding", "my.embedding");
    let changed = Graph::from_json(text.replace("\"head\"", "\"top\"").as_bytes()).unwrap();
    let mut adapted = recipe(1, 0.001);
    adapted.adapter = Some(LoraSpec {
        rank: 4,
        alpha: 8.0,
        targets: vec![LoraTarget {
            tensor: "*/weight".to_owned(),
            block: Some(BlockId::new("std.head")),
        }],
    });
    let losses = [4.0, 3.0, 2.0, 1.0];
    let fingerprint = changed.fingerprint().unwrap();
    let second = run_with("b-1", adapted, &losses, |manifest| {
        manifest.graph_sha256 = fingerprint;
        manifest.blocks = vec![BlockSource {
            id: BlockId::new("my.embedding"),
            file: "blocks/my.embedding.block.json".to_owned(),
            sha256: OTHER_SHA.to_owned(),
        }];
    });
    let mut setup = Setup::new(vec![run("a-1", recipe(1, 0.001), &losses), second]);
    setup.core = Box::new(|core| {
        core.set_blocks(vec![
            known("std.embedding", BlockKind::Layer, "Embedding"),
            known("my.embedding", BlockKind::Layer, "Wide embedding"),
            known("std.head", BlockKind::Layer, "Output head"),
        ]);
    });
    let graphs = Arc::new(KnownRunGraphs::new());
    graphs.insert(RunId::new("a-1"), graph());
    graphs.insert(RunId::new("b-1"), changed);
    setup.area = Box::new(|_| CompareArea::with_graphs(graphs).with_empty_choice());
    let (mut harness, _core) = open("verdict-titles-of-graphs", setup);
    choose_all(&mut harness, &["a-1", "b-1"]);
    for (said, over) in [
        ("*/weight (Output head)", "*/weight (std.head)"),
        (
            "Source of block Wide embedding",
            "Source of block my.embedding",
        ),
        (
            "Block emb: Embedding becomes Wide embedding.",
            "Block emb: std.embedding becomes my.embedding.",
        ),
        (
            "Block top (Output head) was added.",
            "Block top (std.head) was added.",
        ),
        (
            "Block head (Output head) was removed.",
            "Block head (std.head) was removed.",
        ),
    ] {
        assert_eq!(said_over(&harness, said).as_deref(), Some(over));
    }
    // With every setting on show, a sign stands before those that differ.
    let equal = "Hide settings that are the same in every run";
    harness
        .get_by_role_and_label(Role::CheckBox, equal)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::CheckBox, equal).click();
    compare_support::wait(&mut harness);
    assert_eq!(
        said_over(&harness, "Source of block Wide embedding (differs)").as_deref(),
        Some("Source of block my.embedding")
    );
}

#[test]
fn runs_of_one_minute_are_told_apart_where_their_graphs_are_listed() {
    let runs = vec![
        run(
            "run-20261223-015105",
            recipe(1, 0.001),
            &[4.0, 3.0, 2.0, 1.0],
        ),
        run(
            "run-20261223-015148",
            recipe(2, 0.001),
            &[4.0, 3.0, 2.0, 0.9],
        ),
    ];
    let (mut harness, _core) = open("verdict-one-minute", Setup::new(runs));
    let (first, second) = ("Run of 23 Dec, 01:51:05", "Run of 23 Dec, 01:51:48");
    for name in [first, second] {
        choose(&mut harness, name);
    }
    for name in [first, second] {
        let source = format!("Graph of {name}: the copy kept with the run.");
        assert!(shows(&harness, &source), "“{source}” is shown");
    }
    let same = format!("{second} has the same graph as the first run.");
    assert!(shows(&harness, &same), "“{same}” is shown");
}

/// The run of 01:51:05 is chosen and the one of 01:51:48 is not: every pane still calls it as the
/// table does, where both stand.
#[test]
fn a_run_is_called_in_every_pane_as_in_the_table() {
    let (one, other) = ("run-20261223-015105", "run-20261223-015148");
    let mut after = recipe(3, 0.003);
    after.start = Some(StartWeights::Run {
        run: one.to_owned(),
        step: None,
    });
    let runs = vec![
        run(one, recipe(1, 0.001), &[4.0, f64::NAN, 2.0, 1.0]),
        run(other, recipe(2, 0.001), &[4.0, 3.0, 2.0, 0.9]),
        run("run-20261224-080000", after, &[4.0, 3.0, 2.0, 0.8]),
    ];
    let (mut harness, _core) = open("verdict-as-in-table", Setup::new(runs));
    let called = "Run of 23 Dec, 01:51:05";
    choose_all(&mut harness, &[called, "Run of 24 Dec, 08:00"]);
    for said in [
        // The legend, the curve in words, the findings, the variants and the graphs.
        format!("{called} · "),
        format!("Losses that are not a number or infinite: {called}."),
        format!("Variant A: {called} (seed 1)"),
        format!("Graph of {called}: the copy kept with the run."),
    ] {
        assert!(shows(&harness, &said), "“{said}” is shown");
    }
    // What the other run started from, in the table of settings and in the name of its variant.
    assert_eq!(without_seconds(&harness, "23 Dec, 01:51"), [""; 0]);
}

/// A run that cannot be read is called as in the table in its card too.
#[test]
fn the_card_of_a_run_that_cannot_be_loaded_calls_it_as_in_the_table() {
    let runs = [
        "run-20261223-015105",
        "run-20261223-015148",
        "run-20261224-080000",
    ]
    .iter()
    .zip(1..)
    .map(|(name, seed)| run(name, recipe(seed, 0.001), &[4.0, 3.0]))
    .collect();
    let mut setup = Setup::new(runs);
    setup.core = Box::new(|core| core.lose("run-20261223-015105"));
    let (mut harness, _core) = open("verdict-lost-as-in-table", setup);
    choose_all(
        &mut harness,
        &["Run of 23 Dec, 01:51:05", "Run of 24 Dec, 08:00"],
    );
    for said in [
        "Run of 23 Dec, 01:51:05 could not be loaded",
        "Not loaded: Run of 23 Dec, 01:51:05.",
    ] {
        assert!(shows(&harness, said), "“{said}” is shown");
    }
    assert_eq!(without_seconds(&harness, "23 Dec, 01:51"), [""; 0]);
}

#[test]
fn a_run_that_cannot_be_read_is_never_said_to_be_comparable() {
    let mut setup = Setup::new(two_variants());
    setup.core = Box::new(|core| core.lose("a-1"));
    let (mut harness, _core) = open("verdict-lost-run", setup);
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(&harness, "Run a-1 could not be loaded"));
    assert!(!shows(
        &harness,
        "Nothing was found that keeps these runs apart"
    ));
    assert!(shows(&harness, "Only partly comparable"));
    assert!(shows(&harness, "Not loaded: a-1."));
    // What holds for the one run that is left is not said of both.
    assert!(!shows(
        &harness,
        "Every setting is the same in all selected runs"
    ));
    assert!(shows(
        &harness,
        "Every setting is the same in the runs that could be loaded. Loaded: b-1."
    ));
}

#[test]
fn settings_that_are_the_same_can_be_shown() {
    let (mut harness, _core) = open("verdict-equal", Setup::new(two_variants()));
    choose_all(&mut harness, &["a-1", "b-1"]);
    assert!(shows(
        &harness,
        "Settings hidden because they are the same in every run:"
    ));
    assert!(!shows(&harness, "Batch size"));
    // The check box sits low in its pane: bring it into view before the click.
    harness
        .get_by_role_and_label(
            Role::CheckBox,
            "Hide settings that are the same in every run",
        )
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(
            Role::CheckBox,
            "Hide settings that are the same in every run",
        )
        .click();
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "Batch size"));
}

#[test]
fn a_final_loss_is_said_to_be_read_at_the_last_common_step() {
    let (mut harness, _core) = open("verdict-read-at", Setup::new(two_variants()));
    choose_all(&mut harness, &SIX);
    assert!(shows(&harness, "the last one all runs have"));
    assert!(!shows(&harness, "read at the steps"));
}

/// Next to every verdict stands that it is about the training loss, whether explanations
/// are switched on or not: a lower one does not make a better model on new data.
#[test]
fn a_verdict_says_that_its_losses_are_training_losses() {
    for explanations in [true, false] {
        let mut setup = Setup::new(two_variants());
        setup.settings = Box::new(move |settings| {
            settings.workspace.explanations = explanations;
        });
        let (mut harness, _core) = open("verdict-training-loss", setup);
        choose_all(&mut harness, &SIX);
        assert!(shows(&harness, "The losses here are training losses"));
        assert!(shows(&harness, "They say nothing about unseen data"));
    }
}

/// The window and the report it copies follow one rule: where the difference is not larger
/// than the spread between seeds, neither names a variant better.
#[test]
fn the_copied_report_names_no_winner_where_the_window_names_none() {
    // The pairs differ by about 0.5 each, the seeds of a variant by 2.
    let mut runs = variant("a", 0.001, &[1.0, 3.0, 5.0]);
    runs.extend(variant("b", 0.003, &[1.5, 3.51, 5.49]));
    let (mut harness, _core) = open("verdict-one-rule", Setup::new(runs));
    choose_all(&mut harness, &SIX);
    // Runs with the same seeds are read as pairs without a click.
    assert!(shows(&harness, "The interval lies on one side of zero"));
    assert!(shows(&harness, "No variant is named better."));
    assert!(!shows(&harness, "has the lower loss, by more than"));
    let button = harness.get_by_role_and_label(Role::Button, "Copy report as Markdown");
    button.scroll_to_me();
    button.focus();
    harness.run();
    // Every event gets a frame of its own, and only what the last one gave is kept: the key goes
    // down alone, so that what it copied can be read.
    harness.key_down(Key::Enter);
    harness.step();
    let commands = &harness.output().platform_output.commands;
    let report = commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    let report = report.expect("the report was not copied");
    harness.key_up(Key::Enter);
    harness.run();
    assert!(
        report.contains("**no variant is named better**"),
        "{report}"
    );
    assert!(!report.contains("by more than the spread"), "{report}");
}
