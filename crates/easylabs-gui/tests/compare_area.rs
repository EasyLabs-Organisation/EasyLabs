//! The area Compare: choosing runs by pointer and by keyboard alone, their curves told
//! apart by more than colour, names from outside made safe, the bound of the choice, the
//! states of loading, failing and cancelling, and rest once everything has arrived.

mod common;
mod compare_support;

use common::{press, reach_the_menu};
use compare_support::{
    Gate, OTHER_SHA, Setup, choose, open, open_details, open_more, recipe, run, run_with, shows,
    variant, wait,
};
use easylabs_egui_kit::testing::{assert_idle, assert_named};
use easylabs_gui::App;
use easylabs_gui::areas::{CompareArea, CompareBounds};
use easylabs_i18n::Language;
use easylabs_workbench::{Arrangement, CoreFailure};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;

fn two_runs() -> Vec<compare_support::MadeRun> {
    vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(2, 0.003), &[4.0, 3.5, 3.0, 2.5]),
    ]
}

/// Has the window of `setup` open in the simple view or in the expert one.
fn arranged(setup: &mut Setup, arrangement: Arrangement) {
    setup.settings = Box::new(move |settings| settings.workspace.arrangement = arrangement);
}

/// Switches between the simple view and the expert one, by the action of the palette.
#[track_caller]
fn switch_view(harness: &mut Harness<'_, App>) {
    press(harness, Modifiers::CTRL, Key::K);
    harness
        .get_all_by_role(Role::TextInput)
        .find(|field| field.is_focused())
        .expect("the palette has the focus")
        .type_text("Switch between the fixed");
    harness.run();
    press(harness, Modifiers::NONE, Key::Enter);
    wait(harness);
}

/// The names of the buttons the table is sorted with, from the left to the right.
#[track_caller]
fn columns(harness: &Harness<'_, App>) -> Vec<String> {
    let table = harness.get_by_role_and_label(Role::Table, "Run table");
    let buttons = table.query_all_by_role(Role::Button);
    buttons
        .map(|button| button.accesskit_node().label().unwrap_or_default())
        .collect()
}

/// The names of the runs in the table, from the top to the bottom.
#[track_caller]
fn listed(harness: &Harness<'_, App>) -> Vec<String> {
    let table = harness.get_by_role_and_label(Role::Table, "Run table");
    let rows = table.query_all_by_role(Role::CheckBox);
    rows.map(|row| row.accesskit_node().label().unwrap_or_default())
        .collect()
}

/// The place of the button that sorts the table by the column `title`.
#[track_caller]
fn title(harness: &Harness<'_, App>, title: &str) -> Rect {
    let table = harness.get_by_role_and_label(Role::Table, "Run table");
    table.get_by_role_and_label(Role::Button, title).rect()
}

/// Sorts the table by the column `title`.
#[track_caller]
fn sort_by(harness: &mut Harness<'_, App>, title: &str) {
    let table = harness.get_by_role_and_label(Role::Table, "Run table");
    table.get_by_role_and_label(Role::Button, title).click();
    wait(harness);
}

/// Where a cell of the table shows `text`.
#[track_caller]
fn cell(harness: &Harness<'_, App>, text: &str) -> Rect {
    let table = harness.get_by_role_and_label(Role::Table, "Run table");
    let nodes = table.children_recursive();
    let mut texts = nodes.filter(|node| node.accesskit_node().role() == Role::Label);
    let found = texts.find(|node| node.value().as_deref() == Some(text));
    found
        .unwrap_or_else(|| panic!("the table does not show {text:?}"))
        .rect()
}

/// The columns of the table in the simple view.
const SIMPLE_COLUMNS: [&str; 4] = ["Run", "State", "Steps", "Last loss"];

/// When a run was created stands in its name, nearly every run trains the same graph and has a
/// checkpoint, and the legend of the curves says the seed: only the expert view shows them, in
/// the wide form of the table and in the narrow one.
#[test]
fn the_simple_view_shows_only_what_tells_the_runs_apart() {
    let all = [
        "Run",
        "State",
        "Created",
        "Graph",
        "Seed",
        "Steps",
        "Last loss",
        "Checkpoint",
    ];
    for (arrangement, titles) in [
        (Arrangement::Simple, &SIMPLE_COLUMNS[..]),
        (Arrangement::Expert, &all[..]),
    ] {
        let name = "a-run-with-a-name-that-needs-some-room";
        let made = run(name, recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.25]);
        let mut setup = Setup::new(vec![made]);
        arranged(&mut setup, arrangement);
        let (mut harness, _core) = open(&format!("compare-columns-{arrangement:?}"), setup);
        let expert = arrangement == Arrangement::Expert;
        assert!(!shows(&harness, "Sort by:"), "{arrangement:?}: a wide pane");
        assert_eq!(columns(&harness), titles);
        for text in ["19 Dec 2026, 08:00", "graphs/tiny.json"] {
            assert_eq!(shows(&harness, text), expert, "{arrangement:?}: {text}");
        }

        harness.set_size(vec2(480.0, 800.0));
        wait(&mut harness);
        assert!(shows(&harness, "Sort by:"), "{arrangement:?}: a narrow one");
        assert_eq!(columns(&harness), titles);
        let facts = if expert {
            "Created: 19 Dec 2026, 08:00 · Graph: graphs/tiny.json · Seed: 1 · Steps: 4 · \
             Last loss: 1.250 · Checkpoint: yes"
        } else {
            "Steps: 4 · Last loss: 1.250"
        };
        cell(&harness, facts);
    }
}

/// Once the column they are sorted by has left with the expert view, nothing would say why the
/// runs stand as they do: they stand as the project lists them again. A sorting by a column of
/// both views stays.
#[test]
fn a_sorting_goes_with_its_column() {
    let made = |name: &str, created: &str| {
        run_with(name, recipe(1, 0.001), &[2.0, 1.0], |manifest| {
            manifest.created_utc = created.into();
        })
    };
    let mut setup = Setup::new(vec![
        made("b-1", "2026-12-19T10:00:00Z"),
        made("c-1", "2026-12-19T09:00:00Z"),
        made("a-1", "2026-12-19T11:00:00Z"),
    ]);
    arranged(&mut setup, Arrangement::Expert);
    let (mut harness, _core) = open("compare-sorting-left", setup);
    sort_by(&mut harness, "Created");
    assert_eq!(listed(&harness), ["c-1", "b-1", "a-1"]);
    switch_view(&mut harness);
    assert_eq!(columns(&harness), SIMPLE_COLUMNS);
    assert_eq!(listed(&harness), ["b-1", "c-1", "a-1"]);

    sort_by(&mut harness, "Run");
    assert_eq!(listed(&harness), ["a-1", "b-1", "c-1"]);
    for _ in 0..2 {
        switch_view(&mut harness);
        assert_eq!(columns(&harness)[0], "Run (ascending)");
        assert_eq!(listed(&harness), ["a-1", "b-1", "c-1"]);
    }
}

/// The table says of the chosen runs what sets them apart, in the words of the legend, and in the
/// expert view of every run which seed it has. Where nothing sets them apart there is no column
/// for it, and a sorting by it goes with it.
#[test]
fn the_table_says_what_sets_the_chosen_runs_apart() {
    let mut runs = variant("slow", 0.001, &[1.0, 1.1]);
    runs.extend(variant("fast", 0.003, &[2.0, 2.2]));
    runs.push(run("other", recipe(7, 0.01), &[3.0, 2.0]));
    let mut setup = Setup::new(runs);
    arranged(&mut setup, Arrangement::Expert);
    let (mut harness, _core) = open("compare-variant-column", setup);
    let names_variants =
        |harness: &Harness<'_, App>| columns(harness)[7..] == ["Checkpoint", "Variant"];
    cell(&harness, "7");
    choose(&mut harness, "fast-1");
    choose(&mut harness, "fast-2");
    assert!(!names_variants(&harness), "they differ in their seed alone");
    choose(&mut harness, "slow-1");
    assert!(names_variants(&harness));
    cell(&harness, "A · Learning rate 0.003");
    cell(&harness, "B · Learning rate 0.001");
    assert!(
        !shows(&harness, "C · Learning rate 0.01"),
        "it is not chosen"
    );

    let came = ["slow-1", "slow-2", "fast-1", "fast-2", "other"];
    assert_eq!(listed(&harness), came);
    switch_view(&mut harness);
    let shown = columns(&harness);
    assert_eq!(shown[..4], SIMPLE_COLUMNS);
    assert_eq!(shown[4..], ["Variant"]);
    cell(&harness, "A · Learning rate 0.003");
    sort_by(&mut harness, "Variant");
    let sorted = ["fast-1", "fast-2", "slow-1", "other", "slow-2"];
    assert_eq!(listed(&harness), sorted);
    switch_view(&mut harness);
    assert_eq!(listed(&harness), sorted, "both views have the column");
    harness
        .get_by_role_and_label(Role::Button, "Clear selection")
        .click();
    wait(&mut harness);
    assert!(!names_variants(&harness));
    assert_eq!(listed(&harness), came);
}

/// In the simple view the runs stay in a table as long as their own columns have room. What sets
/// them apart stands there while there is room for it, too: the legend of the curves says it
/// anyway, and two lines for each run would show fewer of them.
#[test]
fn in_the_simple_view_the_variant_leaves_a_narrower_table() {
    let runs = vec![
        run("run-20260131-154500", recipe(1, 0.001), &[4.0, 0.4805]),
        run("run-20260131-160000", recipe(1, 0.01), &[4.0, 0.6093]),
    ];
    let (mut harness, _core) = open("compare-room-simple", Setup::new(runs));
    choose(&mut harness, "Run of 31 Jan, 15:45");
    choose(&mut harness, "Run of 31 Jan, 16:00");
    // Whether the variant stands there, and whether the runs take two lines each, in the order in
    // which a window that gets narrower shows it.
    let order = [(true, false), (false, false), (false, true)];
    let mut forms: Vec<(bool, bool)> = Vec::new();
    // In a narrow window the rail has no names: the table has more room there than just above it,
    // and what had left can be there again. From then on it leaves in the same order.
    for widths in [780_u16..=1280, 480..=760] {
        let from = forms.len();
        for width in widths.rev().step_by(20) {
            harness.set_size(vec2(f32::from(width), 900.0));
            wait(&mut harness);
            let has_variant = columns(&harness).iter().any(|title| title == "Variant");
            let form = (has_variant, shows(&harness, "Sort by:"));
            if forms[from..].last() != Some(&form) {
                forms.push(form);
            }
        }
        let seen = &forms[from..];
        let in_order = order.windows(seen.len()).any(|part| *part == *seen);
        assert!(
            in_order,
            "nothing leaves too early or comes back: {forms:?}"
        );
    }
    assert_eq!(forms.first(), Some(&order[0]), "{forms:?}");
    assert!(forms.contains(&order[1]), "{forms:?}");
    assert_eq!(forms.last(), Some(&order[2]), "{forms:?}");
}

/// The room a pane has is not that of a wide screen: a table that does not fit does without the
/// columns that say least, one after the other, before the runs take two lines each. In a window
/// of the size EasyLabs opens with, the comparison of two variants is a table in both languages.
/// The column the runs are sorted by stays, since it says why they stand as they do.
#[test]
fn the_columns_that_say_least_leave_a_narrower_table_first() {
    let all = [
        "Run",
        "State",
        "Created",
        "Graph",
        "Seed",
        "Steps",
        "Last loss",
        "Checkpoint",
        "Variant",
    ];
    let leaving = ["Checkpoint", "Graph", "Created"];
    let runs = || {
        vec![
            run("run-20260131-154500", recipe(1, 0.001), &[4.0, 0.4805]),
            run("run-20260131-160000", recipe(1, 0.01), &[4.0, 0.6093]),
        ]
    };
    let mut setup = Setup::new(runs());
    arranged(&mut setup, Arrangement::Expert);
    let (mut harness, _core) = open("compare-room", setup);
    choose(&mut harness, "Run of 31 Jan, 15:45");
    choose(&mut harness, "Run of 31 Jan, 16:00");
    harness.set_size(vec2(1700.0, 900.0));
    wait(&mut harness);
    assert_eq!(
        columns(&harness),
        all,
        "a wide screen has room for all of them"
    );
    let mut most_gone = 0;
    for width in (900_u16..=1700).rev().step_by(20) {
        harness.set_size(vec2(f32::from(width), 900.0));
        wait(&mut harness);
        let shown = columns(&harness);
        if shows(&harness, "Sort by:") {
            assert!(width < 1280, "{width}: the runs take two lines each");
            assert_eq!(shown, all, "{width}: two lines have room for everything");
            continue;
        }
        let gone: Vec<&str> = all
            .into_iter()
            .filter(|title| !shown.iter().any(|shown| shown == title))
            .collect();
        let mut first = leaving[..gone.len()].to_vec();
        first.sort_by_key(|title| all.iter().position(|known| known == title));
        assert_eq!(gone, first, "{width}");
        assert!(gone.len() >= most_gone, "{width}: a column came back");
        most_gone = gone.len();
    }
    assert_eq!(most_gone, leaving.len());

    harness.set_size(vec2(1700.0, 900.0));
    wait(&mut harness);
    sort_by(&mut harness, "Checkpoint");
    for width in (900_u16..=1700).rev().step_by(20) {
        harness.set_size(vec2(f32::from(width), 900.0));
        wait(&mut harness);
        let shown = columns(&harness);
        assert!(
            shown.contains(&"Checkpoint (ascending)".to_owned()),
            "{width}: {shown:?}"
        );
    }

    let mut setup = Setup::new(runs());
    setup.settings = Box::new(|settings| {
        settings.language = Some(Language::De);
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let (mut harness, _core) = open("compare-room-de", setup);
    choose(&mut harness, "Lauf vom 31.01., 15:45");
    choose(&mut harness, "Lauf vom 31.01., 16:00");
    harness.set_size(vec2(1280.0, 800.0));
    wait(&mut harness);
    assert!(!shows(&harness, "Sortieren nach:"));
    assert!(shows(&harness, "A · Lernrate 0,001"));
}

/// The losses of a column have the same decimals, so that they can be read below each other.
#[test]
fn the_losses_of_the_table_have_the_same_decimals() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 0.4805]),
        run("b-1", recipe(1, 0.003), &[4.0, 0.488]),
    ];
    let (harness, _core) = open("compare-decimals", Setup::new(runs));
    let (long, short) = (cell(&harness, "0.4805"), cell(&harness, "0.4880"));
    assert!(
        (long.right() - short.right()).abs() < 1.0,
        "{long:?} {short:?}"
    );
}

/// The button of a title has room around its words. It lies beside the column, so that the words
/// begin where what is below them does, and those over numbers end where the numbers do.
#[test]
fn the_titles_of_the_columns_stand_flush_with_their_cells() {
    let losses = [4.0, 3.0, 2.0, 1.5, 1.25];
    let mut setup = Setup::new(vec![
        run("a-1", recipe(3, 0.001), &losses),
        run("b-1", recipe(3, 0.003), &losses),
    ]);
    arranged(&mut setup, Arrangement::Expert);
    let (mut harness, _core) = open("compare-titles", setup);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    let around = harness.ctx.global_style().spacing.button_padding.x;
    let words = |of: &str| title(&harness, of).shrink2(vec2(around, 0.0));
    let name = harness.get_by_role_and_label(Role::CheckBox, "a-1").rect();
    for (title, below) in [
        ("Run", name),
        ("Created", cell(&harness, "19 Dec 2026, 08:00")),
        ("Graph", cell(&harness, "graphs/tiny.json")),
        ("Checkpoint", cell(&harness, "yes")),
        ("Variant", cell(&harness, "A · Learning rate 0.001")),
    ] {
        let words = words(title);
        assert!(
            (words.left() - below.left()).abs() < 1.0,
            "“{title}” at {words:?} begins beside its cell at {below:?}"
        );
    }
    for (title, below) in [
        ("Seed", cell(&harness, "3")),
        ("Steps", cell(&harness, "5")),
        ("Last loss", cell(&harness, "1.250")),
    ] {
        let words = words(title);
        assert!(
            (words.right() - below.right()).abs() < 1.0,
            "“{title}” at {words:?} ends beside its number at {below:?}"
        );
    }
}

#[test]
fn choosing_runs_by_pointer_overlays_their_curves_told_apart_by_shape() {
    let (mut harness, _core) = open("compare-pointer", Setup::new(two_runs()));
    assert!(shows(&harness, "Choose runs to compare"));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    assert!(shows(&harness, "2 of 2 selected"));
    // Colour is never the only sign: each curve has its own line pattern and mark, named.
    assert!(shows(
        &harness,
        "A · Learning rate 0.001 · Seed 1 · a-1 · solid line, circles"
    ));
    assert!(shows(
        &harness,
        "B · Learning rate 0.003 · Seed 2 · b-1 · dashed line, squares"
    ));
    // The plot is a named node, and the curves can be read in words as well.
    harness.get_by_role_and_label(Role::Image, "Loss curves of the selected runs");
    harness.get_by_label("The curves in words").click();
    compare_support::wait(&mut harness);
    assert!(shows(
        &harness,
        "a-1: 4 steps, first loss 4, last loss 1, lowest loss 1 at step 4."
    ));
    assert_idle(&mut harness);
    assert_named(&harness);
}

/// What an expert can set about the display stands open below the curves. It takes no room from
/// them.
#[test]
fn the_curves_are_as_high_for_experts_as_in_the_simple_view() {
    let height = |arrangement: Arrangement| {
        let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
        runs.extend(variant("b", 0.003, &[2.0, 2.2, 1.95]));
        let mut setup = Setup::new(runs);
        setup.first_choice = true;
        arranged(&mut setup, arrangement);
        let (mut harness, _core) = open(&format!("compare-height-{arrangement:?}"), setup);
        harness.set_size(vec2(1280.0, 800.0));
        wait(&mut harness);
        let curves = harness.get_by_role_and_label(Role::Image, "Loss curves of the selected runs");
        curves.rect().height()
    };
    let (simple, expert) = (height(Arrangement::Simple), height(Arrangement::Expert));
    assert!(expert > simple - 1.0, "{expert} for experts, {simple} else");
}

/// What the legend says of each run to a screen reader, from the top to the bottom: what it
/// shows, the name of the run, and the line pattern with the marks.
#[track_caller]
fn legend(harness: &Harness<'_, App>) -> Vec<String> {
    let mut entries: Vec<(f32, String)> = harness
        .query_all_by_role(Role::Label)
        .filter_map(|node| Some((node.rect().top(), node.value()?)))
        .filter(|(_, text)| text.contains(" line, "))
        .collect();
    entries.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    entries.into_iter().map(|(_, text)| text).collect()
}

/// The runs stand by variant and seed, in whatever order they were ticked. The marks say which
/// variant a curve is of, the line pattern which seed it has.
#[test]
fn the_legend_goes_by_variant_and_seed() {
    let mut runs = variant("slow", 0.001, &[1.0, 1.1]);
    runs.extend(variant("fast", 0.003, &[2.0, 2.2]));
    let (mut harness, _core) = open("compare-legend", Setup::new(runs));
    for name in ["slow-2", "fast-2", "slow-1", "fast-1"] {
        choose(&mut harness, name);
    }
    assert_eq!(
        legend(&harness),
        [
            "A · Learning rate 0.001 · Seed 1 · slow-1 · solid line, circles",
            "A · Learning rate 0.001 · Seed 2 · slow-2 · dashed line, circles",
            "B · Learning rate 0.003 · Seed 1 · fast-1 · solid line, squares",
            "B · Learning rate 0.003 · Seed 2 · fast-2 · dashed line, squares",
        ]
    );
}

/// Runs of one variant have only their seeds to tell them apart, a run alone only its name, and
/// two runs of one variant with the same seed need theirs.
#[test]
fn the_legend_says_no_more_than_tells_the_runs_apart() {
    let mut runs = variant("a", 0.001, &[1.0, 1.1]);
    runs.push(run("again", recipe(1, 0.001), &[4.0, 3.0, 2.5, 1.0]));
    let (mut harness, _core) = open("compare-legend-short", Setup::new(runs));
    choose(&mut harness, "a-1");
    assert_eq!(legend(&harness), ["a-1 · solid line, circles"]);
    choose(&mut harness, "a-2");
    assert_eq!(
        legend(&harness),
        [
            "Seed 1 · a-1 · solid line, circles",
            "Seed 2 · a-2 · dashed line, circles",
        ]
    );
    choose(&mut harness, "again");
    assert_eq!(
        legend(&harness),
        [
            "Seed 1 · a-1 · solid line, circles",
            "Seed 1 · again · dotted line, circles",
            "Seed 2 · a-2 · dashed line, circles",
        ]
    );
}

#[test]
fn choosing_and_sorting_runs_by_keyboard_alone() {
    let (mut harness, _core) = open("compare-keyboard", Setup::new(two_runs()));
    harness.get_by_role_and_label(Role::CheckBox, "a-1").focus();
    harness.key_press(Key::Space);
    compare_support::wait(&mut harness);
    // The next control after the check box of a row is the check box of the next row.
    harness.key_press(Key::Tab);
    harness.key_press(Key::Space);
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "2 of 2 selected"));
    assert!(shows(
        &harness,
        "B · Learning rate 0.003 · Seed 2 · b-1 · dashed line, squares"
    ));

    harness.get_by_role_and_label(Role::Button, "Run").focus();
    harness.key_press(Key::Enter);
    compare_support::wait(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Run (ascending)");

    harness
        .get_by_role_and_label(Role::Button, "Clear selection")
        .focus();
    harness.key_press(Key::Space);
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "0 of 2 selected"));
    assert!(shows(&harness, "Choose runs to compare"));
    assert_idle(&mut harness);
}

/// A project with many runs: a frame draws those in view, and Tab still reaches the others,
/// in the wide form of the table and in the narrow one.
#[test]
fn only_the_runs_in_view_are_drawn_and_the_keyboard_reaches_the_rest() {
    let name = |number: usize| format!("run-{number:03}-with-a-name-that-needs-room");
    let runs = (1..=200)
        .map(|number| run(&name(number), recipe(1, 0.001), &[2.0, 1.0]))
        .collect();
    let (mut harness, _core) = open("compare-many", Setup::new(runs));
    for (size, narrow) in [(vec2(1280.0, 800.0), false), (vec2(480.0, 800.0), true)] {
        harness.set_size(size);
        compare_support::wait(&mut harness);
        assert_eq!(shows(&harness, "Sort by:"), narrow, "at {size:?}");
        let drawn = harness
            .query_all_by_role(Role::CheckBox)
            .filter(|node| {
                let label = node.accesskit_node().label().unwrap_or_default();
                label.starts_with("run-")
            })
            .count();
        assert!((2..40).contains(&drawn), "{drawn} of 200 at {size:?}");
        harness
            .get_by_role_and_label(Role::CheckBox, &name(1))
            .focus();
        harness.run();
        for _ in 0..30 {
            harness.key_press(Key::Tab);
            compare_support::wait(&mut harness);
        }
        assert!(
            harness
                .get_by_role_and_label(Role::CheckBox, &name(31))
                .is_focused(),
            "30 times Tab goes 30 runs on at {size:?}"
        );
        for _ in 0..30 {
            harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
            compare_support::wait(&mut harness);
        }
        assert!(
            harness
                .get_by_role_and_label(Role::CheckBox, &name(1))
                .is_focused(),
            "and back at {size:?}"
        );
    }
}

/// Fewer runs than that are seen at a glance, so nothing is offered to find one.
#[test]
fn the_search_and_the_filters_come_with_eight_runs() {
    for (count, shown) in [(7, false), (8, true)] {
        let runs = (1..=count)
            .map(|number| run(&format!("a-{number}"), recipe(number, 0.001), &[2.0, 1.0]))
            .collect();
        let (harness, _core) = open(&format!("compare-search-{count}"), Setup::new(runs));
        let search = harness.query_by_role_and_label(Role::TextInput, "Search runs");
        assert_eq!(search.is_some(), shown, "{count} runs");
        let checkpoint = harness.query_by_role_and_label(Role::CheckBox, "Only with checkpoint");
        assert_eq!(checkpoint.is_some(), shown, "{count} runs");
    }
}

/// One hour ahead of world time.
fn one_hour_ahead(_: i64) -> Option<i64> {
    Some(3_600)
}

/// Types `text` into the search over the runs of a German window, in the place of what stands
/// there, and returns the names of the runs that are left in the table.
#[track_caller]
fn search(harness: &mut Harness<'_, App>, text: &str) -> Vec<String> {
    const FIELD: &str = "Läufe durchsuchen";
    harness
        .get_by_role_and_label(Role::TextInput, FIELD)
        .focus();
    compare_support::wait(harness);
    harness.key_press_modifiers(common::CTRL, Key::A);
    harness
        .get_by_role_and_label(Role::TextInput, FIELD)
        .type_text(text);
    compare_support::wait(harness);
    let Some(table) = harness.query_by_role_and_label(Role::Table, "Lauftabelle") else {
        return Vec::new();
    };
    let rows = table.query_all_by_role(Role::CheckBox);
    rows.map(|row| row.accesskit_node().label().unwrap_or_default())
        .collect()
}

/// The table names runs and times as people read them, in the time of the computer, and that is
/// what the search looks through: whoever types the time they see finds that run, not the one
/// that began at this time in world time. The name of the files still finds its run. The time and
/// the graph find theirs in the simple view as well, which has no columns for them.
#[test]
fn the_search_looks_through_what_the_table_shows() {
    let made = |name: &str, created: &str, graph: &str| {
        let mut recipe = recipe(1, 0.001);
        recipe.graph = graph.into();
        run_with(name, recipe, &[2.0, 1.0], |manifest| {
            manifest.created_utc = created.into();
        })
    };
    let tiny = "graphs/tiny.json";
    let wide = "graphs/wide.json";
    let runs = vec![
        made("run-20261220-101500", "2026-12-20T10:15:00Z", wide),
        made("mine", "2026-12-21T00:51:00Z", tiny),
        made("run-20261221-093000", "2026-12-21T09:30:00Z", tiny),
        made("run-20261222-140500", "2026-12-22T14:05:00Z", tiny),
        made("run-20261222-235900", "2026-12-22T23:59:00Z", tiny),
        made("run-20261223-005127", "2026-12-23T00:51:27Z", tiny),
        made("run-20261223-015127", "2026-12-23T01:51:27Z", tiny),
        made("run-20261223-120000", "2026-12-23T12:00:00Z", tiny),
    ];
    for arrangement in [Arrangement::Simple, Arrangement::Expert] {
        let mut setup = Setup::new(runs.clone());
        setup.settings = Box::new(move |settings| {
            settings.language = Some(Language::De);
            settings.workspace.arrangement = arrangement;
        });
        setup.services = Box::new(|services| services.with_time_zone(one_hour_ahead));
        let (mut harness, _core) = open("compare-search-shown", setup);
        for (typed, found) in [
            // The day that is shown: one minute before midnight in world time is the next day
            // here.
            (
                "lauf vom 23.12.",
                vec![
                    "Lauf vom 23.12., 00:59",
                    "Lauf vom 23.12., 01:51",
                    "Lauf vom 23.12., 02:51",
                    "Lauf vom 23.12., 13:00",
                ],
            ),
            // The time that is shown, in the name of a run or in the column beside it.
            ("01:51", vec!["mine", "Lauf vom 23.12., 01:51"]),
            ("21.12.2026, 01:51", vec!["mine"]),
            // The name of the files, which shows under the pointer, and the graph.
            ("run-20261223-0151", vec!["Lauf vom 23.12., 02:51"]),
            ("wide", vec!["Lauf vom 20.12., 11:15"]),
            // The table shows no world time.
            ("2026-12-23T", Vec::new()),
        ] {
            let case = format!("{typed} in the view {arrangement:?}");
            assert_eq!(search(&mut harness, typed), found, "{case}");
        }
        assert!(shows(&harness, "Kein Lauf passt zur Suche und zum Filter."));
    }
}

/// In the narrow form the runs are as high as their lines need at the width of the pane, which
/// is known once they were drawn. After a change of the width nothing is left for a frame that
/// only comes with the next move of the pointer. The columns stand beside each other at some of
/// these widths.
#[test]
fn the_narrow_table_rests_at_every_width() {
    let runs: Vec<_> = (1..=60)
        .map(|number| run(&format!("run-{number:03}"), recipe(1, 0.001), &[2.0, 1.0]))
        .collect();
    for arrangement in [Arrangement::Simple, Arrangement::Expert] {
        let mut setup = Setup::new(runs.clone());
        arranged(&mut setup, arrangement);
        let (mut harness, _core) = open("compare-widths", setup);
        for width in (480_u16..=640).rev().step_by(10) {
            harness.set_size(vec2(f32::from(width), 800.0));
            harness.run();
            assert_idle(&mut harness);
        }
        assert!(shows(&harness, "Sort by:"), "{arrangement:?}: narrow");
    }
}

/// The table shows about four digits of a loss; the pointer over it shows every digit.
#[test]
fn a_shortened_loss_shows_every_digit_under_the_pointer() {
    let runs = vec![run("a-1", recipe(1, 0.001), &[4.0, 1.234_567_89])];
    let (mut harness, _core) = open("compare-full-loss", Setup::new(runs));
    assert!(!shows(&harness, "1.23456789"));
    let at = harness
        .query_all_by_label_contains("1.235")
        .next()
        .expect("the table shows the loss")
        .rect()
        .center();
    harness.hover_at(at);
    // A hint shows after the pointer has rested for a moment.
    for _ in 0..60 {
        harness.step();
    }
    assert!(shows(&harness, "1.23456789"));
}

/// The table shows about four digits of a loss; whoever needs the number copies the row. The
/// time goes with it as the core wrote it, in world time: in another program nothing else says
/// which time it is, and the names of the files beside it hold world time as well. Every column
/// is copied, also those only the expert view shows: another program knows of each row which seed
/// and which variant it is of.
#[test]
fn the_rows_of_the_chosen_runs_are_copied_with_every_digit() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 1.234_567_89]),
        run("b-1", recipe(1, 0.003), &[4.0, 2.0]),
    ];
    for arrangement in [Arrangement::Simple, Arrangement::Expert] {
        let mut setup = Setup::new(runs.clone());
        arranged(&mut setup, arrangement);
        setup.services = Box::new(|services| services.with_time_zone(one_hour_ahead));
        let (mut harness, _core) = open("compare-copy", setup);
        choose(&mut harness, "a-1");
        choose(&mut harness, "b-1");
        assert!(shows(&harness, "1.235"));
        let expert = arrangement == Arrangement::Expert;
        assert_eq!(shows(&harness, "19 Dec 2026, 09:00"), expert);
        open_more(&mut harness);
        harness
            .get_by_role_and_label(Role::Button, "Copy selected rows")
            .click();
        let mut copied = None;
        for _ in 0..8 {
            harness.step();
            for command in &harness.output().platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    copied = Some(text.clone());
                }
            }
        }
        let copied = copied.expect("the rows are on the clipboard");
        let lines: Vec<&str> = copied.lines().collect();
        assert_eq!(
            lines,
            [
                "Run\tState\tCreated\tGraph\tSeed\tSteps\tLast loss\tCheckpoint\tVariant",
                "a-1\tFinished\t2026-12-19T08:00:00Z\tgraphs/tiny.json\t1\t2\t1.23456789\tyes\t\
                 A · Learning rate 0.001",
                "b-1\tFinished\t2026-12-19T08:00:00Z\tgraphs/tiny.json\t1\t2\t2\tyes\t\
                 B · Learning rate 0.003",
            ]
        );
    }
}

#[test]
fn names_from_outside_are_shown_with_their_hidden_characters_written_out() {
    let runs = vec![
        run(
            "evil\u{202e}gnp.exe",
            recipe(1, 0.001),
            &[4.0, 3.0, 2.0, 1.0],
        ),
        run("b-1", recipe(2, 0.003), &[4.0, 3.5, 3.0, 2.5]),
    ];
    let (mut harness, _core) = open("compare-outside", Setup::new(runs));
    harness.get_by_role_and_label(Role::CheckBox, "evil[U+202E]gnp.exe");
    assert!(!shows(&harness, "\u{202e}"));
    choose(&mut harness, "evil[U+202E]gnp.exe");
    choose(&mut harness, "b-1");
    assert!(!shows(&harness, "\u{202e}"));
    assert!(shows(&harness, "evil[U+202E]gnp.exe · solid line"));
}

#[test]
fn the_choice_is_bounded_and_says_so() {
    let mut runs = two_runs();
    runs.push(run("c-1", recipe(3, 0.01), &[4.0, 3.0, 2.0, 1.5]));
    let mut setup = Setup::new(runs);
    setup.area = Box::new(|area: CompareArea| {
        area.with_bounds(CompareBounds {
            max_selected: 2,
            ..compare_support_bounds()
        })
    });
    let (mut harness, _core) = open("compare-bound", setup);
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    choose(&mut harness, "c-1");
    assert!(shows(&harness, "2 of 3 selected"));
    assert_eq!(
        easylabs_egui_kit::a11y::announcement(&harness.ctx).as_deref(),
        Some("At most 2 runs can be compared at once.")
    );
}

fn compare_support_bounds() -> CompareBounds {
    CompareBounds {
        max_selected: 16,
        max_curve_points: 100_000,
        display_points: 400,
        compare: easylabs_compare::CompareLimits {
            max_log_bytes: 10_000_000,
            max_events: 100_000,
            max_graph_nodes: 1_000,
            max_runs: 16,
            max_variants: 16,
        },
    }
}

#[test]
fn a_list_that_fails_says_why_and_offers_to_try_again() {
    let mut setup = Setup::new(two_runs());
    setup.core = Box::new(|core| {
        core.fail_list(Some(CoreFailure::other(
            "EL-WB-101",
            "the runs folder is gone",
        )));
    });
    let (mut harness, core) = open("compare-list-failed", setup);
    assert!(shows(&harness, "The runs could not be read"));
    core.fail_list(None);
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    compare_support::wait(&mut harness);
    harness.get_by_role_and_label(Role::CheckBox, "a-1");
}

#[test]
fn loading_runs_can_be_cancelled_and_started_again() {
    let gate = Arc::new(Gate::default());
    let held = Arc::clone(&gate);
    let mut setup = Setup::new(two_runs());
    setup.core = Box::new(move |core| core.hold_details(held));
    let (mut harness, core) = open("compare-cancel", setup);
    harness.get_by_role_and_label(Role::CheckBox, "a-1").click();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::CheckBox, "b-1").click();
    harness.run_steps(2);
    assert!(shows(&harness, "Loading the selected runs…"));
    harness
        .get_all_by_role_and_label(Role::Button, "Cancel")
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    gate.open();
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "Loading was stopped"));
    harness
        .get_all_by_role_and_label(Role::Button, "Try again")
        .next()
        .unwrap()
        .click();
    compare_support::wait_for(
        &mut harness,
        "A · Learning rate 0.001 · Seed 1 · a-1 · solid line, circles",
    );
    drop(core);
}

#[test]
fn reading_the_list_of_runs_again_keeps_it_on_screen_and_can_be_cancelled() {
    let gate = Arc::new(Gate::default());
    let (mut harness, core) = open("compare-list-cancel", Setup::new(two_runs()));
    core.hold_list(Arc::clone(&gate));
    open_more(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, "Refresh")
        .click();
    harness.run_steps(4);
    // The list before stays on screen while it is read again.
    harness.get_by_role_and_label(Role::CheckBox, "a-1");
    assert!(shows(&harness, "updating…"));
    harness
        .get_all_by_role_and_label(Role::Button, "Cancel")
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    gate.open();
    compare_support::wait(&mut harness);
    harness.get_by_role_and_label(Role::CheckBox, "a-1");
    assert!(!shows(&harness, "updating…"));
}

#[test]
fn what_is_compared_stays_while_the_list_is_read_again() {
    let gate = Arc::new(Gate::default());
    let (mut harness, core) = open("compare-return", Setup::new(two_runs()));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
    compare_support::wait(&mut harness);
    core.hold_list(Arc::clone(&gate));
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    harness.run_steps(4);
    assert!(shows(
        &harness,
        "A · Learning rate 0.001 · Seed 1 · a-1 · solid line, circles"
    ));
    assert!(shows(&harness, "Not decided yet"));
    gate.open();
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "Not decided yet"));
}

#[test]
fn a_run_that_went_on_is_loaded_again_when_the_area_is_entered() {
    let (mut harness, core) = open("compare-went-on", Setup::new(two_runs()));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
    compare_support::wait(&mut harness);
    core.replace(run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 0.75]));
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    // Also what was made from the run is of the new losses.
    harness.get_by_label("The curves in words").click();
    compare_support::wait(&mut harness);
    assert!(shows(
        &harness,
        "a-1: 4 steps, first loss 4, last loss 0.75"
    ));
}

#[test]
fn german_texts_use_du_and_numbers_a_decimal_comma_without_rounding_to_zero() {
    let runs = vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 0.5, 0.000_012]),
        run("b-1", recipe(2, 0.003), &[4.0, 3.5, 3.0, 2.25]),
    ];
    let mut setup = Setup::new(runs);
    setup.settings = Box::new(|settings| settings.language = Some(Language::De));
    let (mut harness, _core) = open("compare-german", setup);
    assert!(shows(&harness, "Wähle Läufe zum Vergleichen"));
    choose(&mut harness, "a-1");
    choose(&mut harness, "b-1");
    assert!(shows(&harness, "1,2e-5"));
    assert!(shows(&harness, "2,25"));
    assert!(shows(
        &harness,
        "A · Lernrate 0,001 · Startwert 1 · a-1 · durchgezogene Linie, Kreise"
    ));
    assert_idle(&mut harness);
}

#[test]
fn only_one_pane_asks_for_a_choice_and_without_runs_only_the_table_does() {
    let (harness, _core) = open("compare-nothing-chosen", Setup::new(two_runs()));
    assert!(shows(&harness, "Choose runs to compare"));
    assert!(shows(
        &harness,
        "The result stands here once runs are selected."
    ));

    let (harness, _core) = open("compare-no-runs", Setup::new(Vec::new()));
    assert!(shows(&harness, "No runs yet"));
    assert!(shows(&harness, "The loss curves of your runs appear here."));
    assert!(shows(
        &harness,
        "The result stands here once runs are selected."
    ));
    assert!(!shows(&harness, "Choose runs to compare"));
}

#[test]
fn repeats_of_one_variant_are_grouped_and_said_to_have_nothing_to_compare_with() {
    let runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    let (mut harness, _core) = open("compare-one-variant", Setup::new(runs));
    for name in ["a-1", "a-2", "a-3"] {
        choose(&mut harness, name);
    }
    assert!(shows(&harness, "The same settings, trained 3 times"));
    open_details(&mut harness);
    assert!(shows(&harness, "Variant A: a-1, a-2, a-3 (seeds 1, 2, 3)"));
    assert!(shows(&harness, "Nothing to compare yet"));
}

/// A run with the seed of another is that one once more, and a run that was stopped ends at another
/// step. Neither of them says how much chance changes.
#[test]
fn only_finished_runs_of_different_seeds_say_what_chance_changes() {
    const CHANCE: &str = "That is how much chance alone changes.";
    let mut runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
    // It started and made two of its four steps.
    runs[2].log.events.truncate(3);
    runs.push(run("again", recipe(1, 0.001), &[4.0, 3.0, 2.5, 1.0]));
    let (mut harness, _core) = open("compare-chance", Setup::new(runs));
    choose(&mut harness, "a-1");
    choose(&mut harness, "again");
    assert!(shows(&harness, "The same settings, trained 2 times"));
    assert!(shows(&harness, "The finished runs have the same seed"));
    assert!(!shows(&harness, CHANCE));

    choose(&mut harness, "a-3");
    assert!(shows(
        &harness,
        "Not finished, and so not counted here: a-3."
    ));
    assert!(!shows(&harness, CHANCE));

    choose(&mut harness, "a-2");
    assert!(shows(&harness, CHANCE));
    assert!(shows(&harness, "and 1.1"), "the last loss of a-2");
    assert!(!shows(&harness, "The finished runs have the same seed"));
}

#[test]
fn the_newest_runs_are_chosen_until_the_person_chooses() {
    let mut setup = Setup::new(two_runs());
    setup.first_choice = true;
    let (mut harness, _core) = open("compare-first-choice", setup);
    assert!(shows(&harness, "2 of 2 selected"));
    assert!(shows(
        &harness,
        "A · Learning rate 0.001 · Seed 1 · a-1 · solid line, circles"
    ));
    harness
        .get_by_role_and_label(Role::Button, "Clear selection")
        .click();
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "0 of 2 selected"));
    // The choice stays the person's, also after leaving the area and coming back.
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
    compare_support::wait(&mut harness);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    compare_support::wait(&mut harness);
    assert!(shows(&harness, "0 of 2 selected"));
}

#[test]
fn a_run_on_other_data_is_left_out_of_the_first_choice() {
    let losses = [4.0, 3.0, 2.0, 1.0];
    let older = run_with("a-1", recipe(1, 0.001), &losses, |manifest| {
        manifest.created_utc = "2026-12-18T08:00:00Z".into();
        manifest.dataset_sha256 = OTHER_SHA.into();
    });
    let newest = run("b-1", recipe(2, 0.003), &losses);
    let mut setup = Setup::new(vec![older, newest]);
    setup.first_choice = true;
    let (harness, _core) = open("compare-first-choice-data", setup);
    assert!(shows(&harness, "1 of 2 selected"));
}

/// Whoever starts a recipe twice and then changes a setting sees the two settings beside each
/// other, and how it goes on. The same run twice would keep them from a verdict.
#[test]
fn the_first_choice_takes_the_same_run_only_once() {
    let mut setup = Setup::new(vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("a-2", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("b-1", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5]),
    ]);
    setup.first_choice = true;
    let (harness, _core) = open("compare-first-choice-twice", setup);
    assert!(shows(&harness, "2 of 3 selected"));
    assert!(shows(
        &harness,
        "With 3 runs per variant you will know more."
    ));
    harness.get_by_role_and_label(Role::Button, "Start the missing runs");
}

/// Whoever trained for longer the second time finds the runs of that length beside each other. The
/// statistics have no numbers for runs of different lengths.
#[test]
fn a_run_with_other_steps_is_left_out_of_the_first_choice() {
    let mut setup = Setup::new(vec![
        run("a-1", recipe(1, 0.001), &[4.0, 3.0]),
        run("b-1", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
        run("c-1", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5]),
    ]);
    setup.first_choice = true;
    let (harness, _core) = open("compare-first-choice-steps", setup);
    assert!(shows(&harness, "2 of 3 selected"));
    assert!(shows(&harness, "Not decided yet"));
    assert!(!shows(&harness, "Not directly comparable"));
}

/// Before there is a first list, nothing is on screen that could stay while it is read.
#[test]
fn reading_the_first_list_of_runs_can_be_cancelled_and_started_again() {
    let mut setup = Setup::new(two_runs());
    setup.core = Box::new(|core| {
        core.fail_list(Some(CoreFailure::other(
            "EL-WB-101",
            "the runs folder is gone",
        )));
    });
    let (mut harness, core) = open("compare-first-list-cancel", setup);
    let gate = Arc::new(Gate::default());
    core.fail_list(None);
    core.hold_list(Arc::clone(&gate));
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    harness.run_steps(4);
    assert!(shows(&harness, "Reading the runs…"));
    harness
        .get_all_by_role_and_label(Role::Button, "Cancel")
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    gate.open();
    compare_support::wait(&mut harness);
    // It stays stopped, instead of reading again on its own.
    assert!(shows(&harness, "Loading was stopped"));
    harness
        .get_all_by_role_and_label(Role::Button, "Try again")
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    compare_support::wait(&mut harness);
    harness.get_by_role_and_label(Role::CheckBox, "a-1");
}

/// The sizes of window and text the menu of the table is looked at in.
const MENU_SIZES: [(Vec2, u16); 5] = [
    (vec2(800.0, 600.0), 100),
    (vec2(800.0, 600.0), 200),
    (vec2(640.0, 480.0), 100),
    (vec2(640.0, 480.0), 200),
    (vec2(480.0, 640.0), 200),
];

#[test]
fn every_entry_of_the_menu_of_the_table_can_be_reached() {
    let mut found = Vec::new();
    for language in [Language::En, Language::De] {
        for (size, percent) in MENU_SIZES {
            let mut setup = Setup::new(two_runs());
            setup.settings = Box::new(move |settings| {
                settings.language = Some(language);
                settings.appearance.text_size_percent = percent;
            });
            let (mut harness, _core) = open("compare-menu-sizes", setup);
            harness.set_size(size);
            wait(&mut harness);
            let more = harness.state().texts().text("compare.table.more");
            harness.get_by_role_and_label(Role::Button, &more).focus();
            harness.run();
            press(&mut harness, Modifiers::NONE, Key::Enter);
            let (names, outside) = reach_the_menu(&mut harness, &more);
            let case = format!("{language:?} {size:?} at {percent} %");
            assert_eq!(names.len(), 4, "{case}: {names:?}");
            found.extend(outside.into_iter().map(|entry| format!("{case}: {entry}")));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
