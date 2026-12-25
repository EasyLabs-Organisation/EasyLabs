//! The background work never grows without a bound: when every thread is held, at most
//! `MAX_WAITING_TASKS` tasks wait; more are refused at once with their own code and
//! counted, so that the window can say so. A save never waits behind held threads and is
//! never refused. Cancels at the same moment never start more cover threads than allowed.

mod common;

use common::{Wakes, finish};
use easylabs_workbench::{
    MAX_COVER_THREADS, MAX_WAITING_TASKS, Msg, TaskHandle, TaskPoll, TaskRunner,
};
use std::sync::{Arc, Barrier, Condvar, Mutex, mpsc};

/// A gate that holds tasks until it is opened.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn wait(&self) {
        let (open, changed) = &*self.0;
        let mut open = open.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
    }

    fn open(&self) {
        let (open, changed) = &*self.0;
        *open.lock().unwrap() = true;
        changed.notify_all();
    }
}

/// Starts a cancellable task that says when it runs and then waits for `gate`.
fn held(runner: &TaskRunner, gate: &Gate) -> (TaskHandle<()>, mpsc::Receiver<()>) {
    let (started, runs) = mpsc::channel();
    let gate = gate.clone();
    let handle = runner.spawn(Msg::new("held"), true, move |_| {
        let _ = started.send(());
        gate.wait();
        Ok(())
    });
    (handle, runs)
}

/// Holds the thread of the runner and every cover thread it may start: a held task that is
/// cancelled keeps its thread, and a cover thread takes its place.
fn hold_every_thread(runner: &TaskRunner, gate: &Gate) -> Vec<TaskHandle<()>> {
    let mut handles = Vec::new();
    for _ in 0..=MAX_COVER_THREADS {
        let (handle, runs) = held(runner, gate);
        runs.recv().unwrap();
        assert!(handle.cancel());
        handles.push(handle);
    }
    handles
}

#[test]
fn waiting_tasks_are_bounded_and_the_rest_are_refused_with_a_code() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let gate = Gate::default();
    let _held = hold_every_thread(&runner, &gate);

    let extra = 10;
    let tasks: Vec<TaskHandle<()>> = (0..MAX_WAITING_TASKS + extra)
        .map(|_| runner.spawn(Msg::new("short"), false, |_| Ok(())))
        .collect();
    let mut waiting = 0;
    let mut refused = 0;
    for task in &tasks {
        match task.poll() {
            TaskPoll::Running(_) => waiting += 1,
            TaskPoll::Done(Err(failure)) => {
                assert_eq!(failure.code, "EL-WB-030");
                refused += 1;
            }
            _ => panic!("a task neither waits nor was refused"),
        }
    }
    assert_eq!(waiting, MAX_WAITING_TASKS);
    assert_eq!(refused, extra);
    assert_eq!(runner.refused(), extra as u64, "the window can count them");
    assert!(runner.active().len() <= 1 + MAX_COVER_THREADS + MAX_WAITING_TASKS);

    // A save neither waits behind the held threads nor is refused.
    let save = runner.spawn_save(Msg::new("save"), |_| Ok(42));
    assert!(matches!(finish(&save), TaskPoll::Done(Ok(42))));

    gate.open();
    for task in &tasks {
        let _ = finish(task);
    }
    common::idle(&runner);
    // With room again, tasks are taken.
    let later = runner.spawn(Msg::new("later"), false, |_| Ok(1));
    assert!(matches!(finish(&later), TaskPoll::Done(Ok(1))));
}

#[test]
fn cancels_at_the_same_moment_never_start_more_cover_threads_than_allowed() {
    let wakes = Wakes::new();
    let base = 8;
    let runner = Arc::new(TaskRunner::new(wakes.waker.clone(), base).unwrap());
    let gate = Gate::default();
    let mut all = Vec::new();
    for _ in 0..4 {
        // Every thread that is free runs a held task; the threads of earlier rounds are
        // held already.
        let free = runner.working_threads() - all.len();
        let mut round = Vec::new();
        for _ in 0..free {
            round.push(held(&runner, &gate));
        }
        for (_, runs) in &round {
            runs.recv().unwrap();
        }
        // All of them are cancelled at the same moment.
        let barrier = Arc::new(Barrier::new(round.len()));
        std::thread::scope(|scope| {
            for (handle, _) in &round {
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    handle.cancel();
                });
            }
        });
        assert!(
            runner.working_threads() <= base + MAX_COVER_THREADS,
            "{} threads, at most {} allowed",
            runner.working_threads(),
            base + MAX_COVER_THREADS
        );
        all.extend(round.into_iter().map(|(handle, _)| handle));
        if runner.working_threads() >= base + MAX_COVER_THREADS {
            break;
        }
    }
    gate.open();
    for handle in &all {
        let _ = finish(handle);
    }
}

#[test]
fn a_waiting_task_that_is_cancelled_gives_its_place_to_the_next() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let gate = Gate::default();
    let _held = hold_every_thread(&runner, &gate);

    let waiting: Vec<TaskHandle<()>> = (0..MAX_WAITING_TASKS)
        .map(|_| runner.spawn(Msg::new("waits"), true, |_| Ok(())))
        .collect();
    assert!(
        waiting
            .iter()
            .all(|task| matches!(task.poll(), TaskPoll::Running(_)))
    );
    // Every place is taken: one more is refused.
    let refused = runner.spawn(Msg::new("one too many"), true, |_| Ok(()));
    assert!(matches!(refused.poll(), TaskPoll::Done(Err(_))));
    assert_eq!(runner.refused(), 1);

    // Cancelled before it started, a task never starts: it waits no more, and so many new
    // tasks wait in its place.
    for task in &waiting {
        assert!(task.cancel());
    }
    let next: Vec<TaskHandle<u32>> = (0..MAX_WAITING_TASKS)
        .map(|_| runner.spawn(Msg::new("next"), false, |_| Ok(7)))
        .collect();
    assert!(
        next.iter()
            .all(|task| matches!(task.poll(), TaskPoll::Running(_))),
        "a cancelled task that never started still held its place"
    );
    assert_eq!(runner.refused(), 1, "nothing more was refused");
    // A second cancel gives back nothing more: the limit holds.
    for task in &waiting {
        task.cancel();
    }
    let over = runner.spawn(Msg::new("over"), false, |_| Ok(0));
    assert!(matches!(over.poll(), TaskPoll::Done(Err(_))));
    assert_eq!(runner.refused(), 2);

    gate.open();
    for task in &waiting {
        assert!(matches!(finish(task), TaskPoll::Cancelled));
    }
    for task in &next {
        assert!(matches!(finish(task), TaskPoll::Done(Ok(7))));
    }
    common::idle(&runner);
    let later = runner.spawn(Msg::new("later"), false, |_| Ok(1));
    assert!(matches!(finish(&later), TaskPoll::Done(Ok(1))));
}

#[test]
fn has_room_says_whether_a_task_would_find_a_place_in_the_line() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let gate = Gate::default();
    let held = hold_every_thread(&runner, &gate);
    let mut waiting = Vec::new();
    for _ in 0..MAX_WAITING_TASKS {
        assert!(runner.has_room(), "a place is free");
        waiting.push(runner.spawn(Msg::new("short"), true, |_| Ok(())));
    }
    assert!(!runner.has_room(), "every place is taken");
    let refused = runner.spawn(Msg::new("short"), false, |_| Ok(()));
    assert!(matches!(refused.poll(), TaskPoll::Done(Err(_))));
    assert!(!runner.has_room(), "a refused task takes no place");
    // A waiting task that is cancelled before it starts gives its place back.
    assert!(waiting[0].cancel());
    assert!(runner.has_room(), "the place of the cancelled task is free");
    gate.open();
    for handle in held.iter().chain(waiting.iter()) {
        let _ = finish(handle);
    }
}
