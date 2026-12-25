//! What the tests with the real worker share: scratch folders inside the target folder,
//! the programs of the build, and waiting for the messages of a job without a clock.
#![allow(dead_code)]

use easylabs_core::{CoreConfig, WorkerProgram, WorkerTimes};
use easylabs_ir::{Event, Hardware, Language, SafetyProfile};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, JobEnd, JobFeed, JobMessage, NewProject, ProjectInfo, TaskContext};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// A folder of its own for one test, inside the target folder of the build; it is removed
/// again when the test ends.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("easylabs-live")
            .join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The folder of the programs of this build: the test program lies in `deps` below it.
fn programs() -> PathBuf {
    let own = std::env::current_exe().unwrap();
    own.parent().and_then(Path::parent).unwrap().to_path_buf()
}

/// A program of this build, which must have been built.
fn program(name: &str, package: &str) -> PathBuf {
    let path = programs().join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "the program {} is missing; build it first with `cargo build -p {package}` \
         (`cargo test --workspace` builds it)",
        path.display()
    );
    path
}

/// The worker of this build.
pub fn worker() -> PathBuf {
    program("easylabs-worker", "easylabs-worker")
}

/// The command line of this build.
pub fn command_line() -> PathBuf {
    program("easylabs", "easylabs-cli")
}

/// The times the command line uses.
pub const TIMES: WorkerTimes = WorkerTimes {
    greeting: Duration::from_secs(120),
    answer: Duration::from_secs(600),
    silence: Duration::from_secs(900),
    cancel: Duration::from_secs(60),
    exit: Duration::from_secs(30),
};

/// A gateway to the real core with the settings folder `home`.
pub fn live(home: &Path) -> LiveCore {
    LiveCore::new(CoreConfig {
        settings: home.to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker()),
        times: TIMES,
    })
}

/// Makes the project `folder` from the template `tiny-bytes` through the gateway.
pub fn new_project(core: &LiveCore, folder: &Path) -> ProjectInfo {
    new_project_from(core, folder, "tiny-bytes")
}

/// Makes the project `folder` from the template `template` through the gateway.
pub fn new_project_from(core: &LiveCore, folder: &Path, template: &str) -> ProjectInfo {
    core.create_project(
        &NewProject {
            template: template.to_owned(),
            folder: folder.to_path_buf(),
            name: "lab".to_owned(),
            profile: SafetyProfile::Learning,
            language: Language::En,
        },
        &TaskContext::detached(),
    )
    .unwrap()
}

/// Runs the command line with the settings folder `home`; it ends by itself within the
/// times of its core.
pub fn easylabs(home: &Path, arguments: &[&str]) -> Output {
    let output = Command::new(command_line())
        .args(arguments)
        .env("EASYLABS_HOME", home)
        .env("EASYLABS_WORKER", worker())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "easylabs {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[derive(Default)]
struct Bell {
    rung: Mutex<bool>,
    ring: Condvar,
}

/// Follows `feed` until its job ends, passing every event to `visit`, and returns the
/// events and the end. It waits for the messages themselves, never for a time.
pub fn follow(feed: &JobFeed, mut visit: impl FnMut(&Event)) -> (Vec<Event>, JobEnd) {
    let bell = Arc::new(Bell::default());
    let ringer = Arc::clone(&bell);
    feed.set_waker(Arc::new(move || {
        *ringer.rung.lock().unwrap() = true;
        ringer.ring.notify_all();
    }));
    let mut events = Vec::new();
    loop {
        *bell.rung.lock().unwrap() = false;
        for message in feed.poll() {
            match message {
                JobMessage::Event(event) => {
                    visit(&event);
                    events.push(event);
                }
                JobMessage::Ended(end) => return (events, end),
                other => panic!("a run on this computer sent {other:?}"),
            }
        }
        assert!(!feed.is_closed(), "the feed closed without an end");
        let mut rung = bell.rung.lock().unwrap();
        while !*rung {
            rung = bell.ring.wait(rung).unwrap();
        }
    }
}

/// The steps of the step events among `events`.
pub fn steps(events: &[Event]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Step { step, .. } => Some(*step),
            _ => None,
        })
        .collect()
}
