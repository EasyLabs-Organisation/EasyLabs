//! Background tasks: the window never waits for them.

mod common;

use common::{PATIENCE, Wakes, finish, idle};
use easylabs_workbench::{
    Clock, CoreFailure, MAX_TASKS, MAX_WAITING_TASKS, ManualClock, Msg, Progress, TaskHandle,
    TaskOptions, TaskPoll, TaskRunner, Waker, WbError,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

fn label() -> Msg {
    Msg::new("view_state.loading")
}

#[test]
fn poll_returns_at_once_while_the_work_waits_at_a_barrier() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 2).unwrap();
    let (open, gate) = mpsc::channel::<()>();
    let handle = runner.spawn(label(), true, move |_| {
        gate.recv_timeout(PATIENCE)
            .map_err(|_| CoreFailure::other("TEST-001", "the gate was never opened"))?;
        Ok(7_u32)
    });

    // The work waits at the gate until after the polls, so each poll that comes back with
    // `Running` proves that a poll does not wait for the work. The gate gives up after
    // PATIENCE: a poll that waited would then see the work ended and fail here, and the limit
    // makes such a wait fail whatever the load of the computer.
    let started = Instant::now();
    for _ in 0..1_000 {
        assert!(matches!(handle.poll(), TaskPoll::Running(_)));
    }
    assert!(started.elapsed() < PATIENCE);

    open.send(()).unwrap();
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(7)));
    idle(&runner);
    assert!(wakes.count() >= 1, "the end of a task wakes the window");
}

/// The old measurement of the test above: a thousand polls of a waiting task within one
/// frame (16 ms). It depends on the load of the computer.
#[test]
#[ignore = "measures time with the wall clock, which depends on the load of the machine; run it alone with `--ignored --nocapture` to see the numbers"]
fn a_thousand_polls_stay_within_a_frame() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 2).unwrap();
    let (open, gate) = mpsc::channel::<()>();
    let handle = runner.spawn(label(), true, move |_| {
        gate.recv_timeout(PATIENCE)
            .map_err(|_| CoreFailure::other("TEST-001", "the gate was never opened"))?;
        Ok(7_u32)
    });
    let started = Instant::now();
    for _ in 0..1_000 {
        assert!(matches!(handle.poll(), TaskPoll::Running(_)));
    }
    let took = started.elapsed();
    println!("a thousand polls took {took:?}");
    open.send(()).unwrap();
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(7)));
    assert!(took < std::time::Duration::from_millis(16), "{took:?}");
}

#[test]
fn the_result_is_handed_out_once() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let handle = runner.spawn(label(), false, |_| Ok("done".to_owned()));
    assert_eq!(finish(&handle), TaskPoll::Done(Ok("done".to_owned())));
    assert_eq!(handle.poll(), TaskPoll::Collected);
    assert_eq!(handle.poll(), TaskPoll::Collected);
}

#[test]
fn progress_wakes_the_window_and_shows_in_poll() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let (open, gate) = mpsc::channel::<()>();
    let handle = runner.spawn(label(), true, move |task| {
        task.report(1, Some(4), Some(Msg::new("view_state.loading")));
        let _ = gate.recv_timeout(PATIENCE);
        Ok(())
    });
    wakes.wait();
    assert_eq!(
        handle.poll(),
        TaskPoll::Running(Some(Progress {
            done: 1,
            total: Some(4),
            note: Some(Msg::new("view_state.loading")),
        }))
    );
    let summaries = runner.active();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].label, label());
    assert_eq!(summaries[0].progress.as_ref().map(|p| p.done), Some(1));
    assert!(summaries[0].cancellable);

    open.send(()).unwrap();
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(())));
    assert!(
        runner.active().is_empty(),
        "a finished task leaves the list"
    );
}

#[test]
fn a_cancel_is_seen_by_the_work() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let (started, has_started) = mpsc::channel::<()>();
    let handle = runner.spawn(label(), true, move |task| {
        let _ = started.send(());
        let begun = Instant::now();
        while !task.is_cancelled() {
            if begun.elapsed() > PATIENCE {
                return Ok(());
            }
            std::thread::yield_now();
        }
        Err(WbError::Cancelled.into())
    });
    has_started.recv_timeout(PATIENCE).unwrap();
    assert!(handle.cancel());
    assert!(handle.is_cancelling());
    assert_eq!(finish(&handle), TaskPoll::Cancelled);
}

#[test]
fn a_task_cancelled_before_it_starts_never_runs() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let (open, gate) = mpsc::channel::<()>();
    let busy = runner.spawn(label(), false, move |_| {
        let _ = gate.recv_timeout(PATIENCE);
        Ok(())
    });
    let ran = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&ran);
    let waiting = runner.spawn(label(), true, move |_| {
        seen.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert!(waiting.cancel());
    open.send(()).unwrap();
    assert_eq!(finish(&busy), TaskPoll::Done(Ok(())));
    assert_eq!(finish(&waiting), TaskPoll::Cancelled);
    assert!(!ran.load(Ordering::SeqCst));
}

#[test]
fn a_task_that_cannot_be_cancelled_refuses_the_cancel() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let handle = runner.spawn(label(), false, |task| {
        assert!(!task.is_cancelled());
        Ok(1)
    });
    assert!(!handle.cancel());
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(1)));
}

#[test]
fn work_that_finishes_despite_a_cancel_reports_its_result() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let (open, gate) = mpsc::channel::<()>();
    let handle = runner.spawn(label(), true, move |_| {
        let _ = gate.recv_timeout(PATIENCE);
        Ok("written")
    });
    // Wait until the work has started, so that the cancel reaches running work.
    while runner.active().first().is_some_and(|task| !task.started) {
        std::thread::yield_now();
    }
    assert!(handle.cancel());
    open.send(()).unwrap();
    // What the work did happened; the window must know it.
    assert_eq!(finish(&handle), TaskPoll::Done(Ok("written")));
}

#[test]
fn a_panic_becomes_a_failure_and_the_runner_goes_on() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let broken = runner.spawn(label(), false, |_| -> Result<(), CoreFailure> {
        panic!("broken on purpose");
    });
    match finish(&broken) {
        TaskPoll::Done(Err(failure)) => {
            assert_eq!(failure.code, "EL-WB-001");
            assert!(failure.message.contains("broken on purpose"));
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    let next = runner.spawn(label(), false, |_| Ok(2));
    assert_eq!(finish(&next), TaskPoll::Done(Ok(2)));
}

#[test]
fn progress_wakes_at_most_as_often_as_allowed() {
    let wakes = Wakes::new();
    let clock = Arc::new(ManualClock::new(1_000));
    let options = TaskOptions {
        max_wakes_per_second: 30,
    };
    let runner = TaskRunner::with_options(
        wakes.waker.clone(),
        1,
        Arc::clone(&clock) as Arc<dyn Clock>,
        options,
    )
    .unwrap();

    // A hundred reports without time passing: one wake for progress, one for the end.
    let handle = runner.spawn(label(), false, |task| {
        for done in 0..100 {
            task.report(done, Some(100), None);
        }
        Ok(())
    });
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(())));
    idle(&runner);
    assert_eq!(wakes.count(), 2);

    // Ten reports, each 34 ms after the one before (more than 1000 / 30 ms): ten wakes.
    let ticking = Arc::clone(&clock);
    let handle = runner.spawn(label(), false, move |task| {
        for done in 0..10 {
            ticking.advance(34);
            task.report(done, Some(10), None);
        }
        Ok(())
    });
    assert_eq!(finish(&handle), TaskPoll::Done(Ok(())));
    idle(&runner);
    assert_eq!(wakes.count(), 2 + 10 + 1);
}

#[test]
fn a_runner_is_idle_only_once_the_window_was_woken_for_the_end() {
    // The waker holds the working thread until the test lets it go, so that the moment
    // between the result and the wake can be looked at.
    let (entered, wake_begun) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let waker: Waker = Arc::new(move || {
        let _ = entered.send(());
        let _ = released.lock().unwrap().recv_timeout(PATIENCE);
    });
    let runner = TaskRunner::new(waker, 1).unwrap();
    assert!(runner.is_idle(), "a new runner has nothing to do");

    let handle = runner.spawn(label(), false, |_| Ok(3_u32));
    wake_begun.recv_timeout(PATIENCE).unwrap();
    // The wake is under way: the result can be taken and the task is no longer listed as
    // running, but the runner still owes the window its wake.
    assert_eq!(handle.poll(), TaskPoll::Done(Ok(3)));
    assert!(runner.active().is_empty(), "an ended task is not listed");
    assert!(!runner.is_idle(), "idle before the wake went out");

    release.send(()).unwrap();
    idle(&runner);
    assert!(runner.active().is_empty());
}

#[test]
fn a_runner_needs_a_thread() {
    let wakes = Wakes::new();
    match TaskRunner::new(wakes.waker.clone(), 0) {
        Err(error) => assert_eq!(error.code(), "EL-WB-002"),
        Ok(_) => panic!("a runner without threads was made"),
    }
    let options = TaskOptions {
        max_wakes_per_second: 0,
    };
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(0));
    match TaskRunner::with_options(wakes.waker.clone(), 1, clock, options) {
        Err(error) => assert_eq!(error.code(), "EL-WB-002"),
        Ok(_) => panic!("a runner that may never wake was made"),
    }
}

#[test]
fn tasks_run_side_by_side_on_several_threads() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 2).unwrap();
    let (first_in, first_seen) = mpsc::channel::<()>();
    let (second_in, second_seen) = mpsc::channel::<()>();
    // Each task waits for the other: only two threads let both end.
    let first = runner.spawn(label(), false, move |_| {
        first_in.send(()).ok();
        second_seen.recv_timeout(PATIENCE).ok();
        Ok(1)
    });
    let second = runner.spawn(label(), false, move |_| {
        second_in.send(()).ok();
        first_seen.recv_timeout(PATIENCE).ok();
        Ok(2)
    });
    let started = Instant::now();
    assert_eq!(finish(&first), TaskPoll::Done(Ok(1)));
    assert_eq!(finish(&second), TaskPoll::Done(Ok(2)));
    assert!(started.elapsed() < PATIENCE);
}

#[test]
fn the_progress_fraction_is_known_only_with_a_total() {
    let known = Progress {
        done: 1,
        total: Some(4),
        note: None,
    };
    assert_eq!(known.fraction(), Some(0.25));
    let unknown = Progress {
        done: 1,
        total: None,
        note: None,
    };
    assert_eq!(unknown.fraction(), None);
    let empty = Progress {
        done: 0,
        total: Some(0),
        note: None,
    };
    assert_eq!(empty.fraction(), None);
    let over = Progress {
        done: 9,
        total: Some(4),
        note: None,
    };
    assert_eq!(over.fraction(), Some(1.0));
}

#[test]
fn a_runner_has_at_least_one_and_at_most_its_limit_of_threads() {
    let wakes = Wakes::new();
    let threads = |count: usize| TaskRunner::new(wakes.waker.clone(), count).map(drop);
    // More threads than the limit are refused before one starts.
    let started = Instant::now();
    for count in [easylabs_workbench::MAX_TASK_THREADS + 1, usize::MAX] {
        let refused = threads(count).unwrap_err();
        assert_eq!(refused.code(), "EL-WB-002", "{count}: {refused}");
    }
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(
        threads(0).is_err(),
        "a runner without a thread does nothing"
    );
    for count in [1, easylabs_workbench::MAX_TASK_THREADS] {
        threads(count).unwrap();
    }
}

/// A runner with one thread, held by a task that cannot be cancelled until `held` is false.
fn held_runner(held: &Arc<AtomicBool>) -> (TaskRunner, TaskHandle<usize>) {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let started = Arc::new(AtomicBool::new(false));
    let first = {
        let (held, started) = (Arc::clone(held), Arc::clone(&started));
        runner.spawn(label(), false, move |_| {
            started.store(true, Ordering::SeqCst);
            let since = Instant::now();
            while held.load(Ordering::SeqCst) && since.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(0)
        })
    };
    let since = Instant::now();
    while !started.load(Ordering::SeqCst) {
        assert!(since.elapsed() < PATIENCE, "the first task starts");
        std::thread::sleep(Duration::from_millis(1));
    }
    (runner, first)
}

#[test]
fn a_task_beyond_the_limit_of_waiting_tasks_fails_at_once_and_the_others_run() {
    let held = Arc::new(AtomicBool::new(true));
    let (runner, first) = held_runner(&held);
    let mut tasks = vec![first];
    tasks.extend(
        (1..=MAX_WAITING_TASKS).map(|number| runner.spawn(label(), false, move |_| Ok(number))),
    );
    let beyond = runner.spawn(label(), false, |_| Ok(usize::MAX));
    match beyond.poll() {
        TaskPoll::Done(Err(failure)) => assert_eq!(failure.code, "EL-WB-030", "{failure:?}"),
        other => panic!("the task beyond the limit waits: {other:?}"),
    }
    assert_eq!(runner.refused(), 1);
    assert_eq!(runner.active().len(), MAX_WAITING_TASKS + 1);
    held.store(false, Ordering::SeqCst);
    for (number, task) in tasks.iter().enumerate() {
        assert_eq!(finish(task), TaskPoll::Done(Ok(number)));
    }
    idle(&runner);
}

#[test]
fn cancelling_and_starting_again_never_grows_the_queue_past_its_limit_and_a_save_still_runs() {
    let held = Arc::new(AtomicBool::new(true));
    let (runner, first) = held_runner(&held);
    // A cancelled task gives its place in the line back but lies in the queue until a thread
    // takes it out.
    let mut kept = 1;
    let refused = loop {
        let task = runner.spawn(label(), true, |_| Ok(1));
        if let TaskPoll::Done(Err(failure)) = task.poll() {
            break failure;
        }
        assert!(task.cancel());
        kept += 1;
        assert!(kept <= MAX_TASKS, "the queue grows past its limit");
    };
    assert_eq!(refused.code, "EL-WB-030", "{refused:?}");
    assert_eq!(kept, MAX_TASKS);
    assert!(!runner.has_room());
    assert_eq!(runner.refused(), 1);
    // What the user made is written all the same, while the thread is still held.
    let save = runner.spawn_save(label(), |_| Ok(7));
    assert_eq!(finish(&save), TaskPoll::Done(Ok(7)));
    assert_eq!(runner.refused(), 1);
    held.store(false, Ordering::SeqCst);
    assert_eq!(finish(&first), TaskPoll::Done(Ok(0)));
    idle(&runner);
    assert!(runner.has_room());
}
