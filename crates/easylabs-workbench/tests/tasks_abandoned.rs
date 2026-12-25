//! A task that was cancelled but does not stop (a call of the core that cannot be
//! interrupted) must not hold the working threads: the runner starts a thread in its place,
//! so that other tasks, such as saving the settings, still run.

mod common;

use common::{Wakes, finish};
use easylabs_workbench::{Msg, TaskPoll, TaskRunner};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn a_cancelled_task_that_does_not_stop_does_not_starve_the_others() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 2).unwrap();
    let mut releases = Vec::new();
    let mut stuck = Vec::new();
    for _ in 0..2 {
        let (release, wait) = mpsc::channel::<()>();
        let (entered, inside) = mpsc::channel::<()>();
        releases.push(release);
        stuck.push(runner.spawn(Msg::new("task.stuck"), true, move |_| {
            entered.send(()).unwrap();
            // Ignores the cancel, as a call that cannot be interrupted does.
            let _ = wait.recv();
            Ok(())
        }));
        inside
            .recv_timeout(Duration::from_secs(20))
            .expect("the task started");
    }
    for task in &stuck {
        assert!(task.cancel());
    }

    let save = runner.spawn(Msg::new("task.save_settings"), false, |_| Ok(42));
    assert!(matches!(finish(&save), TaskPoll::Done(Ok(42))));

    // Later tasks run as well, after the stuck ones were cancelled.
    let later = runner.spawn(Msg::new("task.later"), false, |_| Ok(7));
    assert!(matches!(finish(&later), TaskPoll::Done(Ok(7))));

    drop(releases);
    for task in &stuck {
        finish(task);
    }
}

#[test]
fn a_task_queued_before_the_cancel_runs_once_its_thread_is_given_up() {
    let wakes = Wakes::new();
    let runner = TaskRunner::new(wakes.waker.clone(), 1).unwrap();
    let (release, wait) = mpsc::channel::<()>();
    let (entered, inside) = mpsc::channel::<()>();
    let stuck = runner.spawn(Msg::new("task.stuck"), true, move |_| {
        entered.send(()).unwrap();
        let _ = wait.recv();
        Ok(())
    });
    inside
        .recv_timeout(Duration::from_secs(20))
        .expect("the task started");
    let waiting = runner.spawn(Msg::new("task.waiting"), false, |_| Ok(1));
    std::thread::sleep(Duration::from_millis(20));
    assert!(matches!(waiting.poll(), TaskPoll::Running(_)));
    assert!(stuck.cancel());
    assert!(matches!(finish(&waiting), TaskPoll::Done(Ok(1))));
    drop(release);
    finish(&stuck);
}
