//! The table of runs: sorted, filtered, with a selection.

use easylabs_workbench::{
    LeftThere, RunColumn, RunFilter, RunId, RunPlace, RunRow, RunState, RunSummary, RunTable,
    RunVariant, SortDirection,
};
use std::collections::BTreeMap;

fn summary(
    run: &str,
    state: RunState,
    created: &str,
    last_step: Option<u64>,
    last_loss: Option<f64>,
) -> RunSummary {
    RunSummary {
        run: RunId::new(run),
        state,
        created_utc: Some(created.to_owned()),
        graph: Some("graphs/main.json".to_owned()),
        seed: Some(7),
        last_step,
        last_loss,
        has_checkpoint: last_step.is_some(),
        problem: None,
        resumable: state.can_resume(),
        place: None,
    }
}

fn table() -> RunTable {
    RunTable::from_summaries(&[
        summary(
            "run-10",
            RunState::Finished,
            "2026-12-19T10:00:00Z",
            Some(2000),
            Some(0.30),
        ),
        summary(
            "run-9",
            RunState::Failed,
            "2026-12-19T09:00:00Z",
            Some(40),
            None,
        ),
        summary(
            "run-2",
            RunState::Interrupted,
            "2026-12-19T11:00:00Z",
            Some(500),
            Some(0.90),
        ),
        summary(
            "run-1",
            RunState::Cancelled,
            "2026-12-18T08:00:00Z",
            None,
            None,
        ),
    ])
}

fn runs(rows: &[&RunRow]) -> Vec<String> {
    rows.iter().map(|row| row.run.to_string()).collect()
}

fn order(table: &RunTable) -> Vec<String> {
    runs(&table.rows().iter().collect::<Vec<_>>())
}

#[test]
fn a_row_holds_what_the_summary_holds() {
    let row = RunRow::from(&summary(
        "run-1",
        RunState::Finished,
        "2026-12-19T10:00:00Z",
        Some(5),
        Some(0.5),
    ));
    assert_eq!(row.run, RunId::new("run-1"));
    assert_eq!(row.state, RunState::Finished);
    assert_eq!(row.created_utc.as_deref(), Some("2026-12-19T10:00:00Z"));
    assert_eq!(row.graph.as_deref(), Some("graphs/main.json"));
    assert_eq!(row.seed, Some(7));
    assert_eq!((row.last_step, row.last_loss), (Some(5), Some(0.5)));
    assert!(row.has_checkpoint);
    assert_eq!(row.place, None);
}

/// A run that may still compute on another machine is told apart from one that rests.
#[test]
fn a_row_says_what_of_the_run_may_be_on_another_machine() {
    let place = RunPlace {
        machine: Some("workshop".to_owned()),
        left: LeftThere::Run,
    };
    let row = RunRow::from(&RunSummary {
        place: Some(place.clone()),
        ..summary("run-1", RunState::Interrupted, "t", Some(5), Some(0.5))
    });
    assert_eq!(row.place, Some(place));
}

#[test]
fn rows_come_in_the_order_given_until_sorted() {
    assert_eq!(order(&table()), ["run-10", "run-9", "run-2", "run-1"]);
    assert_eq!(table().sort(), None);
}

#[test]
fn runs_sort_by_name_the_way_people_count() {
    let mut table = table();
    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-1", "run-2", "run-9", "run-10"]);
    table.sort_by(RunColumn::Run, SortDirection::Descending);
    assert_eq!(order(&table), ["run-10", "run-9", "run-2", "run-1"]);
    assert_eq!(
        table.sort(),
        Some((RunColumn::Run, SortDirection::Descending))
    );
}

#[test]
fn runs_sort_by_every_column() {
    let mut table = table();
    table.sort_by(RunColumn::Created, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-1", "run-9", "run-10", "run-2"]);
    table.sort_by(RunColumn::Steps, SortDirection::Descending);
    assert_eq!(order(&table), ["run-10", "run-2", "run-9", "run-1"]);
    table.sort_by(RunColumn::Status, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-2", "run-10", "run-9", "run-1"]);
    table.sort_by(RunColumn::Checkpoint, SortDirection::Descending);
    assert_eq!(order(&table), ["run-2", "run-9", "run-10", "run-1"]);
    table.sort_by(RunColumn::Graph, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-1", "run-2", "run-9", "run-10"]);
}

#[test]
fn a_run_without_a_value_comes_last_in_either_direction() {
    let mut table = table();
    table.sort_by(RunColumn::Loss, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-10", "run-2", "run-1", "run-9"]);
    table.sort_by(RunColumn::Loss, SortDirection::Descending);
    assert_eq!(order(&table), ["run-2", "run-10", "run-1", "run-9"]);
    table.sort_by(RunColumn::Steps, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-9", "run-2", "run-10", "run-1"]);
}

#[test]
fn runs_sort_by_their_seed() {
    let seeded = |run: &str, seed: Option<u64>| RunSummary {
        seed,
        ..summary(run, RunState::Finished, "t", Some(1), Some(1.0))
    };
    let mut table = RunTable::from_summaries(&[
        seeded("run-1", Some(20)),
        seeded("run-2", None),
        seeded("run-3", Some(3)),
    ]);
    assert_eq!(table.rows()[0].seed, Some(20));
    table.sort_by(RunColumn::Seed, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-3", "run-1", "run-2"]);
    table.sort_by(RunColumn::Seed, SortDirection::Descending);
    assert_eq!(order(&table), ["run-1", "run-3", "run-2"]);
}

/// Which variant a run is of is said by whoever compares runs. The column goes by the place of
/// the variant, not by what it is called, and the runs that are not compared come last.
#[test]
fn runs_sort_by_their_variant() {
    let variant = |place: usize, name: &str| RunVariant {
        place,
        name: name.to_owned(),
    };
    let said = BTreeMap::from([
        (RunId::new("run-9"), variant(1, "Learning rate 0.01")),
        (RunId::new("run-10"), variant(0, "Learning rate 0.03")),
    ]);
    let mut table = table();
    let rows = table.rows().to_vec();
    assert!(table.set_variants(said.clone()));
    assert_eq!(table.rows(), rows, "it says nothing of the runs themselves");
    assert!(!table.set_variants(said.clone()), "nothing is new");
    assert_eq!(table.variants(), &said);

    table.sort_by(RunColumn::Variant, SortDirection::Ascending);
    assert_eq!(order(&table), ["run-10", "run-9", "run-1", "run-2"]);
    table.sort_by(RunColumn::Variant, SortDirection::Descending);
    assert_eq!(order(&table), ["run-9", "run-10", "run-1", "run-2"]);
    // The rows follow at once when the runs are compared with others.
    let turned = BTreeMap::from([
        (RunId::new("run-9"), variant(0, "Steps 100")),
        (RunId::new("run-10"), variant(1, "Steps 200")),
    ]);
    assert!(table.set_variants(turned));
    assert_eq!(order(&table), ["run-10", "run-9", "run-1", "run-2"]);
    assert!(table.set_variants(BTreeMap::new()));
    assert_eq!(order(&table), ["run-1", "run-2", "run-9", "run-10"]);
}

#[test]
fn equal_values_keep_a_fixed_order() {
    let mut table = RunTable::from_summaries(&[
        summary("run-b", RunState::Finished, "t", Some(1), Some(1.0)),
        summary("run-a", RunState::Finished, "t", Some(1), Some(1.0)),
    ]);
    table.sort_by(RunColumn::Loss, SortDirection::Descending);
    assert_eq!(order(&table), ["run-a", "run-b"]);
}

#[test]
fn clicking_a_column_again_turns_the_order_around() {
    let mut table = table();
    table.toggle_sort(RunColumn::Loss);
    assert_eq!(
        table.sort(),
        Some((RunColumn::Loss, SortDirection::Ascending))
    );
    table.toggle_sort(RunColumn::Loss);
    assert_eq!(
        table.sort(),
        Some((RunColumn::Loss, SortDirection::Descending))
    );
    table.toggle_sort(RunColumn::Steps);
    assert_eq!(
        table.sort(),
        Some((RunColumn::Steps, SortDirection::Ascending))
    );
}

/// The rows go back to the order the last list came in, not to the one before the last click.
#[test]
fn without_a_sorting_the_rows_stand_in_the_order_they_came_in() {
    let mut table = table();
    table.sort_by(RunColumn::Created, SortDirection::Ascending);
    table.sort_by(RunColumn::Graph, SortDirection::Descending);
    table.clear_sort();
    assert_eq!(table.sort(), None);
    assert_eq!(order(&table), ["run-10", "run-9", "run-2", "run-1"]);

    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    table.replace(&[
        summary("run-3", RunState::Finished, "t", Some(1), Some(1.0)),
        summary("run-1", RunState::Finished, "t", Some(1), Some(1.0)),
        summary("run-2", RunState::Finished, "t", Some(1), Some(1.0)),
    ]);
    assert_eq!(order(&table), ["run-1", "run-2", "run-3"]);
    table.clear_sort();
    assert_eq!(order(&table), ["run-3", "run-1", "run-2"]);
}

#[test]
fn the_filter_matches_text_status_and_checkpoint() {
    let table = table();
    let all = RunFilter::default();
    assert_eq!(table.filter(&all).len(), 4);
    let by_text = RunFilter {
        text: " RUN-1 ".to_owned(),
        ..RunFilter::default()
    };
    assert_eq!(runs(&table.filter(&by_text)), ["run-10", "run-1"]);
    let by_status = RunFilter {
        state: Some(RunState::Failed),
        ..RunFilter::default()
    };
    assert_eq!(runs(&table.filter(&by_status)), ["run-9"]);
    let with_checkpoint = RunFilter {
        only_with_checkpoint: true,
        ..RunFilter::default()
    };
    assert_eq!(
        runs(&table.filter(&with_checkpoint)),
        ["run-10", "run-9", "run-2"]
    );
    let none = RunFilter {
        text: "no such run".to_owned(),
        ..RunFilter::default()
    };
    assert!(table.filter(&none).is_empty());
}

#[test]
fn the_filter_also_looks_at_the_graph_and_the_date() {
    let table = table();
    let by_date = RunFilter {
        text: "12-18".to_owned(),
        ..RunFilter::default()
    };
    assert_eq!(runs(&table.filter(&by_date)), ["run-1"]);
    let by_graph = RunFilter {
        text: "graphs/main".to_owned(),
        ..RunFilter::default()
    };
    assert_eq!(table.filter(&by_graph).len(), 4);
}

/// A window names runs and times in other words than the core writes, so what a person types is
/// looked for in what the window shows. The state and the checkpoint count as before.
#[test]
fn the_text_can_be_looked_for_in_what_is_shown_of_a_run() {
    let table = table();
    let shown = |row: &RunRow| [row.run.as_str().replace("run-", "Run No. ")];
    let found = |filter: &RunFilter| runs(&table.filter_shown(filter, shown));
    let by_text = |text: &str| RunFilter {
        text: text.to_owned(),
        ..RunFilter::default()
    };
    assert_eq!(found(&by_text(" NO. 1 ")), ["run-10", "run-1"]);
    // What is written of a run and not shown is not found.
    for written in ["run-1", "12-18", "graphs/main"] {
        assert!(found(&by_text(written)).is_empty(), "{written}");
    }
    let cancelled = RunFilter {
        state: Some(RunState::Cancelled),
        ..by_text("no. 1")
    };
    assert_eq!(found(&cancelled), ["run-1"]);
    let with_checkpoint = RunFilter {
        only_with_checkpoint: true,
        ..by_text("no. 1")
    };
    assert_eq!(found(&with_checkpoint), ["run-10"]);
}

/// Making the texts of thousands of runs takes time, which only a search needs to spend.
#[test]
fn without_a_text_nothing_is_asked_of_the_rows() {
    let table = table();
    let filter = RunFilter {
        text: "  ".to_owned(),
        state: Some(RunState::Failed),
        ..RunFilter::default()
    };
    let rows = table.filter_shown(&filter, |row| -> [String; 0] {
        panic!("{} is asked for its texts", row.run)
    });
    assert_eq!(runs(&rows), ["run-9"]);
}

#[test]
fn the_filter_keeps_the_sort_order() {
    let mut table = table();
    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    let filter = RunFilter {
        only_with_checkpoint: true,
        ..RunFilter::default()
    };
    assert_eq!(runs(&table.filter(&filter)), ["run-2", "run-9", "run-10"]);
}

#[test]
fn runs_can_be_selected_and_the_selection_follows_the_table() {
    let mut table = table();
    assert!(table.selected().is_empty());
    assert!(table.toggle_selected(&RunId::new("run-2")));
    assert!(table.toggle_selected(&RunId::new("run-9")));
    assert!(!table.toggle_selected(&RunId::new("run-2")));
    assert!(
        !table.toggle_selected(&RunId::new("no-such-run")),
        "unknown runs cannot be selected"
    );
    assert_eq!(runs(&table.selected()), ["run-9"]);
    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    assert_eq!(runs(&table.selected()), ["run-9"]);
    table.clear_selection();
    assert!(table.selected().is_empty());
}

#[test]
fn a_new_list_drops_the_selection_of_runs_that_are_gone() {
    let mut table = table();
    table.toggle_selected(&RunId::new("run-2"));
    table.toggle_selected(&RunId::new("run-1"));
    table.replace(&[summary(
        "run-2",
        RunState::Finished,
        "t",
        Some(1),
        Some(1.0),
    )]);
    assert_eq!(runs(&table.selected()), ["run-2"]);
    assert_eq!(order(&table), ["run-2"]);
}

#[test]
fn a_new_list_keeps_the_sort_order() {
    let mut table = table();
    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    table.replace(&[
        summary("run-3", RunState::Finished, "t", Some(1), Some(1.0)),
        summary("run-11", RunState::Finished, "t", Some(1), Some(1.0)),
        summary("run-1", RunState::Finished, "t", Some(1), Some(1.0)),
    ]);
    assert_eq!(order(&table), ["run-1", "run-3", "run-11"]);
}

/// Runs that were deleted are gone at once, before the list is read again: from the rows, from
/// the selection, from the variants, and from the order the rows go back to.
#[test]
fn runs_can_be_taken_out_and_the_rest_stays_as_it_is() {
    let mut table = table();
    table.toggle_selected(&RunId::new("run-9"));
    table.toggle_selected(&RunId::new("run-2"));
    let variant = |place: usize| RunVariant {
        place,
        name: "Learning rate".to_owned(),
    };
    table.set_variants(BTreeMap::from([
        (RunId::new("run-9"), variant(0)),
        (RunId::new("run-2"), variant(1)),
    ]));
    table.sort_by(RunColumn::Run, SortDirection::Ascending);
    table.remove(&[
        RunId::new("run-9"),
        RunId::new("run-1"),
        RunId::new("no-such-run"),
    ]);
    assert_eq!(order(&table), ["run-2", "run-10"]);
    assert_eq!(runs(&table.selected()), ["run-2"]);
    let left = BTreeMap::from([(RunId::new("run-2"), variant(1))]);
    assert_eq!(table.variants(), &left);
    assert_eq!(
        table.sort(),
        Some((RunColumn::Run, SortDirection::Ascending))
    );
    table.clear_sort();
    assert_eq!(order(&table), ["run-10", "run-2"]);
}
