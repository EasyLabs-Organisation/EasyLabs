//! The errors of this crate. Each kind has a stable code and a message that says what to do.
//!
//! An error holds fixed texts of this crate, numbers and the closed values of `closed.rs`
//! only: never text of a server, of a machine or of the `ssh` program, never the name of
//! a machine or of an account, an address, a folder or a secret. So its message and its
//! debug output can go into a window, a log or a report as they are. The test
//! `tests/closed_errors.rs` holds every field to that.
//!
//! The person knows which machine, which account and which file they asked for; the
//! interface shows those from its own values next to the message.

use crate::{
    closed::{AuthMethods, OrNone, PlainCode},
    error_code::{io_kind, secured},
};
use std::io::ErrorKind;

/// Why a remote operation failed. Each kind has a stable code `EL-REMOTE-<NNN>`.
///
/// Its `Display` is the message for the window and for a record alike; the debug output
/// is the code and the message.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteError {
    /// The sign-in client is missing or its file cannot be used.
    #[error(
        "the Google sign-in client is not set up ({reason}); create a client of type \"Desktop app\" in the Google Cloud console and save its JSON file in the EasyLabs settings"
    )]
    ClientNotConfigured {
        /// What is wrong with it.
        reason: &'static str,
    },
    /// Nobody is signed in.
    #[error("you are not signed in to Google; sign in first")]
    NotSignedIn,
    /// The person refused the consent screen.
    #[error("Google reports that access was not granted; sign in again and allow access to Colab")]
    ConsentDenied,
    /// The stored sign-in is no longer valid (expired, revoked, or the client changed).
    #[error(
        "the Google sign-in has expired or was withdrawn; sign in again (a project in testing mode lets a sign-in live for 7 days)"
    )]
    SignInExpired,
    /// The sign-in failed for another reason.
    #[error("the Google sign-in failed: {reason} (error code of Google: {})", OrNone(.code))]
    SignInFailed {
        /// What happened.
        reason: &'static str,
        /// The error code Google gave, if it is a plain code.
        code: Option<PlainCode>,
    },
    /// Nobody finished the sign-in in time.
    #[error("the sign-in was not finished in time; start it again")]
    SignInTimedOut,
    /// The token store of the system refused.
    #[error("the sign-in could not be stored or read: {reason}")]
    TokenStore {
        /// What failed.
        reason: &'static str,
    },
    /// The account may not use this machine.
    #[error("your account cannot use a machine of this type; choose one that is offered to you")]
    NotEligible,
    /// No machine of this type is free.
    #[error(
        "Colab has no free machine of this type right now (reason: {}); try another type or later",
        OrNone(.reason)
    )]
    NoCapacity {
        /// The machine-readable reason, if Colab gave a plain one.
        reason: Option<PlainCode>,
    },
    /// The usage quota of the account is used up.
    #[error(
        "your Colab usage limit is used up (reason: {}); wait, or add compute units to your Colab account",
        OrNone(.reason)
    )]
    QuotaExhausted {
        /// The machine-readable reason, if Colab gave a plain one.
        reason: Option<PlainCode>,
    },
    /// The account has as many machines as it may have.
    #[error(
        "you already have as many Colab machines as allowed (reason: {}); stop one you no longer need",
        OrNone(.reason)
    )]
    TooManyMachines {
        /// The machine-readable reason, if Colab gave a plain one.
        reason: Option<PlainCode>,
    },
    /// Colab refused the machine for a reason this build does not know.
    #[error(
        "Colab cannot give you this machine now (reason: {}); Colab names as causes no free machine, a used-up usage limit, or too many machines; try another type or later",
        OrNone(.reason)
    )]
    RuntimeRefused {
        /// The machine-readable reason, if Colab gave a plain one.
        reason: Option<PlainCode>,
    },
    /// Too many requests in a short time.
    #[error("Colab asks to slow down: too many requests; try again in a minute")]
    RateLimited {
        /// How long Colab asked to wait, if it said so, in milliseconds.
        retry_after_ms: Option<u64>,
    },
    /// The machine no longer exists.
    #[error(
        "the machine is gone (stopped by you, by its provider, or after its time limit); start a new one"
    )]
    MachineGone,
    /// Google refused the request for lack of a permission.
    #[error(
        "Google refused the request (reason: {}); if the reason is SERVICE_DISABLED, switch on the Colab API in your Google Cloud project",
        OrNone(.reason)
    )]
    PermissionDenied {
        /// The machine-readable reason, if Google gave a plain one.
        reason: Option<PlainCode>,
    },
    /// The service is not available right now.
    #[error("Colab is not available right now (reason: {}); try again later", OrNone(.reason))]
    Unavailable {
        /// The machine-readable reason, if the server gave a plain one.
        reason: Option<PlainCode>,
    },
    /// Another answer the API should not give.
    #[error(
        "the Colab API answered with status {http_status} (status name: {}, reason: {})",
        OrNone(.status),
        OrNone(.reason)
    )]
    Api {
        /// The HTTP status code.
        http_status: u16,
        /// The status name, if the answer had a plain one.
        status: Option<PlainCode>,
        /// The machine-readable reason, if the answer had a plain one.
        reason: Option<PlainCode>,
    },
    /// The network failed.
    #[error("the connection failed: {reason}{}; check the internet connection", io_kind(.kind))]
    Network {
        /// What failed.
        reason: &'static str,
        /// The kind of error the system reported, if it reported one.
        kind: Option<ErrorKind>,
    },
    /// A time limit was reached.
    #[error("{what} took longer than its time limit")]
    TimedOut {
        /// What took too long.
        what: &'static str,
    },
    /// The caller cancelled.
    #[error("cancelled")]
    Cancelled,
    /// An address would be reached without encryption, or is no address.
    #[error("the address is refused: {reason}; only https addresses are used")]
    Insecure {
        /// Why.
        reason: &'static str,
    },
    /// The limits given by the caller cannot work.
    #[error("the limit {field} is invalid: {reason}")]
    Limits {
        /// The field.
        field: &'static str,
        /// Why.
        reason: &'static str,
    },
    /// A file on the machine does not exist.
    #[error("the file does not exist on the machine")]
    RemoteFileMissing,
    /// A transfer failed.
    #[error("the transfer failed: {reason}")]
    Transfer {
        /// What failed.
        reason: &'static str,
    },
    /// The bytes that arrived are not the expected ones.
    #[error("the file arrived damaged (its checksum is not the expected one); nothing was kept")]
    ChecksumMismatch,
    /// A local file could not be read or written.
    #[error("a local file could not be used: {reason}{}", io_kind(.kind))]
    LocalFile {
        /// What failed.
        reason: &'static str,
        /// The kind of error the system reported, if it reported one.
        kind: Option<ErrorKind>,
    },
    /// A path on the machine is not acceptable.
    #[error("a path on the machine is refused: {reason}")]
    InvalidRemotePath {
        /// Why.
        reason: &'static str,
    },
    /// A command argument is not acceptable.
    #[error("a command argument is refused: {reason}")]
    InvalidArgument {
        /// Why.
        reason: &'static str,
    },
    /// The machine refused or failed the command.
    #[error("the machine could not run the command: {reason}")]
    CommandFailed {
        /// What happened.
        reason: &'static str,
        /// The exit code of the command, if it ended with one.
        exit_code: Option<i32>,
    },
    /// The kernel died or restarted while the command ran.
    #[error("the Python kernel on the machine stopped while the command ran")]
    KernelGone,
    /// The other side said something this build does not understand.
    #[error("the machine or the server sent something unexpected: {what}")]
    Protocol {
        /// What was wrong.
        what: &'static str,
    },
    /// The connection to a running command broke or went quiet.
    #[error("the connection to the machine broke: {reason}")]
    Disconnected {
        /// What happened.
        reason: &'static str,
    },
    /// The worker refused.
    #[error("the worker on the machine reported the error {code}")]
    Worker {
        /// Its code.
        code: PlainCode,
    },
    /// An event line is not a valid event, or the local event file is damaged.
    #[error("the events of the run are damaged ({code}){}", line_of(.line))]
    Events {
        /// The code of the `easylabs-ir` error.
        code: &'static str,
        /// The line of the local event file, if the damage is there.
        line: Option<u64>,
    },
    /// Following a run broke too often without progress.
    #[error(
        "the connection to the run broke {reconnects} times in a row (the last time: {last}); the run may still be going, follow it again later"
    )]
    GaveUp {
        /// How often in a row.
        reconnects: u32,
        /// The last reason.
        last: Box<RemoteError>,
    },
    /// The caller let go of the run ([`Cancel::leave`](crate::Cancel::leave)).
    #[error(
        "the connection to the run was closed as you asked; the run goes on on the machine, follow it again later"
    )]
    LetGo,
    /// Something failed after the run was started (`cause`); the run on the machine was
    /// then asked to stop, and the worker confirmed that it is not running any more.
    #[error("{cause}; the run on the machine was stopped")]
    RunStopped {
        /// What failed.
        cause: Box<RemoteError>,
    },
    /// Something failed after the run was started (`cause`), and stopping the run failed
    /// too (`stop`): the run may still be going on the machine, which may cost compute time.
    #[error(
        "{cause}; stopping the run on the machine failed too ({stop}), so it may still be running and using the machine and its compute time: follow it again, stop it, or release the machine"
    )]
    RunMayBeActive {
        /// What failed.
        cause: Box<RemoteError>,
        /// Why the stop failed.
        stop: Box<RemoteError>,
    },
    /// The run never started (`cause`), and the files sent for it could not be removed from
    /// the machine again.
    #[error(
        "{cause}; the files already sent for the run could not be removed, so they may still lie in the working folder on the machine: remove them there once it can be reached again"
    )]
    RunFilesLeft {
        /// Why the run did not start.
        cause: Box<RemoteError>,
    },
    /// A machine request was given up after it was sent (`cause`: cancelled, timed out,
    /// or its answer lost), and EasyLabs asked Colab to release the machine `machine` it
    /// had asked for; Colab accepted that.
    #[error(
        "the request for a machine was given up ({cause}); EasyLabs asked Colab to release the machine {machine} it had asked for, and Colab accepted"
    )]
    MachineRequestWithdrawn {
        /// Why the request was given up.
        cause: Box<RemoteError>,
        /// The name EasyLabs gave the machine it asked for.
        machine: PlainCode,
    },
    /// A machine request was given up after it was sent (`cause`), and releasing the
    /// machine it asked for failed (`release`): the machine may exist and use compute time.
    #[error(
        "the request for a machine was given up ({cause}), and releasing the machine {machine} failed too ({release}); it may exist and use your compute time: release it in the list of machines or in Colab"
    )]
    MachineMayExist {
        /// Why the request was given up.
        cause: Box<RemoteError>,
        /// The name EasyLabs gave the machine it asked for.
        machine: PlainCode,
        /// Why the release failed.
        release: Box<RemoteError>,
    },
    /// Signing out forgot the sign-in on this computer, but Google did not confirm that it
    /// withdrew it (`cause`): it was not reachable, refused, or the stored sign-in was not
    /// readable. The sign-in may still be valid at Google until it runs out.
    #[error(
        "you are signed out on this computer, but Google did not confirm that it withdrew the sign-in ({cause}); to withdraw it there, remove EasyLabs under Third-party apps in your Google account"
    )]
    SignedOutLocallyOnly {
        /// Why Google did not confirm it.
        cause: Box<RemoteError>,
    },
    /// The events of a run do not fit the run that was asked for (`reason`): another run,
    /// steps that go back, an end that the events do not show. Nothing after the last
    /// secured state was taken over.
    #[error(
        "the events do not fit the run ({reason}); {}; check the run on the machine and its local folder before you continue it",
        secured(*.last_step, *.last_checkpoint_step)
    )]
    EventsContradict {
        /// What does not fit.
        reason: &'static str,
        /// The step of the last event that fits, if any.
        last_step: Option<u64>,
        /// The step of the last checkpoint that fits, if any.
        last_checkpoint_step: Option<u64>,
    },
    /// The SSH client program cannot be started.
    #[error(
        "the SSH client cannot be started{}; install the OpenSSH client (on Windows: Settings, Apps, Optional features, OpenSSH Client) or choose the path of another one",
        io_kind(.kind)
    )]
    SshClientUnavailable {
        /// The kind of error the system reported, if it reported one.
        kind: Option<ErrorKind>,
    },
    /// A part of the SSH target or the SSH settings cannot be used.
    #[error("the SSH setting {field} is invalid: {reason}")]
    InvalidTarget {
        /// The field.
        field: &'static str,
        /// Why.
        reason: &'static str,
    },
    /// The key of the machine is not in the list of known machines.
    #[error(
        "the key of the machine is not known yet; EasyLabs never accepts a new machine key by itself: connect once with an SSH program, compare the fingerprint with the one the owner of the machine gives you, accept it, and try again. The SSH program writes the key into the list of your account; if you chose a list of your own in the SSH settings of EasyLabs, only that list counts, and the key has to be in it"
    )]
    HostKeyUnknown,
    /// The key of the machine differs from the one known for it.
    #[error(
        "the key of the machine has changed; this can mean that someone is intercepting the connection, or that the machine was set up again. Do not go on until the owner of the machine confirms it; if it was set up again, remove the old entry (ssh-keygen -R <machine>, for a port other than 22 ssh-keygen -R [<machine>]:<port>; add -f <file> if you chose a list of your own in the SSH settings of EasyLabs) and accept the new key"
    )]
    HostKeyChanged,
    /// The machine did not accept the key login.
    #[error(
        "the machine did not accept the login (methods it offers: {methods}); EasyLabs logs in with a key only: check the user name, choose the right key file, and put the public key into ~/.ssh/authorized_keys on the machine. A key with a passphrase has to be loaded into ssh-agent first, because EasyLabs cannot ask for the passphrase"
    )]
    AuthRejected {
        /// The methods the machine offered.
        methods: AuthMethods,
    },
    /// The machine offers a password login only.
    #[error(
        "the machine lets this user in with a password only; EasyLabs never asks for, stores or sends a password. Set up key login (ssh-keygen, then put the public key into ~/.ssh/authorized_keys on the machine) and try again"
    )]
    PasswordRequired,
    /// The working folder on the machine cannot be written.
    #[error(
        "the working folder on the machine cannot be used for writing; choose a folder the user may write to"
    )]
    WorkDirNotWritable,
    /// The machine is not a Unix-like system, or its login shell is not a POSIX shell.
    #[error(
        "the machine answered as {system}; EasyLabs needs Linux on x86_64 with a POSIX shell behind SSH"
    )]
    UnsupportedSystem {
        /// What the machine looks like.
        system: &'static str,
    },
    /// A configuration file was named for the SSH client. EasyLabs hands none to the
    /// client; the file was not opened.
    #[error(
        "EasyLabs does not use SSH configuration files, also not the one in the folder .ssh of the account: a file can make the SSH program run other programs or send the connection elsewhere. Remove the file from the SSH settings and enter the address of the machine, the port, the user and the key file in EasyLabs; short names (Host), jump hosts (ProxyJump, ProxyCommand) and other options of a file are not available"
    )]
    SshConfigFileRefused,
    /// The path of the SSH client is not one EasyLabs starts (`reason`); nothing was
    /// started.
    #[error(
        "EasyLabs does not start this SSH client: {reason}. Choose the ssh program of the OpenSSH client by its full path; on Windows the file ssh.exe"
    )]
    SshClientRefused {
        /// Why.
        reason: &'static str,
    },
    /// The SSH client did not show, without a connection, that it is an OpenSSH client
    /// that reads no configuration file for `-F none` (`reason`). No session was started.
    #[error(
        "EasyLabs does not use this SSH client: {reason}. It has to be an OpenSSH client that reads no configuration file for -F none; choose the OpenSSH client of the system or a current version of OpenSSH"
    )]
    SshClientUnproven {
        /// Why.
        reason: &'static str,
    },
}

/// ` in line <n> of the local copy`, or nothing.
fn line_of(line: &Option<u64>) -> String {
    line.map(|line| format!(" in line {line} of the local copy"))
        .unwrap_or_default()
}
