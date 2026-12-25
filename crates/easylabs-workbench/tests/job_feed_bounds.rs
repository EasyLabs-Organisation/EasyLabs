//! A feed never holds more than a bounded number of unread messages, whatever the job sends
//! (steps, pieces of text, other events) and in whatever mix; the end always gets through.
//! One poll hands out a bounded number of messages and asks for another frame when more
//! wait. When the last sending end goes away, the waiting window is woken.

mod common;

use common::Wakes;
use common::fake::{started, step, token};
use easylabs_workbench::{JobEnd, JobFeed, JobMessage};

#[test]
fn text_beyond_the_capacity_of_an_unread_feed_does_not_pile_up() {
    let capacity = 2;
    let (sender, feed) = JobFeed::with_capacity(capacity);
    for _ in 0..4096 {
        sender.send(token("a"));
    }
    assert!(sender.send(JobMessage::Ended(JobEnd::Finished)));
    let mut read = Vec::new();
    loop {
        let messages = feed.poll();
        if messages.is_empty() {
            break;
        }
        read.extend(messages);
    }
    assert!(
        read.len() <= capacity + 1,
        "{} messages were kept for a feed of capacity {capacity}",
        read.len()
    );
    assert_eq!(read.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
}

#[test]
fn the_last_sending_end_that_goes_away_wakes_the_window() {
    let (sender, feed) = JobFeed::with_capacity(4);
    let wakes = Wakes::new();
    feed.set_waker(wakes.waker.clone());
    assert!(feed.poll().is_empty());
    let other = sender.clone();
    drop(sender);
    assert_eq!(wakes.count(), 0, "another sending end is left");
    drop(other);
    assert_eq!(wakes.count(), 1, "the end of the job wakes the window");
    assert!(matches!(
        feed.poll().as_slice(),
        [JobMessage::Ended(JobEnd::Failed(_))]
    ));
    let _ = (started(0), step(1, 1.0));
}

fn checkpoint(steps: u64) -> JobMessage {
    JobMessage::Event(easylabs_ir::Event::Checkpoint {
        step: steps,
        file: format!("checkpoints/{steps}.bin"),
        sha256: "0".repeat(64),
    })
}

/// A small generator of numbers, the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn whatever_the_mix_the_unread_messages_stay_bounded_and_the_end_comes() {
    use easylabs_workbench::JOB_FEED_EVENT_RESERVE;
    for seed in [1_u64, 7, 2026] {
        let capacity = 16;
        let (sender, feed) = JobFeed::with_capacity(capacity);
        let mut numbers = Numbers(seed);
        let mut sent = 0_u64;
        let mut read = Vec::new();
        for round in 0..20_000 {
            let message = match numbers.next(10) {
                0..=5 => step(round + 1, 1.0),
                6..=8 => token("piece"),
                _ => checkpoint(round + 1),
            };
            sent += 1;
            sender.send(message);
            // Now and then the window reads, mostly not.
            if numbers.next(500) == 0 {
                read.extend(feed.poll());
            }
        }
        assert!(sender.send(JobMessage::Ended(JobEnd::Finished)));
        sent += 1;
        let mut last = Vec::new();
        loop {
            let messages = feed.poll();
            if messages.is_empty() {
                break;
            }
            assert!(
                messages.len() <= capacity + JOB_FEED_EVENT_RESERVE + 1,
                "seed {seed}: {} unread",
                messages.len()
            );
            last.extend(messages);
        }
        assert_eq!(last.last(), Some(&JobMessage::Ended(JobEnd::Finished)));
        let got = (read.len() + last.len()) as u64;
        assert_eq!(
            got + feed.skipped_steps() + feed.skipped_messages(),
            sent,
            "seed {seed}: every message is read or counted as skipped"
        );
    }
}

#[test]
fn one_poll_hands_out_a_bounded_number_and_asks_for_another() {
    use easylabs_workbench::FEED_BATCH;
    let (sender, feed) = JobFeed::with_capacity(3 * FEED_BATCH);
    let wakes = Wakes::new();
    feed.set_waker(wakes.waker.clone());
    for number in 0..(2 * FEED_BATCH as u64 + 5) {
        sender.send(step(number + 1, 1.0));
    }
    let before = wakes.count();
    assert_eq!(feed.poll().len(), FEED_BATCH);
    assert_eq!(wakes.count(), before + 1, "a further poll is asked for");
    assert_eq!(feed.poll().len(), FEED_BATCH);
    assert_eq!(feed.poll().len(), 5);
}
