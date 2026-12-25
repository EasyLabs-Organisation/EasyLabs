//! Task conditions, evaluated against a stand-in for the app.

mod common;

use common::{FakeApp, graph_of};
use easylabs_ir::BlockId;
use easylabs_learn::{AskedChecks, Condition, ConditionStatus};

fn has_block(block: &str, at_least: u32) -> Condition {
    Condition::GraphHasBlock {
        block: BlockId::new(block),
        at_least,
    }
}

#[test]
fn a_block_condition_counts_the_nodes_of_that_kind() {
    let mut app = FakeApp::default();
    assert_eq!(
        has_block("std.linear", 1).evaluate(&app),
        ConditionStatus::Unknown,
        "without an open graph the app cannot tell"
    );
    app.graph = Some(graph_of(&["std.input_ids", "std.linear", "std.gelu"]));
    assert_eq!(
        has_block("std.linear", 1).evaluate(&app),
        ConditionStatus::Met
    );
    assert_eq!(
        has_block("std.linear", 2).evaluate(&app),
        ConditionStatus::NotMet
    );
    assert_eq!(
        has_block("std.add", 1).evaluate(&app),
        ConditionStatus::NotMet
    );
    app.graph = Some(graph_of(&["std.linear", "std.linear"]));
    assert_eq!(
        has_block("std.linear", 2).evaluate(&app),
        ConditionStatus::Met
    );
}

#[test]
fn a_check_condition_follows_the_last_check_the_user_asked_for() {
    let mut app = FakeApp::default();
    let passes = Condition::GraphCheck { passes: true };
    let fails = Condition::GraphCheck { passes: false };
    assert_eq!(passes.evaluate(&app), ConditionStatus::Unknown);
    app.graph = Some(graph_of(&["std.linear"]));
    app.asked = Some(AskedChecks::default());
    assert_eq!(passes.evaluate(&app), ConditionStatus::NotMet);
    // A check the program started by itself counts for nothing, whatever it found.
    for found in [true, false] {
        app.check = Some(found);
        assert_eq!(passes.evaluate(&app), ConditionStatus::NotMet);
        assert_eq!(fails.evaluate(&app), ConditionStatus::NotMet);
    }
    app.asked = Some(AskedChecks {
        ended: 1,
        last: Some(true),
    });
    assert_eq!(passes.evaluate(&app), ConditionStatus::Met);
    assert_eq!(fails.evaluate(&app), ConditionStatus::NotMet);
    app.asked = Some(AskedChecks {
        ended: 2,
        last: Some(false),
    });
    assert_eq!(passes.evaluate(&app), ConditionStatus::NotMet);
    assert_eq!(fails.evaluate(&app), ConditionStatus::Met);
    // The graph changed after the user's check: that check was of another graph.
    app.asked = Some(AskedChecks {
        ended: 2,
        last: None,
    });
    assert_eq!(passes.evaluate(&app), ConditionStatus::NotMet);
    assert_eq!(fails.evaluate(&app), ConditionStatus::NotMet);
}

#[test]
fn a_run_condition_counts_finished_runs() {
    let mut app = FakeApp::default();
    let two = Condition::RunsFinished { at_least: 2 };
    assert_eq!(two.evaluate(&app), ConditionStatus::Unknown);
    app.finished = Some(1);
    assert_eq!(two.evaluate(&app), ConditionStatus::NotMet);
    app.finished = Some(2);
    assert_eq!(two.evaluate(&app), ConditionStatus::Met);
}

#[test]
fn a_command_condition_looks_at_the_recent_commands() {
    let mut app = FakeApp::default();
    let check = Condition::CommandRan {
        command: "check".to_owned(),
    };
    assert_eq!(check.evaluate(&app), ConditionStatus::NotMet);
    app.commands = vec!["new".to_owned(), "checks".to_owned()];
    assert_eq!(
        check.evaluate(&app),
        ConditionStatus::NotMet,
        "names match exactly"
    );
    app.commands.push("check".to_owned());
    assert_eq!(check.evaluate(&app), ConditionStatus::Met);
}
