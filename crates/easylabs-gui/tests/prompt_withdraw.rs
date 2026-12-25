//! A task that asks for a path and is cancelled stops waiting: its question leaves the
//! queue, or the window sees that it was withdrawn. Questions of other tasks stay.

use easylabs_gui::PromptQueue;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_cancelled_question_in_the_queue_leaves_it() {
    let queue = Arc::new(PromptQueue::default());
    let cancelled = Arc::new(AtomicBool::new(false));
    let asking = {
        let queue = Arc::clone(&queue);
        let cancelled = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            queue.ask_until("first", true, &|| cancelled.load(Ordering::SeqCst))
        })
    };
    let other = {
        let queue = Arc::clone(&queue);
        std::thread::spawn(move || queue.ask("second", true))
    };
    // Both questions wait.
    wait_for("both questions arrive", || {
        format!("{queue:?}").contains("pending: 2")
    });
    cancelled.store(true, Ordering::SeqCst);
    assert_eq!(
        asking.join().unwrap(),
        None,
        "the cancelled task stops waiting"
    );

    let left = queue.take().expect("the other question stays");
    assert_eq!(left.title, "second");
    assert!(!left.is_withdrawn());
    left.answer(Some("somewhere".into()));
    assert_eq!(other.join().unwrap(), Some("somewhere".into()));
    assert!(queue.take().is_none());
}

#[test]
fn a_question_on_screen_is_marked_as_withdrawn() {
    let queue = Arc::new(PromptQueue::default());
    let cancelled = Arc::new(AtomicBool::new(false));
    let asking = {
        let queue = Arc::clone(&queue);
        let cancelled = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            queue.ask_until("folder", true, &|| cancelled.load(Ordering::SeqCst))
        })
    };
    wait_for("the question arrives", || {
        format!("{queue:?}").contains("pending: 1")
    });
    let shown = queue.take().unwrap();
    cancelled.store(true, Ordering::SeqCst);
    assert_eq!(asking.join().unwrap(), None);
    assert!(shown.is_withdrawn(), "the window takes it away");
}
