//! A window that never reads the messages of a run: the worker is never slowed, nothing
//! between the core and the window grows with the run, and once the window reads, every
//! event comes once and in the order of the event log.

mod common;

use common::{Scratch, live, new_project};
use easylabs_core::RunOptions;
use easylabs_ir::{Event, JsonFile, Recipe};
use easylabs_workbench::{Core, JobEnd, JobMessage};
use std::{fs, time::Duration};

/// The most messages one poll of a feed may return: the backlog of the core.
const BATCH: usize = 1_024;

#[test]
fn a_window_that_never_reads_holds_no_backlog_and_loses_nothing() {
    let scratch = Scratch::new("backlog");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    // More events than one batch: a start, 1100 steps, three checkpoints and the finish.
    let mut recipe =
        Recipe::from_json(&fs::read(project.folder.join("recipes/default.json")).unwrap()).unwrap();
    recipe.steps = 1_100;
    recipe.checkpoint_every = 500;
    fs::write(
        project.folder.join("recipes/long.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/long.json")
        .unwrap();
    let ticket = core
        .start_run_with(&project, &recipe, RunOptions::default())
        .unwrap();

    // The window does not read until the run has ended; the board learns of the end all
    // the same.
    assert!(core.wait_for_jobs(Duration::from_secs(600)));
    assert!(core.active_jobs().is_empty());

    let mut events = Vec::new();
    let mut ends = Vec::new();
    loop {
        let batch = ticket.feed.poll();
        assert!(
            batch.len() <= BATCH,
            "one poll held {} messages: the window kept the backlog of the run",
            batch.len()
        );
        if batch.is_empty() {
            break;
        }
        for message in batch {
            match message {
                JobMessage::Event(event) => events.push(event),
                JobMessage::Ended(end) => ends.push(end),
                other => panic!("a run on this computer sent {other:?}"),
            }
        }
    }
    assert_eq!(ends, [JobEnd::Finished]);
    assert!(ticket.feed.is_closed());
    let opened = core.core().open_project(&project.folder).unwrap();
    let mut logged = Vec::new();
    core.core()
        .run_events(&opened, ticket.run.as_str(), &mut |event| {
            logged.push(event.clone());
        })
        .unwrap();
    assert!(logged.len() > BATCH, "{}", logged.len());
    assert_eq!(events, logged, "every event once, in the order of the log");
    let detail = core.run_detail(&project, &ticket.run).unwrap();
    assert_eq!(detail.log.events, u64::try_from(logged.len()).unwrap());
    assert!(matches!(
        events.last(),
        Some(Event::Finished { step: 1_100, .. })
    ));
}
