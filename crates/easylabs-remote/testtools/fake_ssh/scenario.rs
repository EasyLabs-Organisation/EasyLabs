//! What the test double should pretend, read from `scenario.json` next to the program.

use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// The simulated run of the worker.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RunScript {
    pub steps: u64,
    pub step_ms: u64,
    pub checkpoint_every: u64,
    pub checkpoint_bytes: usize,
}

impl Default for RunScript {
    fn default() -> Self {
        Self {
            steps: 6,
            step_ms: 120,
            checkpoint_every: 3,
            checkpoint_bytes: 3000,
        }
    }
}

/// Everything a test can set. Empty text means "the normal case".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Scenario {
    /// The folder that stands for `/` on the machine.
    pub root: PathBuf,
    /// If not empty: the user, the host, the port and the key the client has to be given.
    pub user: String,
    pub host: String,
    pub port: String,
    pub key: String,
    pub unreachable: bool,
    /// The client complains about the key file, naming its path in three forms, and the
    /// connection then closes.
    pub noisy_key: bool,
    /// With `noisy_key`: the path is also named in upper case, as a client on Windows may
    /// write it.
    pub noisy_key_upper: bool,
    /// `rm -f` leaves files that end in `.part` where they are.
    pub keep_part: bool,
    /// The fixed script with this tag (`size`, `hash`, ...) writes to standard error
    /// without end.
    pub stderr_flood: String,
    /// `unknown` or `changed`; else the machine key is known.
    pub host_key: String,
    /// `rejected` or `password_only`; else the login works.
    pub auth: String,
    /// The name of the graphics card; empty for none.
    pub gpu: String,
    pub gpu_broken: bool,
    /// What `nvidia-smi` prints in place of the line of `gpu`; empty for the usual line.
    pub smi_says: String,
    /// The code `nvidia-smi` ends with when it prints `smi_says`.
    pub smi_code: u8,
    /// `nvidia-smi` falls silent and does not end.
    pub smi_hangs: bool,
    /// The machine is a container with the first version of control groups: the limit of its
    /// memory is in another file, and it is another one.
    pub older_container: bool,
    pub readonly_work: bool,
    /// `windows` answers like `cmd.exe` without `uname`, `powershell` like PowerShell,
    /// `mingw` like Git Bash on Windows, `mac` like macOS, `banner` like Linux with a greeting
    /// on standard output first.
    pub system: String,
    /// What the login shell of the account prints on standard output before every command, as a
    /// line of greeting in the files it reads does.
    pub shell_says: String,
    /// Fetches are slowed by this many milliseconds per step.
    pub slow_get_ms: u64,
    pub corrupt_get: bool,
    /// The machine has no `sha256sum`, only `shasum` (which the hash script falls back to).
    pub no_sha256sum: bool,
    /// Bytes after which a cut upload stops.
    pub put_cut_bytes: u64,
    /// Lines a cut follow prints before the connection breaks.
    pub follow_cut_after: u64,
    /// The connection breaks in the middle of a line.
    pub follow_cut_mid_line: bool,
    /// Where the connection to a command of the worker breaks, the client itself is ended from
    /// outside instead, as by the system of this computer when somebody signs out.
    pub client_killed: bool,
    /// Counters: how many times a fault still happens. The names are `put_cut`,
    /// `put_short`, `get_cut`, `get_short`, `sha_wrong`, `start_cut`, `follow_cut`,
    /// `follow_hang`, and with the real worker `follow_lost` and `cancel_lost`: the connection
    /// breaks before the worker does what it was asked.
    pub counts: HashMap<String, u32>,
    pub run: RunScript,
    /// The call of this number (counted from 1 in `invocations.jsonl`) writes `held.txt`
    /// and waits until the test writes `release.txt`; 0 for none.
    pub hold_call: u64,
    /// After the hold: `break` ends the call as a broken connection; else it goes on.
    pub hold_then: String,
    /// What `-V` prints; empty for an OpenSSH client of today.
    pub client_version: String,
    /// `-F none` is read as a file named `none` in the working folder, as a client may do
    /// that does not know the word.
    pub none_is_a_file: bool,
    /// `-G` fails, as on a client that does not know it.
    pub no_print_config: bool,
    /// What the SSH server greets with (`Banner`): the client prints it on standard error
    /// after the check of the machine key and before the login.
    pub banner: String,
    /// The fixed script with this tag (`size`, `put`, ...) does nothing but write one byte
    /// to standard error every 50 milliseconds.
    pub trickle: String,
    /// What the worker writes on standard error when a follow begins.
    pub follow_noise: String,
    /// The program `easylabs-worker` of this computer: it runs in place of the simulated
    /// worker, with the paths on the machine turned into those that stand for them. Empty for
    /// the simulated one.
    pub real_worker: PathBuf,
    /// The real worker names each checkpoint under `files/x/` instead of `staging/`, as a machine
    /// that lies about its files can. The file lies there too.
    pub wrong_folder: bool,
    /// The data of a run have other bytes by the time the real worker starts, as on a disk that
    /// fails: the run ends before its first step.
    pub spoils_data: bool,
    /// What a follow of the real worker prints comes in one piece once the worker has said all of
    /// it, and the connection takes this many milliseconds to close after that; 0 for one that
    /// passes on every line as it comes.
    pub closes_after_ms: u64,
    /// Every call of the worker ends with this code before its first word, as where the system
    /// cannot load the program; 0 for a worker that runs.
    pub worker_ends_with: u8,
}

impl Scenario {
    pub fn load(home: &Path) -> Self {
        std::fs::read(home.join("scenario.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Whether a fault named `name` still has to happen now; counts it down.
    pub fn take(&self, home: &Path, name: &str) -> bool {
        let file = home.join("state").join(name);
        let left = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .unwrap_or_else(|| self.counts.get(name).copied().unwrap_or(0));
        if left == 0 {
            return false;
        }
        let _ = std::fs::create_dir_all(home.join("state"));
        let _ = std::fs::write(&file, (left - 1).to_string());
        true
    }

    /// The path on this computer that stands for a path on the machine.
    pub fn map(&self, remote: &str) -> Option<PathBuf> {
        let rest = remote.strip_prefix('/')?;
        let mut path = self.root.clone();
        for segment in rest.split('/') {
            if segment == ".." || segment.is_empty() {
                return None;
            }
            path.push(segment);
        }
        Some(path)
    }
}
