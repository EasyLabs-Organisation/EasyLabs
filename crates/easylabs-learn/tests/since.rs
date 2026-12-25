//! A task counts only what is done after its step was opened
//! ([`Condition::evaluate_since`]). Tried for every kind of condition, for several states
//! the app may start from, and for every order of opening the step and doing the work;
//! then for every task of the lessons that ship.

mod common;

use common::{FakeApp, graph_of};
use easylabs_ir::BlockId;
use easylabs_learn::{
    AskedChecks, Catalog, Condition, ConditionStatus, Opened, Progress, StepKind,
};

/// When the work of a task is done, measured against the opening of its step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    /// The work is done, then the step is opened.
    Before,
    /// The step is opened, then the work is done.
    After,
    /// The step is opened; nothing is done.
    Never,
    /// The work is done before and again after the opening.
    Both,
    /// The step is opened while the app cannot tell yet (no project, no graph); then the app
    /// learns its state, and the work is done.
    UnknownThenAfter,
    /// As before, but nothing is done once the state is known.
    UnknownThenNever,
}

const ORDERS: [Order; 6] = [
    Order::Before,
    Order::After,
    Order::Never,
    Order::Both,
    Order::UnknownThenAfter,
    Order::UnknownThenNever,
];

/// Whether the task counts in `order`.
fn counts(order: Order) -> bool {
    matches!(order, Order::After | Order::Both | Order::UnknownThenAfter)
}

/// The block every graph of these tests starts from.
fn base_graph(extra: &[&str]) -> easylabs_ir::Graph {
    let mut blocks = vec!["std.input_ids"];
    blocks.extend_from_slice(extra);
    graph_of(&blocks)
}

/// States the app may be in before anything is done for `condition`.
fn starts(condition: &Condition) -> Vec<FakeApp> {
    match condition {
        Condition::CommandRan { command } => vec![
            FakeApp::default(),
            FakeApp {
                commands: vec!["other".to_owned()],
                ..FakeApp::default()
            },
            FakeApp {
                // The command ran once already, long before.
                commands: vec![command.clone(), "other".to_owned()],
                ..FakeApp::default()
            },
        ],
        Condition::RunsFinished { at_least } => {
            let mut counts = vec![0, at_least.saturating_sub(1), *at_least, at_least + 2];
            counts.dedup();
            counts
                .into_iter()
                .map(|finished| FakeApp {
                    finished: Some(finished),
                    ..FakeApp::default()
                })
                .collect()
        }
        Condition::GraphHasBlock { block, at_least } => {
            let at_least = usize::try_from(*at_least).unwrap();
            let mut counts = vec![0, at_least.saturating_sub(1), at_least, at_least + 1];
            counts.dedup();
            counts
                .into_iter()
                .map(|nodes| FakeApp {
                    graph: Some(base_graph(&vec![block.as_str(); nodes])),
                    ..FakeApp::default()
                })
                .collect()
        }
        // No check yet, or one the user asked for that passed or found a problem; the
        // program's own last check found the same.
        Condition::GraphCheck { .. } => [None, Some(true), Some(false)]
            .into_iter()
            .map(|check| FakeApp {
                graph: Some(base_graph(&["std.linear"])),
                check,
                asked: Some(AskedChecks {
                    ended: u64::from(check.is_some()),
                    last: check,
                }),
                ..FakeApp::default()
            })
            .collect(),
    }
}

/// Does the work of `condition` in `app`: what a person does for the task.
fn work(condition: &Condition, app: &mut FakeApp) {
    match condition {
        Condition::CommandRan { command } => app.commands.push(command.clone()),
        Condition::RunsFinished { at_least } => {
            let finished = app.finished.unwrap_or(0);
            app.finished = Some((finished + 1).max(*at_least));
        }
        Condition::GraphHasBlock { block, at_least } => {
            let graph = app.graph.get_or_insert_with(|| base_graph(&[]));
            let found = graph
                .nodes
                .iter()
                .filter(|node| node.block == *block)
                .count();
            let wanted = usize::try_from(*at_least).unwrap();
            let add = wanted.saturating_sub(found).max(1);
            let mut blocks: Vec<String> = graph
                .nodes
                .iter()
                .map(|node| node.block.as_str().to_owned())
                .collect();
            blocks.extend(std::iter::repeat_n(block.as_str().to_owned(), add));
            let blocks: Vec<&str> = blocks.iter().map(String::as_str).collect();
            *graph = graph_of(&blocks);
        }
        Condition::GraphCheck { passes } => {
            // An edit, then a check the user asks for, with the outcome asked for.
            let graph = app.graph.get_or_insert_with(|| base_graph(&[]));
            let mut blocks: Vec<String> = graph
                .nodes
                .iter()
                .map(|node| node.block.as_str().to_owned())
                .collect();
            blocks.push("std.gelu".to_owned());
            let blocks: Vec<&str> = blocks.iter().map(String::as_str).collect();
            *graph = graph_of(&blocks);
            app.check = Some(*passes);
            let ended = app.asked.map_or(0, |asked| asked.ended);
            app.asked = Some(AskedChecks {
                ended: ended + 1,
                last: Some(*passes),
            });
        }
    }
}

/// The app as it is before it can tell anything about `condition`: no project, no graph.
fn unknown(condition: &Condition, start: &FakeApp) -> FakeApp {
    match condition {
        Condition::CommandRan { .. } => FakeApp {
            commands: start.commands.clone(),
            ..FakeApp::default()
        },
        _ => FakeApp::default(),
    }
}

/// Plays `order` for `condition` from `start`; returns what the condition says at the end,
/// counting from the opening, and what it says without that rule.
fn play(
    condition: &Condition,
    start: &FakeApp,
    order: Order,
) -> (ConditionStatus, ConditionStatus) {
    let mut app = FakeApp {
        graph: start.graph.clone(),
        check: start.check,
        asked: start.asked,
        finished: start.finished,
        commands: start.commands.clone(),
    };
    let mut opened = match order {
        Order::Before | Order::Both => {
            work(condition, &mut app);
            Opened::take(&app)
        }
        Order::After | Order::Never => Opened::take(&app),
        Order::UnknownThenAfter | Order::UnknownThenNever => {
            let opened = Opened::take(&unknown(condition, start));
            // The app learns its state; the step looks again.
            let mut opened = opened;
            opened.catch_up(&app);
            opened
        }
    };
    if matches!(order, Order::After | Order::Both | Order::UnknownThenAfter) {
        work(condition, &mut app);
    }
    opened.catch_up(&app);
    (
        condition.evaluate_since(&app, &opened),
        condition.evaluate(&app),
    )
}

/// One condition of each kind, with counts above 1 where a kind has a count. The match
/// fails to compile when a kind is added, so that the new kind is added here too.
fn every_kind() -> Vec<Condition> {
    let kinds = vec![
        Condition::CommandRan {
            command: "new".to_owned(),
        },
        Condition::RunsFinished { at_least: 1 },
        Condition::RunsFinished { at_least: 3 },
        Condition::GraphHasBlock {
            block: BlockId::new("std.linear"),
            at_least: 1,
        },
        Condition::GraphHasBlock {
            block: BlockId::new("std.linear"),
            at_least: 3,
        },
        Condition::GraphCheck { passes: true },
        Condition::GraphCheck { passes: false },
    ];
    for kind in &kinds {
        match kind {
            Condition::CommandRan { .. }
            | Condition::RunsFinished { .. }
            | Condition::GraphHasBlock { .. }
            | Condition::GraphCheck { .. } => {}
        }
    }
    kinds
}

/// Checks every start and every order for `condition`; returns how many cases it tried.
fn check_every_order(condition: &Condition) -> usize {
    let mut cases = 0;
    for start in starts(condition) {
        for order in ORDERS {
            let (since, plain) = play(condition, &start, order);
            // Where the app itself cannot tell (a graph not checked since its last change),
            // neither can the rule.
            let expected = if counts(order) {
                ConditionStatus::Met
            } else if plain == ConditionStatus::Unknown {
                ConditionStatus::Unknown
            } else {
                ConditionStatus::NotMet
            };
            assert_eq!(
                since,
                expected,
                "{condition:?} from {:?}/{:?}/{:?}/{:?}, {order:?}",
                start.commands,
                start.finished,
                start.check,
                start.graph.as_ref().map(|g| g.nodes.len())
            );
            if order == Order::Before {
                // Without the rule, the work done before the opening would have counted.
                assert_eq!(plain, ConditionStatus::Met, "{condition:?}, {order:?}");
            }
            cases += 1;
        }
    }
    cases
}

#[test]
fn every_kind_counts_only_what_is_done_after_the_step_opened() {
    let cases: usize = every_kind().iter().map(check_every_order).sum();
    // Starts: 3 (command), 3 and 4 (runs), 3 and 4 (nodes), 3 and 3 (check); 6 orders each.
    assert_eq!(cases, 23 * ORDERS.len());
}

#[test]
fn every_task_of_the_lessons_that_ship_counts_only_what_is_done_after_its_step_opened() {
    let catalog = common::catalog_with_upcoming();
    let mut tasks = 0;
    for lesson in catalog.lessons() {
        for step in &lesson.steps {
            if let StepKind::Task { condition, .. } = &step.kind {
                check_every_order(condition);
                tasks += 1;
            }
        }
    }
    assert!(tasks >= 10, "the lessons have tasks: {tasks}");
}

#[test]
fn a_fact_unknown_at_the_opening_is_recorded_when_it_first_is_known() {
    let condition = Condition::RunsFinished { at_least: 1 };
    let mut app = FakeApp::default();
    let mut opened = Opened::take(&app);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::Unknown
    );
    // The runs are counted: two from before the step.
    app.finished = Some(2);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::Unknown,
        "before the step looks again, the opening has no count"
    );
    opened.catch_up(&app);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::NotMet
    );
    app.finished = Some(3);
    opened.catch_up(&app);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::Met
    );
}

#[test]
fn another_project_counts_its_runs_from_when_they_are_known() {
    let condition = Condition::RunsFinished { at_least: 1 };
    let mut app = FakeApp {
        finished: Some(5),
        ..FakeApp::default()
    };
    let mut opened = Opened::take(&app);
    // Another project opens: no count yet, then none of its runs has finished.
    opened.project_changed();
    app.finished = None;
    opened.catch_up(&app);
    app.finished = Some(0);
    opened.catch_up(&app);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::NotMet
    );
    app.finished = Some(1);
    assert_eq!(
        condition.evaluate_since(&app, &opened),
        ConditionStatus::Met,
        "a run of the new project counts, though the old one had five"
    );
}

#[test]
fn a_task_is_recorded_only_for_what_was_done_after_its_step_opened() {
    let catalog = Catalog::builtin().unwrap();
    let mut progress = Progress::new();
    // The project was made before the step "start" of lesson 1 was opened.
    let mut app = FakeApp {
        commands: vec!["new".to_owned()],
        ..FakeApp::default()
    };
    let opened = Opened::take(&app);
    let status = progress
        .check_task_since(&catalog, "first-model", "start", &app, &opened)
        .unwrap();
    assert_eq!(status, ConditionStatus::NotMet);
    assert!(!progress.is_step_done("first-model", "start"));
    app.commands.push("new".to_owned());
    let status = progress
        .check_task_since(&catalog, "first-model", "start", &app, &opened)
        .unwrap();
    assert_eq!(status, ConditionStatus::Met);
    assert!(progress.is_step_done("first-model", "start"));
}
