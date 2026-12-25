//! Shared parts of the tests: the fake server and helpers to reach it.
#![allow(dead_code)]

pub mod encodings;
pub mod fake;
pub mod fake_api;
pub mod fake_runtime;
pub mod http;
pub mod kernel;
pub mod scripted;
pub mod shells;
pub mod sim_run;
pub mod ssh;
pub mod time;
pub mod worker;

use easylabs_remote::{
    ColabConfig, ColabRuntime, Endpoint, FollowSettings, MemoryTokenStore, OAuthClient,
    RemoteLimits, RemotePath, RemoteRuntime, RetryPolicy, RunPlan, SignInStep, SignInUi, Upload,
};
use fake::Fake;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};

/// Small bounds, so that the tests run fast and fail fast.
pub fn limits() -> RemoteLimits {
    RemoteLimits {
        connect_timeout: Duration::from_secs(5),
        request_timeout: Duration::from_secs(10),
        transfer_stall_timeout: Duration::from_secs(5),
        output_idle_timeout: Duration::from_secs(2),
        checksum_timeout: Duration::from_secs(20),
        poll_interval: Duration::from_millis(10),
        sign_in_timeout: Duration::from_secs(10),
        create_timeout: Duration::from_secs(10),
        operation_wait: Duration::from_secs(1),
        token_refresh_margin: Duration::from_secs(60),
        max_response_bytes: 1 << 20,
        max_line_bytes: 64 * 1024,
        upload_chunk_bytes: 10_000,
        max_transfer_bytes: 1 << 24,
        retry: RetryPolicy {
            attempts: 3,
            first_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(40),
        },
    }
}

pub fn config(fake: &Fake) -> ColabConfig {
    let client = OAuthClient::from_google_json(&fake.client_file()).expect("client file");
    let mut config = ColabConfig::google(client).expect("Google endpoints");
    config.api = Endpoint::parse(&fake.base()).expect("api");
    config.client.revoke_uri = Endpoint::parse(&format!("{}/revoke", fake.base())).expect("revoke");
    config
}

pub fn colab(fake: &Fake, store: &MemoryTokenStore) -> ColabRuntime {
    colab_with(fake, store, limits())
}

pub fn colab_with(fake: &Fake, store: &MemoryTokenStore, limits: RemoteLimits) -> ColabRuntime {
    ColabRuntime::new(config(fake), limits, Box::new(store.clone())).expect("runtime")
}

/// What the simulated browser does with the sign-in address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserMode {
    /// Approves and lets the browser go to the local receiver.
    Visit,
    /// Approves, but the person pastes the address the browser shows instead.
    Paste,
    /// The person refuses consent.
    Deny,
    /// Something else on the computer calls the receiver first with a wrong state.
    ForgedFirst,
    /// Nothing happens.
    Nothing,
}

pub struct Browser<'a> {
    pub fake: &'a Fake,
    pub mode: BrowserMode,
    pub steps: Vec<SignInStep>,
    paste: Option<String>,
}

impl<'a> Browser<'a> {
    pub fn new(fake: &'a Fake, mode: BrowserMode) -> Self {
        Self {
            fake,
            mode,
            steps: Vec::new(),
            paste: None,
        }
    }
}

fn visit_later(url: String) {
    thread::spawn(move || http::browser_get(&url));
}

impl SignInUi for Browser<'_> {
    fn show(&mut self, step: &SignInStep) {
        self.steps.push(step.clone());
        let SignInStep::OpenAddress { url } = step else {
            return;
        };
        match self.mode {
            BrowserMode::Visit => visit_later(self.fake.approve(url)),
            BrowserMode::Paste => self.paste = Some(self.fake.approve(url)),
            BrowserMode::Deny => {
                let target = self.fake.approve(url);
                let (base, query) = target.split_once('?').unwrap_or((&target, ""));
                let state = http::parse_query(query)["state"].clone();
                visit_later(format!("{base}?error=access_denied&state={state}"));
            }
            BrowserMode::ForgedFirst => {
                let target = self.fake.approve(url);
                let (base, _) = target.split_once('?').unwrap_or((&target, ""));
                let forged = format!("{base}?state=forged&code=stolen");
                thread::spawn(move || {
                    http::browser_get(&forged);
                    thread::sleep(Duration::from_millis(50));
                    http::browser_get(&target);
                });
            }
            BrowserMode::Nothing => {}
        }
    }

    fn pasted_address(&mut self) -> Option<String> {
        self.paste.take()
    }
}

/// A runtime that has gone through the sign-in.
pub fn signed_in(fake: &Fake) -> (ColabRuntime, MemoryTokenStore) {
    let store = MemoryTokenStore::new();
    let mut runtime = colab(fake, &store);
    let mut browser = Browser::new(fake, BrowserMode::Visit);
    runtime
        .sign_in(&mut browser, &easylabs_remote::Cancel::new())
        .expect("sign-in");
    (runtime, store)
}

/// A folder below the system temporary folder, removed at the end of the test.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Directly in the temporary folder: a shared parent folder would stay behind.
        let path = std::env::temp_dir().join(format!(
            "easylabs-remote-tests-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temporary folder");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("write test file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A program that has just ended (the test double of `ssh` runs from this folder), or
        // a virus scanner, may hold a file for a moment: try again shortly instead of leaving
        // the folder behind. A link in the folder is removed itself, never followed.
        for _ in 0..40 {
            match std::fs::remove_dir_all(&self.0) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    thread::sleep(Duration::from_millis(50));
                }
                _ => return,
            }
        }
    }
}

pub fn remote(path: &str) -> RemotePath {
    RemotePath::new(path).expect("remote path")
}

/// The record of a partial copy that belongs to another version of another file.
pub fn other_record() -> String {
    let zeros = "0".repeat(64);
    format!(r#"{{"schema_version":2,"source":"{zeros}","sha256":"{zeros}"}}"#)
}

/// Bytes that are not all alike, so that a shifted or repeated piece shows.
pub fn pattern(length: usize, seed: u8) -> Vec<u8> {
    (0..length)
        .map(|index| {
            (index as u32)
                .wrapping_mul(2_654_435_761)
                .rotate_left(seed as u32) as u8
        })
        .collect()
}

pub const WORKER: &str = "/content/easylabs/bin/easylabs-worker";
pub const RUN_DIR: &str = "/content/easylabs/runs/run-1";
/// The folder everything of the run of [`plan`] lies in.
pub const RUN_FOLDER: &str = "/content/easylabs";

/// A run plan with a worker, a project archive and a job file in `dir`.
pub fn plan(dir: &TempDir) -> RunPlan {
    let worker = dir.file("easylabs-worker", &pattern(25_000, 3));
    let project = dir.file("project.tar", &pattern(12_345, 5));
    let job = dir.file("job.json", br#"{"schema_version":1}"#);
    RunPlan {
        run_id: "run-1".to_owned(),
        folder: remote(RUN_FOLDER),
        worker: Upload {
            local: worker,
            remote: remote(WORKER),
        },
        files: vec![
            Upload {
                local: project,
                remote: remote(&format!("{RUN_DIR}/project.tar")),
            },
            Upload {
                local: job,
                remote: remote(&format!("{RUN_DIR}/job.json")),
            },
        ],
        job: remote(&format!("{RUN_DIR}/job.json")),
        run_dir: remote(RUN_DIR),
        events: remote(&format!("{RUN_DIR}/events.jsonl")),
        local_events: dir.path().join("events.jsonl"),
        local_checkpoints: dir.path().join("checkpoints"),
        only_in: None,
        max_checkpoint_bytes: 1 << 24,
        max_file_bytes: u64::MAX,
        follow: FollowSettings {
            heartbeat: Duration::from_millis(100),
            resources_every: Duration::from_millis(40),
        },
        max_reconnects: 3,
        cancel_grace: Duration::from_secs(5),
    }
}
