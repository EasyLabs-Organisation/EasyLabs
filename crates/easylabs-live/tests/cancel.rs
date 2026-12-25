//! Work the window can cancel stops when it is cancelled: an order to a worker that does
//! not answer ends at once, not when the worker is given up on, and reading the datasets
//! of a project stops.

mod common;

use common::{Scratch, TIMES, live, new_project};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_ir::Hardware;
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, CoreFailure, RunId, TaskContext, WbError};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// How long a cancelled call may take after the cancel: an order ends at once, neither
/// waiting for its worker to start nor for it to be gone, so this is far less than the
/// minutes a worker has to greet and to answer, and less than a busy machine takes to start
/// or end a process.
const AFTER_CANCEL: Duration = Duration::from_secs(2);

/// A worker that starts and then says nothing and reads nothing for a minute.
fn silent_worker() -> WorkerProgram {
    #[cfg(windows)]
    let (program, arguments) = (
        std::env::var_os("ComSpec").unwrap_or_else(|| OsString::from("cmd.exe")),
        ["/d", "/c", "ping -n 61 127.0.0.1 >nul"],
    );
    #[cfg(not(windows))]
    let (program, arguments) = (OsString::from("/bin/sh"), ["-c", "sleep 60", ""]);
    WorkerProgram {
        program: program.into(),
        arguments: arguments
            .iter()
            .filter(|argument| !argument.is_empty())
            .map(OsString::from)
            .collect(),
    }
}

fn live_with(home: &Path, worker: WorkerProgram) -> LiveCore {
    LiveCore::new(CoreConfig {
        settings: home.to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker,
        times: TIMES,
    })
}

/// Calls `call` with a task that is cancelled a moment later; the call ends soon after
/// and says it was cancelled.
fn ends_on_cancel<T: std::fmt::Debug>(
    what: &str,
    call: impl FnOnce(&TaskContext) -> Result<T, CoreFailure>,
) {
    let task = TaskContext::detached();
    let asked = Instant::now();
    let answer = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(500));
            task.cancel();
        });
        call(&task)
    });
    let took = asked.elapsed().saturating_sub(Duration::from_millis(500));
    let failure = answer.expect_err(what);
    assert_eq!(
        failure.code,
        WbError::Cancelled.code(),
        "{what}: {failure:?}"
    );
    assert!(took < AFTER_CANCEL, "{what}: the call took {took:?}");
}

#[test]
fn an_order_to_a_worker_ends_when_it_is_cancelled() {
    let scratch = Scratch::new("cancel-orders");
    let home = scratch.path("home");
    let project = new_project(&live(&home), &scratch.path("lab"));
    let core = live_with(&home, silent_worker());
    let graph = core
        .load_graph(&project, "graphs/main.json")
        .expect("the graph of the template");
    ends_on_cancel("devices", |task| core.devices(task));
    ends_on_cancel("blocks", |task| core.blocks(&project, task));
    ends_on_cancel("a check", |task| {
        core.check_graph(&project, &graph, None, task)
    });
}

#[test]
fn reading_the_datasets_stops_when_it_is_cancelled() {
    let scratch = Scratch::new("cancel-datasets");
    let home = scratch.path("home");
    let core = live(&home);
    let project = new_project(&core, &scratch.path("lab"));
    assert!(
        !core
            .datasets(&project, &TaskContext::detached())
            .unwrap()
            .is_empty(),
        "the template has a dataset"
    );
    let task = TaskContext::detached();
    task.cancel();
    let failure = core.datasets(&project, &task).unwrap_err();
    assert_eq!(failure.code, WbError::Cancelled.code(), "{failure:?}");
}

/// How long a call may take while another program holds the settings: far less than the
/// 10 seconds a change waits for their lock.
const WHILE_LOCKED: Duration = Duration::from_secs(4);

/// A call of the gateway that takes a task.
type TaskCall<'a> = Box<dyn Fn(&TaskContext) -> Result<(), CoreFailure> + 'a>;

/// Every call that reads the settings of the program answers at once while another program
/// holds them for a change, and ends on a cancel. A call that does not use the settings (the
/// devices) is not one of them: it would only measure how fast a worker starts;
/// [`an_order_to_a_worker_ends_when_it_is_cancelled`] covers it.
#[test]
fn a_call_that_reads_the_settings_another_program_holds_answers_at_once_or_on_a_cancel() {
    let scratch = Scratch::new("cancel-lock");
    let home = scratch.path("home");
    let core = live(&home);
    let project = new_project(&core, &scratch.path("lab"));
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let run = RunId::new("20260101-000000-000");
    let among = BTreeSet::from([run.clone()]);
    let calls: Vec<(&str, TaskCall)> = vec![
        (
            "blocks",
            Box::new(|task| core.blocks(&project, task).map(drop)),
        ),
        (
            "a check",
            Box::new(|task| core.check_graph(&project, &graph, None, task).map(drop)),
        ),
        (
            "datasets",
            Box::new(|task| core.datasets(&project, task).map(drop)),
        ),
        (
            "an import",
            Box::new(|task| {
                core.import_dataset(&project, &scratch.path("lab/data.txt"), None, task)
                    .map(drop)
            }),
        ),
        (
            "runs",
            Box::new(|task| core.runs_for(&project, task).map(drop)),
        ),
        (
            "some of the runs",
            Box::new(|task| core.runs_among(&project, &among, task).map(drop)),
        ),
        (
            "a run",
            Box::new(|task| core.run_detail_for(&project, &run, task).map(drop)),
        ),
    ];
    fs::write(scratch.path("lab/data.txt"), "one\ntwo\n").unwrap();
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(home.join("trust.lock"))
        .unwrap();
    lock.lock().unwrap();
    for (what, call) in &calls {
        // Cancelled before the call.
        let task = TaskContext::detached();
        task.cancel();
        let asked = Instant::now();
        let failure = call(&task).expect_err(what);
        assert_eq!(
            failure.code,
            WbError::Cancelled.code(),
            "{what}: {failure:?}"
        );
        assert!(
            asked.elapsed() < WHILE_LOCKED,
            "{what}: {:?}",
            asked.elapsed()
        );

        // Not cancelled: reading the settings does not wait for the lock, so the call
        // answers as it does without it.
        let asked = Instant::now();
        let answer = call(&TaskContext::detached());
        assert!(
            answer
                .as_ref()
                .err()
                .is_none_or(|failure| failure.code != "EL-CORE-018"),
            "{what}: {answer:?}"
        );
        assert!(
            asked.elapsed() < WHILE_LOCKED,
            "{what}: {:?}",
            asked.elapsed()
        );
    }
    lock.unlock().unwrap();
}
