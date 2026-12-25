//! An end is an end: a feed hands out exactly one end, the one the job sent (or a failed
//! one when the job vanished without, shown as a failed job), at every place around the
//! limit of one poll, however the window reads (only polls, or a look at `is_closed`
//! between them), and nothing after it.

mod common;

use common::fake::{started, step, token};
use easylabs_workbench::{CoreFailure, FEED_BATCH, JobEnd, JobFeed, JobMessage};

fn ended_count(messages: &[JobMessage]) -> usize {
    messages
        .iter()
        .filter(|message| matches!(message, JobMessage::Ended(_)))
        .count()
}

/// How the window reads.
#[derive(Debug, Clone, Copy)]
enum Reading {
    /// Polls until nothing more comes.
    Polls,
    /// Looks whether the feed is closed before every poll.
    LooksFirst,
}

/// Reads `feed` until it is closed; every message.
fn read_all(feed: &JobFeed, reading: Reading) -> Vec<JobMessage> {
    let mut read = Vec::new();
    for _ in 0..64 {
        if matches!(reading, Reading::LooksFirst) && feed.is_closed() {
            return read;
        }
        let messages = feed.poll();
        let empty = messages.is_empty();
        read.extend(messages);
        if empty && feed.is_closed() {
            return read;
        }
    }
    panic!("the feed never closed");
}

fn ends(read: &[JobMessage]) -> Vec<&JobEnd> {
    read.iter()
        .filter_map(|message| match message {
            JobMessage::Ended(end) => Some(end),
            _ => None,
        })
        .collect()
}

#[test]
fn the_end_the_job_sent_comes_once_at_every_place_around_the_poll_limit() {
    let failure = CoreFailure::other("EL-WB-001", "the run broke");
    for end in [JobEnd::Finished, JobEnd::Cancelled, JobEnd::Failed(failure)] {
        for before in FEED_BATCH - 3..=FEED_BATCH + 2 {
            for reading in [Reading::Polls, Reading::LooksFirst] {
                let (sender, feed) = JobFeed::with_capacity(FEED_BATCH + 16);
                for _ in 0..before {
                    sender.send(token("a"));
                }
                sender.send(JobMessage::Ended(end.clone()));
                drop(sender);
                let read = read_all(&feed, reading);
                assert_eq!(
                    ends(&read),
                    [&end],
                    "{before} messages before the end, {reading:?}"
                );
                assert_eq!(read.len(), before + 1, "{before}, {reading:?}");
                assert_eq!(read.last(), Some(&JobMessage::Ended(end.clone())));
            }
        }
    }
}

#[test]
fn a_job_that_vanishes_ends_failed_once_at_every_place_around_the_poll_limit() {
    for before in FEED_BATCH - 2..=FEED_BATCH + 2 {
        for reading in [Reading::Polls, Reading::LooksFirst] {
            let (sender, feed) = JobFeed::with_capacity(FEED_BATCH + 16);
            for _ in 0..before {
                sender.send(token("a"));
            }
            drop(sender);
            let read = read_all(&feed, reading);
            let found = ends(&read);
            assert_eq!(found.len(), 1, "{before}, {reading:?}");
            assert!(matches!(found[0], JobEnd::Failed(_)));
            assert_eq!(read.len(), before + 1);
        }
    }
}

#[test]
fn nothing_after_the_end_is_handed_out() {
    let (sender, feed) = JobFeed::with_capacity(64);
    sender.send(token("before"));
    sender.send(JobMessage::Ended(JobEnd::Finished));
    sender.send(token("after"));
    sender.send(JobMessage::Ended(JobEnd::Cancelled));
    drop(sender);
    let read = read_all(&feed, Reading::Polls);
    assert_eq!(read, [token("before"), JobMessage::Ended(JobEnd::Finished)]);
    assert_eq!(feed.skipped_messages(), 2);
}

#[test]
fn a_sender_that_vanishes_without_an_end_gives_a_failed_end_once() {
    let (sender, feed) = JobFeed::channel();
    sender.send(started(0));
    sender.send(step(1, 1.0));
    drop(sender);

    let messages = feed.poll();
    assert_eq!(messages.len(), 3, "{messages:?}");
    let Some(JobMessage::Ended(JobEnd::Failed(failure))) = messages.last() else {
        panic!("the feed ends with a failure: {messages:?}");
    };
    assert_eq!(failure.code, "EL-WB-001");
    assert!(feed.is_closed());
    assert!(feed.poll().is_empty(), "the end is given once");
}

#[test]
fn a_feed_asked_whether_it_is_closed_first_still_gives_the_end() {
    let (sender, feed) = JobFeed::channel();
    sender.send(started(0));
    drop(sender);
    assert!(!feed.is_closed());
    let mut messages = feed.poll();
    assert!(!feed.is_closed() || ended_count(&messages) == 1);
    messages.extend(feed.poll());
    assert_eq!(ended_count(&messages), 1, "{messages:?}");
    assert!(feed.is_closed());
}

#[test]
fn a_feed_with_its_own_end_gets_no_second_one() {
    let (sender, feed) = JobFeed::channel();
    sender.send(started(0));
    sender.send(JobMessage::Ended(JobEnd::Finished));
    drop(sender);
    let mut messages = feed.poll();
    messages.extend(feed.poll());
    assert_eq!(ended_count(&messages), 1);
    assert_eq!(messages.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
    assert!(!feed.ended_without_word());
}

#[test]
fn the_feed_tells_its_own_end_from_a_failure_the_core_sent() {
    let (sender, feed) = JobFeed::channel();
    sender.send(started(0));
    drop(sender);
    assert!(!feed.ended_without_word(), "nothing was handed out yet");
    let messages = feed.poll();
    assert_eq!(ended_count(&messages), 1, "{messages:?}");
    assert!(feed.ended_without_word());

    let (sender, feed) = JobFeed::channel();
    let Some(JobMessage::Ended(failed)) = messages.last().cloned() else {
        panic!("the feed ends with an end: {messages:?}");
    };
    sender.send(JobMessage::Ended(failed));
    drop(sender);
    let mut messages = feed.poll();
    messages.extend(feed.poll());
    assert_eq!(ended_count(&messages), 1, "{messages:?}");
    assert!(!feed.ended_without_word(), "the core sent this end itself");
}

#[test]
fn an_end_that_is_the_last_message_of_a_full_poll_gets_no_second_one() {
    // The end arrives as the very last message one poll may hand out: the next poll finds
    // the sender gone and must know that the end was handed out already.
    let (sender, feed) = JobFeed::with_capacity(2 * FEED_BATCH);
    sender.send(started(0));
    for number in 1..FEED_BATCH as u64 - 1 {
        sender.send(step(number, 1.0));
    }
    sender.send(JobMessage::Ended(JobEnd::Finished));
    drop(sender);
    let mut messages = feed.poll();
    assert_eq!(messages.len(), FEED_BATCH);
    messages.extend(feed.poll());
    messages.extend(feed.poll());
    assert_eq!(ended_count(&messages), 1, "{:?}", messages.last());
    assert_eq!(messages.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
    assert!(!feed.ended_without_word());
    assert!(feed.is_closed());
}

#[test]
fn what_is_sent_after_the_end_never_piles_up_before_a_poll() {
    let (sender, feed) = JobFeed::with_capacity(4);
    assert!(sender.send(JobMessage::Ended(JobEnd::Finished)));
    for _ in 0..10_000 {
        assert!(!sender.send(JobMessage::Ended(JobEnd::Cancelled)));
        assert!(!sender.send(token("after")));
    }
    assert_eq!(
        feed.skipped_messages(),
        20_000,
        "skipped when sent, before any poll: nothing of it waits in the feed"
    );
    let first = feed.poll();
    assert_eq!(
        first,
        [JobMessage::Ended(JobEnd::Finished)],
        "one poll holds all there is"
    );
    drop(sender);
    assert!(read_all(&feed, Reading::Polls).is_empty());
    assert_eq!(feed.skipped_messages(), 20_000);
}
