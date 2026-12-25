//! The interface of a remote place to compute, and the values it works with.
//!
//! Colab implements it first ([`ColabRuntime`](crate::ColabRuntime)); a machine reached
//! over SSH can implement it later. Every method blocks, so the caller runs it on a thread
//! of its own and passes results to the interface. Every method takes a [`Cancel`] and is
//! bounded by the [`RemoteLimits`](crate::RemoteLimits) of the runtime.

use crate::{
    Cancel, Clock, PlainCode, RemoteError, RemoteLimits, RemotePath, RemoteText, SystemClock,
};
use std::{fmt, path::Path, sync::Arc};

/// What kind of remote place this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderInfo {
    /// A short fixed id, such as `"colab"`.
    pub id: &'static str,
    /// The name to show.
    pub name: &'static str,
    /// Where the provider explains its terms and limits.
    pub help_url: &'static str,
}

/// The plan of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tier {
    /// No paid plan.
    Free,
    /// Colab Pro.
    Pro,
    /// Colab Pro+.
    ProPlus,
    /// A plan this build does not know.
    Other,
}

/// Whether someone is signed in, and with which plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatus {
    /// Whether a sign-in is stored.
    pub signed_in: bool,
    /// The plan, if signed in and the provider said.
    pub tier: Option<Tier>,
}

/// A step of the sign-in that an interface shows. Its debug output leaves out the address.
#[derive(Clone, PartialEq, Eq)]
pub enum SignInStep {
    /// Open this address in the browser of the person, and show it for copying in case no
    /// browser opens. The sign-in waits for the browser to come back to a receiver on
    /// 127.0.0.1, or for the address the browser ended on to be pasted
    /// ([`SignInUi::pasted_address`]).
    OpenAddress {
        /// The address of Google's sign-in page.
        url: String,
    },
    /// The browser came back with a code; it is being exchanged for tokens.
    CodeReceived,
    /// The sign-in is done and stored.
    Done,
}

/// The part of the interface that takes part in the sign-in.
pub trait SignInUi {
    /// Shows a step.
    fn show(&mut self, step: &SignInStep);

    /// The address the browser ended on, if the person pasted one since the last call.
    /// Asked about once per poll interval while the sign-in waits.
    fn pasted_address(&mut self) -> Option<String>;
}

/// The compute device of a machine.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Accelerator {
    /// Processors only.
    Cpu,
    /// A graphics card, by the provider's name (`T4`, `L4`, `A100`, ...). An SSH machine
    /// names its card as `nvidia-smi` does, as a plain code (`Tesla T4` is `Tesla-T4`).
    Gpu(PlainCode),
    /// A tensor processor, by the provider's name. EasyLabs has no worker for it yet.
    Tpu(PlainCode),
}

impl fmt::Display for Accelerator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cpu => formatter.write_str("CPU"),
            Self::Gpu(name) => write!(formatter, "GPU {name}"),
            Self::Tpu(name) => write!(formatter, "TPU {name}"),
        }
    }
}

/// The memory of a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The standard amount of memory.
    Standard,
    /// More memory (paid plans).
    HighMemory,
}

/// A kind of machine the provider has, and whether the account may have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineOffer {
    /// The device.
    pub accelerator: Accelerator,
    /// The memory.
    pub shape: Shape,
    /// Whether the account may have it now.
    pub eligible: bool,
}

/// The machine a caller wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineRequest {
    /// The device.
    pub accelerator: Accelerator,
    /// The memory.
    pub shape: Shape,
    /// The version of the system image, if a fixed one is wanted; else the latest.
    pub image_version: Option<String>,
}

/// The name of a machine, as the provider gave it.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MachineId(String);

impl MachineId {
    /// A machine name.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MachineId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The debug output of the values that hold a name, an address or a path leaves it out:
/// a machine of SSH is named after its account and address, and a path on it may hold
/// the name of the account. The other values of this module hold no free text.
impl fmt::Debug for MachineId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MachineId(..)")
    }
}

impl fmt::Debug for RemoteCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteCommand")
            .field("args", &self.args.len())
            .field("lane", &self.lane)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for SignInStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenAddress { .. } => formatter.write_str("OpenAddress { .. }"),
            Self::CodeReceived => formatter.write_str("CodeReceived"),
            Self::Done => formatter.write_str("Done"),
        }
    }
}

/// A machine of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// Its name.
    pub id: MachineId,
    /// Its device.
    pub accelerator: Accelerator,
    /// Its memory.
    pub shape: Shape,
    /// The version of its system image, if the provider gave a plain one.
    pub image_version: Option<PlainCode>,
    /// Whether EasyLabs created it (others were started elsewhere, for example in the
    /// browser, and EasyLabs should not stop them without asking).
    pub created_by_easylabs: bool,
}

/// What a machine is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineStatus {
    /// It exists and can be reached.
    Running(Machine),
    /// It does not exist any more.
    Gone,
}

/// Commands that must not wait for each other run in different lanes. Colab gives each
/// lane a kernel of its own; a provider without that may run them one after another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    /// Long commands, such as following a run.
    Main,
    /// Short commands next to a long one: start, cancel, checks.
    Control,
}

/// A program to run on the machine. Program and arguments may only hold plain characters
/// (see [`RemotePath`]); anything else is refused before it is sent.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteCommand {
    /// An absolute path or the plain name of a program on the search path.
    pub program: String,
    /// The arguments.
    pub args: Vec<String>,
    /// The lane it runs in.
    pub lane: Lane,
}

/// One line of output, without its line break: text of the machine, passed on apart from
/// errors and records (see [`RemoteText`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputLine {
    /// A line on standard output.
    Stdout(RemoteText),
    /// A line on standard error.
    Stderr(RemoteText),
}

impl OutputLine {
    /// A line on standard output.
    pub fn stdout(text: impl Into<String>) -> Self {
        Self::Stdout(RemoteText::new(text))
    }

    /// A line on standard error.
    pub fn stderr(text: impl Into<String>) -> Self {
        Self::Stderr(RemoteText::new(text))
    }

    /// The text of the line.
    pub fn text(&self) -> &RemoteText {
        match self {
            Self::Stdout(text) | Self::Stderr(text) => text,
        }
    }
}

/// What the reader of output wants next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Go on.
    Continue,
    /// Stop reading; the command is interrupted before its lane is used again.
    Stop,
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEnd {
    /// The command ended by itself, with its exit code if it is known.
    Exited {
        /// The exit code.
        code: Option<i32>,
    },
    /// The reader asked to stop.
    Stopped,
}

/// How far a transfer has come. The caller knows which file it asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Bytes moved and checked so far.
    pub done: u64,
    /// All bytes, if known.
    pub total: Option<u64>,
}

/// A remote place to compute.
pub trait RemoteRuntime: Send {
    /// What kind of place this is.
    fn provider(&self) -> ProviderInfo;

    /// The limits this runtime works with.
    fn limits(&self) -> &RemoteLimits;

    /// The clock its time limits are measured with: the clock of the system unless the
    /// runtime was given another one.
    fn clock(&self) -> Arc<dyn Clock> {
        Arc::new(SystemClock)
    }

    /// Whether someone is signed in, and the plan. Without a stored sign-in this makes no
    /// request. The stored sign-in is read again each time, so every runtime that shares a
    /// store shows the same state: a sign-in or sign-out of another window counts at once.
    fn account(&mut self, cancel: &Cancel) -> Result<AccountStatus, RemoteError>;

    /// Signs in through the browser of the person and stores the sign-in.
    fn sign_in(
        &mut self,
        ui: &mut dyn SignInUi,
        cancel: &Cancel,
    ) -> Result<AccountStatus, RemoteError>;

    /// Withdraws the stored sign-in at the provider and forgets it. A sign-in another window
    /// stored meanwhile is kept. If the provider did not confirm the withdrawal, the sign-in
    /// is forgotten all the same and the error is [`RemoteError::SignedOutLocallyOnly`].
    fn sign_out(&mut self, cancel: &Cancel) -> Result<(), RemoteError>;

    /// The kinds of machines and whether the account may have them.
    fn offers(&mut self, cancel: &Cancel) -> Result<Vec<MachineOffer>, RemoteError>;

    /// Asks for a machine and waits until it is ready.
    fn acquire(
        &mut self,
        request: &MachineRequest,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError>;

    /// The machines of the account, also those started elsewhere.
    fn machines(&mut self, cancel: &Cancel) -> Result<Vec<Machine>, RemoteError>;

    /// What a machine is doing.
    fn status(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError>;

    /// Stops a machine; everything on it is lost. A machine that is already gone is fine.
    fn release(&mut self, machine: &MachineId, cancel: &Cancel) -> Result<(), RemoteError>;

    /// Sends a local file to the machine, creating its folders, and returns the SHA-256 of
    /// what was sent (64 lower-case hex digits). An existing file is replaced.
    fn upload(
        &mut self,
        machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError>;

    /// Fetches a file of the machine and returns its SHA-256.
    ///
    /// The bytes go to `<to>.part` first and get the name `to` only when complete and, if
    /// `expected_sha256` is given, checked. A `.part` file left by an earlier attempt is
    /// continued. An existing `to` is never replaced, and neither is a `.part` file of
    /// another program: the bytes then go to `<to>.easylabs.part`. A wrong checksum removes
    /// the partial copy.
    fn download(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        to: &Path,
        expected_sha256: Option<&str>,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError>;

    /// Refuses from now on to fetch a file of more than `bytes` bytes, before anything of it is
    /// fetched. A runtime that does not learn the size of a file first ignores this;
    /// [`RemoteLimits::max_transfer_bytes`](crate::RemoteLimits::max_transfer_bytes) holds
    /// always.
    fn limit_downloads(&mut self, _bytes: u64) {}

    /// The SHA-256 checksum of a file on the machine, as 64 lower-case hex digits,
    /// computed the same way the transfers check their files (on an SSH machine with
    /// `sha256sum` or else `shasum -a 256`). A missing file is
    /// [`RemoteError::RemoteFileMissing`].
    fn checksum(
        &mut self,
        machine: &MachineId,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError>;

    /// Runs a command and hands each line of output to `output` as soon as it is
    /// complete. Ends when the command ends, when `output` says [`Flow::Stop`], when
    /// nothing arrives for [`RemoteLimits::output_idle_timeout`](crate::RemoteLimits)
    /// ([`RemoteError::Disconnected`]) or when cancelled ([`RemoteError::Cancelled`]).
    /// A command that did not end by itself is interrupted before its lane runs the next.
    fn execute(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError>;
}
