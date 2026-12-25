//! Computing on another machine: one that is reached over SSH, which the programs use, or one of
//! Google Colab, which they do not use yet.
//!
//! [`RemoteRuntime`] is what EasyLabs needs from a remote place: sign in, get a machine,
//! move files with checksums, run commands with live output, release the machine. Every
//! method blocks, takes a [`Cancel`] and is bounded by [`RemoteLimits`], which the caller
//! fills; the few counts a remote could otherwise drive without end are bounded in
//! `limits.rs`.
//!
//! Five rules hold for every way out of this crate, each decided in one place:
//!
//! - Errors and records hold no free text (`closed.rs`): a [`RemoteError`] and the phases
//!   and transfers of a run are built from fixed texts of this crate, numbers, enums and
//!   checked short codes ([`PlainCode`]) only, never from text of a server, of a machine
//!   or of the `ssh` program, a name, an address, a folder or a secret. What a machine
//!   prints for the person travels apart, as [`RemoteText`].
//! - A cancelled call ends as a cancel (`cancel.rs`): every method of both runtimes
//!   passes its result through [`Cancel`] at its one exit, so after a cancel the result is
//!   [`RemoteError::Cancelled`], or an error that says what the call left behind with the
//!   cancel as its cause ([`RemoteError::is_cancelled`]).
//! - No secret shows in any encoding in text of a remote that is passed on (`redact.rs`),
//!   as a second line of defence.
//! - No text of a remote that would change how other text shows is taken over as data
//!   (`remote_text.rs`).
//! - Nothing a remote sends grows or repeats without a bound (`limits.rs`).
//!
//! [`ColabRuntime`] implements it with the documented Colab API and the Jupyter server of
//! each Colab machine. The person signs in with their own Google sign-in client
//! ([`OAuthClient`]); the lasting sign-in is kept in a [`TokenStore`] of the system
//! ([`WindowsCredentialStore`] on Windows), and no token ever shows in an error or a
//! debug output ([`Secret`]).
//!
//! [`SshRuntime`] implements it for a machine of the person's own, reached with the
//! `ssh` client of the system: key login only, the machine key always checked, no password
//! ever stored or passed.
//!
//! [`run_remote`] and [`follow_run`] carry out a training run on a machine with the
//! EasyLabs worker (its protocol: [`Frame`], [`FRAME_PREFIX`]): upload, start, follow the
//! events into a local copy that survives broken connections, fetch the checkpoints.
//! Live measurements of the machine arrive as [`ResourceSample`]s.
//!
//! [`MachineList`] keeps the machines the person entered, and [`RemoteMachine`] computes the
//! runs of the core on one of them.

mod cancel;
mod checksum;
mod clock;
mod closed;
mod colab;
mod course;
mod endpoint;
mod error;
mod error_code;
mod follow;
mod google_error;
mod http;
mod jupyter;
mod limits;
mod lines;
mod local_events;
mod machines;
mod metrics;
mod oauth;
mod partial;
mod random;
mod redact;
mod remote_path;
mod remote_text;
mod run;
mod runtime;
mod secret;
mod ssh;
mod store;
#[cfg(windows)]
mod store_windows;
mod timekeeping;
mod worker;
mod ws;

pub use cancel::Cancel;
pub use closed::{AuthMethods, PlainCode, RemoteText};
pub use colab::{COLAB_API, COLAB_SCOPE, ColabConfig, ColabRuntime, ColabSetup};
pub use endpoint::Endpoint;
pub use error::RemoteError;
pub use follow::follow_run;
pub use limits::{RemoteLimits, RetryPolicy};
pub use machines::{
    MACHINE_WORKER_VARIABLE, MachineCheck, MachineError, MachineList, RemoteMachine, SavedCard,
    SavedMachine, check_machine, check_machine_with, worker_for_machines, worker_size,
};
pub use metrics::{
    GpuSample, MemInfo, RESOURCES_SCHEMA_VERSION, ResourceSample, parse_cgroup_memory_max,
    parse_meminfo, parse_nvidia_smi,
};
pub use oauth::OAuthClient;
pub use remote_path::RemotePath;
pub use run::{
    RunObserver, RunOutcome, RunPhase, RunPlan, Upload, cancel_run, prepare_run, remove_run,
    run_remote, start_run,
};
pub use runtime::{
    Accelerator, AccountStatus, CommandEnd, Flow, Lane, Machine, MachineId, MachineOffer,
    MachineRequest, MachineStatus, OutputLine, ProviderInfo, RemoteCommand, RemoteRuntime, Shape,
    SignInStep, SignInUi, Tier, Transfer,
};
pub use secret::Secret;
#[cfg(feature = "fake-ssh-for-tests")]
pub use ssh::ssh_reader_threads;
pub use ssh::{ConnectionReport, SshRuntime, SshSettings, SshTarget, system_ssh_client};
pub use store::{MemoryTokenStore, TokenStore};
#[cfg(windows)]
pub use store_windows::WindowsCredentialStore;
pub use timekeeping::{Clock, ManualClock, SystemClock};
pub use worker::{
    EndReason, FRAME_PREFIX, FollowSettings, Frame, cancel_command, follow_command, parse_frame,
    start_command,
};
