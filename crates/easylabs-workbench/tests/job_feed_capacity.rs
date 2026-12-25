//! A feed nobody reads for a while does not grow without bound: steps and measures beyond
//! its capacity are skipped and counted, every other message gets through.

mod common;

use common::fake::{started, step};
use easylabs_ir::{Event, Measure};
use easylabs_workbench::{JOB_FEED_EVENT_RESERVE, JobEnd, JobFeed, JobMessage};

#[test]
fn steps_beyond_the_capacity_of_an_unread_feed_are_skipped_and_counted() {
    let (sender, feed) = JobFeed::with_capacity(8);
    assert!(sender.send(started(0)));
    for number in 1..=100 {
        sender.send(step(number, 1.0));
    }
    assert!(
        sender.send(JobMessage::Ended(JobEnd::Finished)),
        "an end always gets through"
    );
    let messages = feed.poll();
    assert!(messages.len() <= 9, "{} messages queued", messages.len());
    assert_eq!(messages.first(), Some(&started(0)));
    assert_eq!(messages.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
    assert!(feed.skipped_steps() > 0);
    assert_eq!(
        feed.skipped_steps() + messages.len() as u64,
        102,
        "every message is either read or counted as skipped"
    );
}

#[test]
fn what_a_run_measures_at_every_step_does_not_use_up_the_room_of_other_events() {
    let measured = |number: u64| {
        JobMessage::Event(Event::Measures {
            step: number,
            values: vec![Measure {
                name: "chosen_share".to_owned(),
                value: 0.5,
            }],
        })
    };
    let (sender, feed) = JobFeed::with_capacity(8);
    assert!(sender.send(started(0)));
    let many = 2 * JOB_FEED_EVENT_RESERVE as u64;
    for number in 1..=many {
        sender.send(step(number, 1.0));
        sender.send(measured(number));
    }
    let saved = JobMessage::Event(Event::Checkpoint {
        step: many,
        file: "checkpoints/last".to_owned(),
        sha256: "0".repeat(64),
    });
    assert!(
        sender.send(saved.clone()),
        "a checkpoint still gets through"
    );
    assert!(sender.send(JobMessage::Ended(JobEnd::Finished)));

    let messages = feed.poll();
    assert!(messages.len() <= 10, "{} messages queued", messages.len());
    assert!(messages.contains(&saved));
    assert_eq!(messages.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
    assert!(feed.skipped_messages() > 0);
    assert_eq!(
        feed.skipped_steps() + feed.skipped_messages() + messages.len() as u64,
        2 * many + 3,
        "every message is either read or counted as skipped"
    );
}
