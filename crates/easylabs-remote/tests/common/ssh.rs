//! A simulated SSH machine for the tests: the test double of `ssh` in a folder of its own,
//! a folder that stands for the file system of the machine, and a scenario file.

use super::TempDir;
use easylabs_remote::{
    Cancel, ManualClock, RemoteLimits, RemotePath, SshRuntime, SshSettings, SshTarget,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long a helper waits for the runtime before it gives up.
const PATIENCE: Duration = Duration::from_secs(60);

pub const WORK_DIR: &str = "/home/anna/easylabs";

/// The most bytes of a file of a run with the real worker.
pub const LARGEST: u64 = 1 << 30;

/// The program `easylabs-worker` of this computer, for the scenario field `real_worker`.
pub fn real_worker() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_easylabs-fake-ssh"))
        .with_file_name(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
    assert!(
        program.is_file(),
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker` \
         (`cargo test --workspace` builds it)",
        program.display()
    );
    program
}

pub struct Lab {
    pub dir: TempDir,
    pub home: PathBuf,
    pub root: PathBuf,
    pub client: PathBuf,
    pub key: PathBuf,
    /// The clock of every runtime of the lab. It stands unless a test moves it on, so that
    /// no time limit runs out because the computer is slow.
    pub clock: Arc<ManualClock>,
}

impl Lab {
    pub fn new(name: &str) -> Self {
        Self::with(name, json!({}))
    }

    /// A machine whose scenario starts with the given fields.
    pub fn with(name: &str, scenario: Value) -> Self {
        let dir = TempDir::new(name);
        let home = dir.path().join("bin");
        let root = dir.path().join("machine");
        std::fs::create_dir_all(&home).expect("bin folder");
        std::fs::create_dir_all(&root).expect("machine folder");
        let client = home.join(if cfg!(windows) { "ssh.exe" } else { "ssh" });
        let original = env!("CARGO_BIN_EXE_easylabs-fake-ssh");
        if std::fs::hard_link(original, &client).is_err() {
            std::fs::copy(original, &client).expect("copy of the test double");
        }
        let key = dir.file("id test key", b"not a key: the test double never reads it");
        let lab = Self {
            dir,
            home,
            root,
            client,
            key,
            clock: Arc::new(ManualClock::new()),
        };
        lab.set(scenario);
        lab
    }

    /// Writes the scenario: the standard fields, then those of `patch` on top.
    pub fn set(&self, patch: Value) {
        let mut scenario = json!({
            "root": self.root,
            "user": "anna",
            "host": "lab.example",
            "port": "2222",
            "key": self.key,
        });
        if let (Some(base), Some(extra)) = (scenario.as_object_mut(), patch.as_object()) {
            for (key, value) in extra {
                base.insert(key.clone(), value.clone());
            }
        }
        std::fs::write(self.home.join("scenario.json"), scenario.to_string()).expect("scenario");
    }

    pub fn target(&self) -> SshTarget {
        SshTarget {
            host: "lab.example".to_owned(),
            port: 2222,
            user: "anna".to_owned(),
            key_file: Some(self.key.clone()),
            work_dir: RemotePath::new(WORK_DIR).expect("work dir"),
        }
    }

    pub fn settings(&self) -> SshSettings {
        SshSettings {
            client: self.client.clone(),
            known_hosts_file: None,
            user_config: None,
            alive_interval: Duration::from_secs(5),
            alive_count: 3,
            diagnostic_bytes: 4096,
            io_step_bytes: 4096,
            max_transfer_bytes: 1 << 20,
        }
    }

    pub fn runtime(&self) -> SshRuntime {
        self.runtime_with(super::limits())
    }

    pub fn runtime_with(&self, limits: RemoteLimits) -> SshRuntime {
        SshRuntime::new(self.target(), self.settings(), limits)
            .expect("runtime")
            .with_clock(self.clock.clone())
    }

    /// A runtime for files as large as those of a run with the real worker.
    pub fn roomy_runtime(&self) -> SshRuntime {
        let settings = SshSettings {
            max_transfer_bytes: LARGEST,
            io_step_bytes: 64 * 1024,
            ..self.settings()
        };
        let limits = RemoteLimits {
            max_transfer_bytes: LARGEST,
            ..super::limits()
        };
        SshRuntime::new(self.target(), settings, limits)
            .expect("runtime")
            .with_clock(self.clock.clone())
    }

    /// The file of the simulated machine behind a path on it.
    pub fn file(&self, remote: &str) -> PathBuf {
        let mut path = self.root.clone();
        path.extend(remote.trim_start_matches('/').split('/'));
        path
    }

    /// What the test double found wrong with the calls (empty if nothing).
    pub fn violations(&self) -> String {
        std::fs::read_to_string(self.home.join("violations.txt")).unwrap_or_default()
    }

    /// The arguments of every call of `ssh`, in order.
    pub fn calls(&self) -> Vec<Vec<String>> {
        Self::records(&self.home.join("invocations.jsonl"))
            .into_iter()
            .map(|record| record.args)
            .collect()
    }

    /// Every call of `ssh` with its working folder and the names of its environment.
    pub fn sessions(&self) -> Vec<Started> {
        Self::records(&self.home.join("invocations.jsonl"))
    }

    /// Every question the runtime asked the client about itself (`-V`, `-G`), in order.
    pub fn probes(&self) -> Vec<Started> {
        Self::records(&self.home.join("probes.jsonl"))
    }

    fn records(file: &std::path::Path) -> Vec<Started> {
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|value| Started {
                args: strings(&value["args"]),
                folder: PathBuf::from(value["cwd"].as_str().unwrap_or_default()),
                environment: strings(&value["env"]),
            })
            .collect()
    }
}

/// One start of the test double: its arguments, its working folder and the names of the
/// variables of its environment.
pub struct Started {
    pub args: Vec<String>,
    pub folder: PathBuf,
    pub environment: Vec<String>,
}

impl Lab {
    /// How often the machine fell silent so far (`hang`, or a follow that hangs).
    pub fn silences(&self) -> usize {
        std::fs::read_to_string(self.home.join("silences.txt"))
            .unwrap_or_default()
            .matches('\n')
            .count()
    }

    /// Waits until the machine has fallen silent `count` times; panics after a long wait.
    pub fn wait_for_silences(&self, count: usize) {
        let started = Instant::now();
        while self.silences() < count {
            assert!(
                started.elapsed() < PATIENCE,
                "the machine did not fall silent"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Holds call number `call` of the client (counted from 1 over the life of the lab),
    /// gives `cancel` while it is held, and then lets it go on: as a broken connection with
    /// `cut`, else as it would have. The runtime may notice the cancel first and end the
    /// call itself; both have to end the operation as a cancel.
    pub fn cancel_at_call(&self, call: u64, cut: bool, cancel: &Cancel) -> CancelHelper {
        self.set(json!({
            "hold_call": call,
            "hold_then": if cut { "break" } else { "go on" },
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let held = self.home.join("held.txt");
        let release = self.home.join("release.txt");
        let cancel = cancel.clone();
        let thread = thread::spawn(move || {
            let started = Instant::now();
            loop {
                if held.exists() {
                    cancel.cancel();
                    std::fs::write(&release, "go").expect("release the call");
                    return true;
                }
                if stopped.load(Ordering::SeqCst) {
                    return false;
                }
                assert!(started.elapsed() < PATIENCE, "the call was never held");
                thread::sleep(Duration::from_millis(1));
            }
        });
        CancelHelper {
            stop,
            thread: Some(thread),
        }
    }

    /// Lets `idle` pass on the clock of the lab each time the machine falls silent, until
    /// the returned keeper is stopped.
    ///
    /// The clock is moved on only once the runtime has read it twice after the machine fell
    /// silent: the first reading may be the one that starts the wait for output, the second
    /// comes from the loop that looks for silence. So the time of the silence counts from
    /// the start of the wait, and the limit runs out exactly once for each silence.
    pub fn keep_silence(&self, idle: Duration) -> SilenceKeeper {
        let stop = Arc::new(AtomicBool::new(false));
        let clock = Arc::clone(&self.clock);
        let silences = self.home.join("silences.txt");
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let count = || {
                std::fs::read_to_string(&silences)
                    .unwrap_or_default()
                    .matches('\n')
                    .count()
            };
            let mut handled = 0;
            while !stopped.load(Ordering::SeqCst) {
                if count() > handled {
                    let seen = clock.reads();
                    while clock.reads() < seen + 2 && !stopped.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(1));
                    }
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    clock.advance(idle);
                    handled += 1;
                } else {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            handled
        });
        SilenceKeeper {
            stop,
            thread: Some(thread),
        }
    }
}

/// The helper of [`Lab::cancel_at_call`].
pub struct CancelHelper {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<bool>>,
}

impl CancelHelper {
    /// Stops the helper and returns whether it held the call and gave the cancel.
    pub fn gave(mut self) -> bool {
        self.stop.store(true, Ordering::SeqCst);
        self.thread
            .take()
            .is_some_and(|thread| thread.join().expect("cancel helper"))
    }
}

impl Drop for CancelHelper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The helper of [`Lab::keep_silence`].
pub struct SilenceKeeper {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<usize>>,
}

impl SilenceKeeper {
    /// Stops the helper and returns how many silences it let pass.
    pub fn stop(mut self) -> usize {
        self.stop.store(true, Ordering::SeqCst);
        self.thread
            .take()
            .map_or(0, |thread| thread.join().expect("silence keeper"))
    }
}

impl Drop for SilenceKeeper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
