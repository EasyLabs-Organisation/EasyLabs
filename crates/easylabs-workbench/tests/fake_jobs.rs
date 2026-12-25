//! `FakeCore`: runs, whose events arrive through a job as the clock moves.

mod common;

use common::Wakes;
use common::fake::{fake, new_project, recipe, started, step, template};
use easylabs_ir::{Event, RunStatus, SafetyProfile};
use easylabs_workbench::{
    Core, FailureDetail, FakeCore, JobEnd, JobMessage, ManualClock, RunId, RunState, TaskContext,
};
use std::collections::BTreeSet;
use std::sync::Arc;

#[test]
fn a_job_feed_wakes_on_every_message_and_closes_when_the_sender_is_gone() {
    let (sender, feed) = easylabs_workbench::JobFeed::channel();
    assert!(
        sender.send(started(0)),
        "nobody listens yet, but the feed exists"
    );
    let wakes = Wakes::new();
    feed.set_waker(wakes.waker.clone());
    assert_eq!(wakes.count(), 0, "setting the waker does not wake");
    sender.send(step(1, 1.0));
    // The end comes last: what a job sends after its end is not handed out.
    sender.send(JobMessage::Ended(JobEnd::Cancelled));
    assert_eq!(wakes.count(), 2);
    assert!(!feed.is_closed());
    drop(sender);
    assert!(!feed.is_closed(), "messages are still waiting");
    assert_eq!(feed.poll().len(), 3);
    assert!(feed.is_closed());
    assert!(feed.poll().is_empty());

    let (sender, feed) = easylabs_workbench::JobFeed::channel();
    drop(feed);
    assert!(
        !sender.send(started(0)),
        "a feed that is gone receives nothing"
    );
}

/// As with the files of a real run: with every event, and with the end of its job.
#[test]
fn the_mark_of_a_run_moves_with_what_happens_to_it() {
    let clock = Arc::new(ManualClock::new(1_000));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    assert!(core.run_marks(&project).unwrap().is_empty());
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    let mark = || core.run_marks(&project).unwrap()[&ticket.run].clone();
    let made = mark();
    assert_eq!(mark(), made);
    core.pump();
    let began = mark();
    assert_ne!(began, made);
    clock.advance(1_150);
    core.pump();
    assert_ne!(mark(), began);
}

/// Without a way of its own a core reads every run, and tells only of those that were asked for.
#[test]
fn only_the_runs_asked_for_are_told_of() {
    let clock = Arc::new(ManualClock::new(1_000));
    let core = fake(&clock);
    let task = &TaskContext::detached();
    let project = core.create_project(&new_project("p"), task).unwrap();
    let start = || core.start_run(&project, &recipe(), false).unwrap().run;
    let (_, second) = (start(), start());
    let among = BTreeSet::from([second.clone(), RunId::new("run-gone")]);
    let told = core.runs_among(&project, &among, task).unwrap();
    assert!(told.iter().map(|run| &run.run).eq([&second]), "{told:?}");
}

#[test]
fn a_run_plays_its_events_as_the_clock_moves() {
    let clock = Arc::new(ManualClock::new(1_000));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    let wakes = Wakes::new();
    ticket.feed.set_waker(wakes.waker.clone());

    assert!(
        ticket.feed.poll().is_empty(),
        "nothing arrives before a pump"
    );
    assert_eq!(core.pump(), 1);
    assert_eq!(ticket.feed.poll(), [started(0)]);
    assert_eq!(wakes.count(), 1);

    clock.advance(150);
    core.pump();
    assert_eq!(ticket.feed.poll(), [step(1, 2.0)]);
    assert!(ticket.feed.poll().is_empty());

    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].run, ticket.run);
    assert_eq!(runs[0].state, RunState::Running);
    assert_eq!(runs[0].last_step, Some(1));
    assert_eq!(runs[0].last_loss, Some(2.0));

    clock.advance(1_000);
    core.pump();
    let rest = ticket.feed.poll();
    assert_eq!(rest.len(), 4);
    assert_eq!(rest.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
    assert!(ticket.feed.is_closed());

    let detail = core.run_detail(&project, &ticket.run).unwrap();
    assert_eq!(detail.log.status, RunStatus::Finished);
    assert_eq!(detail.log.last_step, Some(3));
    assert_eq!(detail.recipe, recipe());
    assert_eq!(detail.manifest.run_id, ticket.run.as_str());
    assert_eq!(core.pump(), 0, "a finished job sends nothing more");
}

#[test]
fn runs_have_the_names_they_were_given_and_numbers_after_that() {
    let core = FakeCore::builder()
        .template(template())
        .run_names(&["run-20261223-015105", "run-20261223-015148"])
        .build();
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    for name in ["run-20261223-015105", "run-20261223-015148", "run-3"] {
        let ticket = core.start_run(&project, &recipe(), false).unwrap();
        core.pump();
        assert_eq!(ticket.run, RunId::new(name));
    }
}

#[test]
fn a_cancelled_job_ends_with_cancelled() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    clock.advance(120);
    core.pump();
    core.cancel_job(ticket.job).unwrap();
    let messages = ticket.feed.poll();
    assert_eq!(
        &messages[messages.len() - 2..],
        [
            JobMessage::Event(Event::Cancelled { step: 1 }),
            JobMessage::Ended(JobEnd::Cancelled),
        ]
    );
    clock.advance(10_000);
    assert_eq!(core.pump(), 0);
    assert_eq!(
        core.run_detail(&project, &ticket.run).unwrap().log.status,
        RunStatus::Cancelled
    );
    assert_eq!(core.cancel_job(ticket.job).unwrap_err().code, "EL-WB-101");

    // A cancelled run can be resumed; it starts again from its last step.
    let resumed = core.resume_run(&project, &ticket.run, false).unwrap();
    assert_eq!(resumed.run, ticket.run);
    assert_ne!(resumed.job, ticket.job);
    core.pump();
    assert!(!resumed.feed.poll().is_empty());
}

#[test]
fn a_finished_run_cannot_be_resumed() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    clock.advance(1_000);
    core.pump();
    let error = core.resume_run(&project, &ticket.run, false).unwrap_err();
    assert_eq!(error.code, "EL-WB-105");
    let error = core
        .resume_run(&project, &RunId::new("run-404"), false)
        .unwrap_err();
    assert_eq!(error.code, "EL-WB-101");
}

#[test]
fn the_free_profile_needs_a_confirmation() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let mut request = new_project("free");
    request.profile = SafetyProfile::Free;
    let project = core
        .create_project(&request, &TaskContext::detached())
        .unwrap();
    let error = core.start_run(&project, &recipe(), false).unwrap_err();
    assert_eq!(error.code, "EL-WB-103");
    let ticket = core.start_run(&project, &recipe(), true).unwrap();
    assert!(
        core.run_detail(&project, &ticket.run)
            .unwrap()
            .manifest
            .free_profile_confirmed
    );
}

#[test]
fn a_recipe_over_the_limits_is_refused_with_its_field() {
    let clock = Arc::new(ManualClock::new(0));
    let core = fake(&clock);
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let mut greedy = recipe();
    greedy.steps = project.limits.training.max_steps + 1;
    let error = core.start_run(&project, &greedy, false).unwrap_err();
    assert!(
        matches!(*error.detail, FailureDetail::Format(_)),
        "{error:?}"
    );
    assert!(error.message.contains("steps"), "{}", error.message);
}

#[test]
fn a_job_feed_holds_a_bounded_number_of_messages_and_loses_none() {
    use easylabs_workbench::FEED_BATCH;
    let (sender, feed) = easylabs_workbench::JobFeed::channel();
    // A sender that never waits fills the feed up to its bound and gets the next message
    // back.
    let mut sent = 0_u64;
    loop {
        let message = step(sent + 1, 1.0);
        match sender.try_send(message.clone()) {
            Ok(true) => sent += 1,
            Ok(false) => panic!("the feed is still there"),
            Err(back) => {
                assert_eq!(back, message);
                break;
            }
        }
    }
    // One place of the bound is kept for the message a feed takes out early to learn
    // whether the sending side is gone.
    assert_eq!(sent, FEED_BATCH as u64 - 1);
    // A sender that waits while the feed is full, never slowed otherwise, and a receiver
    // that polls: every message once and in order, at most one batch at a time.
    let total = 10 * FEED_BATCH as u64;
    let producer = std::thread::spawn(move || {
        for number in sent + 1..=total {
            assert!(sender.send(step(number, 1.0)));
        }
        assert!(sender.send(JobMessage::Ended(JobEnd::Finished)));
    });
    let mut seen = Vec::new();
    while seen.len() < usize::try_from(total + 1).unwrap() {
        let batch = feed.poll();
        assert!(batch.len() <= FEED_BATCH, "{}", batch.len());
        if batch.is_empty() {
            std::thread::yield_now();
        }
        seen.extend(batch);
    }
    producer.join().unwrap();
    let mut expected: Vec<JobMessage> = (1..=total).map(|number| step(number, 1.0)).collect();
    expected.push(JobMessage::Ended(JobEnd::Finished));
    assert!(seen == expected, "a message was lost, doubled or moved");
    assert!(feed.poll().is_empty());
    assert!(feed.is_closed());
}

#[test]
fn a_fake_run_whose_feed_is_full_keeps_the_rest_and_never_waits() {
    use easylabs_workbench::{FEED_BATCH, FakeCore};
    let clock = Arc::new(ManualClock::new(0));
    let total = 3 * FEED_BATCH as u64;
    let mut long = vec![(0, started(0))];
    long.extend((1..=total).map(|number| (0, step(number, 1.0))));
    long.push((
        0,
        JobMessage::Event(Event::Finished {
            step: total,
            loss: 1.0,
        }),
    ));
    long.push((0, JobMessage::Ended(JobEnd::Finished)));
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn easylabs_workbench::Clock>)
        .template(common::fake::template())
        .graph("graphs/main.json", common::fake::graph())
        .recipe("recipes/train.json", recipe())
        .run_script(long.clone())
        .build();
    let project = core
        .create_project(&new_project("p"), &TaskContext::detached())
        .unwrap();
    let ticket = core.start_run(&project, &recipe(), false).unwrap();
    // Nobody reads: the fake core sends what the feed holds and keeps the rest.
    assert_eq!(core.pump(), FEED_BATCH - 1);
    assert_eq!(core.pump(), 0);
    let mut seen = Vec::new();
    loop {
        let batch = ticket.feed.poll();
        assert!(batch.len() <= FEED_BATCH);
        if batch.is_empty() && core.pump() == 0 {
            break;
        }
        seen.extend(batch);
    }
    let expected: Vec<JobMessage> = long.into_iter().map(|(_, message)| message).collect();
    assert!(seen == expected, "a message was lost, doubled or moved");

    // A cancel while the feed is full arrives once the window has read what came before.
    let second = core.start_run(&project, &recipe(), false).unwrap();
    assert_eq!(core.pump(), FEED_BATCH - 1);
    core.cancel_job(second.job).unwrap();
    let first = second.feed.poll();
    assert_eq!(first.len(), FEED_BATCH - 1);
    assert_eq!(core.pump(), 2, "the cancel waited for room in the feed");
    let last = second.feed.poll();
    assert!(
        matches!(
            last.as_slice(),
            [
                JobMessage::Event(Event::Cancelled { .. }),
                JobMessage::Ended(JobEnd::Cancelled)
            ]
        ),
        "{last:?}"
    );
    assert!(second.feed.is_closed());
}
