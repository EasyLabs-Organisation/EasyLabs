//! What an update asks of the computer it runs on: the free space of a drive, and to start
//! programs of the new version. On a Mac also what only the system can do there: open a disk image,
//! and check the signature over a whole program.

use crate::lock::PAUSE;
use easylabs_components::CancelSignal;
use std::{
    ffi::OsString,
    io::{self, Read},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The argument with which an exchange opens the window of the new version.
pub const AFTER_UPDATE: &str = "--after-update";

/// The argument every program of EasyLabs answers with its name and its version.
const VERSION: &str = "--version";

/// How long a new program may take for its answer: a virus scanner reads the whole file of a
/// program it has never seen before it lets it start.
const ANSWER_TIME: Duration = Duration::from_secs(60);

/// The most bytes of an answer that are read.
const MAX_ANSWER_BYTES: u64 = 1024;

/// The computer, as far as an update needs it. The tests have one of their own.
pub trait Machine: Send + Sync {
    /// The space that is free on the drive of `folder`, in bytes.
    ///
    /// # Errors
    ///
    /// The system does not say it.
    fn free_bytes(&self, folder: &Path) -> io::Result<u64>;

    /// Starts `program` once, only to ask for its version, and returns what it says. After
    /// `stop` it is ended.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String>;

    /// Starts the window `program` with `arguments`, and does not wait for it.
    ///
    /// # Errors
    ///
    /// The system does not start it.
    fn start(&self, program: &Path, arguments: &[OsString]) -> io::Result<Box<dyn Opened>>;

    /// Opens the disk image `image`, so that what is in it lies in the folder `at`, which has to be
    /// empty. Nobody sees it, and nobody can change what is in it. After `stop` nobody waits for it
    /// any more; it may open all the same.
    ///
    /// # Errors
    ///
    /// Why it did not open. Only a Mac can open one.
    fn open_image(&self, _image: &Path, _at: &Path, _stop: &CancelSignal) -> Result<(), String> {
        Err(ONLY_A_MAC.to_owned())
    }

    /// Closes the disk image that is open at `at`.
    ///
    /// # Errors
    ///
    /// Why it is still open, or that there is none.
    fn close_image(&self, _at: &Path) -> Result<(), String> {
        Err(ONLY_A_MAC.to_owned())
    }

    /// Whether the signature over the whole program `app`, the folder `EasyLabs.app`, fits everything
    /// in it: no file was changed, none is missing, and none was added.
    ///
    /// # Errors
    ///
    /// What does not fit. Only a Mac can say it.
    fn check_seal(&self, _app: &Path) -> Result<(), String> {
        Err(ONLY_A_MAC.to_owned())
    }
}

/// Why nothing else does what a Mac is asked for.
const ONLY_A_MAC: &str = "only a Mac can do that";

/// A window that was started.
pub trait Opened {
    /// Whether its program has ended.
    fn has_ended(&mut self) -> bool;

    /// Ends it, and returns once it has.
    fn end(&mut self);
}

/// The computer this program runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThisMachine;

impl Machine for ThisMachine {
    fn free_bytes(&self, folder: &Path) -> io::Result<u64> {
        easylabs_caps::free_disk_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        let mut command = Command::new(program);
        command
            .arg(VERSION)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: the command line would open a black window for its answer.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let status = wait(&mut child, ANSWER_TIME, stop)?;
        if !status.success() {
            return Err(format!("it ended with {status}"));
        }
        let mut said = String::new();
        if let Some(answer) = child.stdout.take() {
            answer
                .take(MAX_ANSWER_BYTES)
                .read_to_string(&mut said)
                .map_err(|error| error.to_string())?;
        }
        Ok(said.trim_end().to_owned())
    }

    fn start(&self, program: &Path, arguments: &[OsString]) -> io::Result<Box<dyn Opened>> {
        let child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Box::new(child))
    }

    #[cfg(target_os = "macos")]
    fn open_image(&self, image: &Path, at: &Path, stop: &CancelSignal) -> Result<(), String> {
        // Not in the Finder, and to be read only.
        let how = ["attach", "-nobrowse", "-noautoopen", "-readonly"];
        let mut command = Command::new(mac::DISK_IMAGES);
        command.args(how).arg("-mountpoint").arg(at).arg(image);
        mac::ask(&mut command, mac::OPENING_TIME, stop)
    }

    #[cfg(target_os = "macos")]
    fn close_image(&self, at: &Path) -> Result<(), String> {
        // A program that looks at every new drive may still have a file of it open.
        let close = |how: &[&str]| {
            let mut command = Command::new(mac::DISK_IMAGES);
            command.arg("detach").arg(at).args(how);
            mac::ask(&mut command, mac::CLOSING_TIME, &CancelSignal::new())
        };
        close(&[]).or_else(|_| close(&["-force"]))
    }

    #[cfg(target_os = "macos")]
    fn check_seal(&self, app: &Path) -> Result<(), String> {
        let mut command = Command::new(mac::SIGNATURES);
        command.args(["--verify", "--deep", "--strict"]).arg(app);
        mac::ask(&mut command, mac::CHECKING_TIME, &CancelSignal::new())
    }
}

/// The programs of macOS an update asks.
#[cfg(target_os = "macos")]
mod mac {
    use super::wait;
    use easylabs_components::CancelSignal;
    use std::{
        io::Read,
        process::{Command, Stdio},
        sync::mpsc,
        thread,
        time::Duration,
    };

    /// They are called by their whole paths, so that no other program of their name is started.
    pub(super) const DISK_IMAGES: &str = "/usr/bin/hdiutil";
    pub(super) const SIGNATURES: &str = "/usr/bin/codesign";

    /// How long the system may take to open a disk image, which it checks as a whole first.
    pub(super) const OPENING_TIME: Duration = Duration::from_secs(2 * 60);

    /// How long it may take to close one.
    pub(super) const CLOSING_TIME: Duration = Duration::from_secs(30);

    /// How long it may take to check the signature over a whole program.
    pub(super) const CHECKING_TIME: Duration = Duration::from_secs(2 * 60);

    /// The most bytes of what one of them complains about that are read, and how long that is waited
    /// for once it has ended.
    const MAX_SAID_BYTES: u64 = 4096;
    const SAID_TIME: Duration = Duration::from_secs(1);

    /// Runs `command`, for `limit` at the most, and says what it complained about if it failed.
    pub(super) fn ask(
        command: &mut Command,
        limit: Duration,
        stop: &CancelSignal,
    ) -> Result<(), String> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        // Read beside: a helper that goes on after the program has ended may hold the other end.
        let (tell, told) = mpsc::channel();
        if let Some(complaint) = child.stderr.take() {
            thread::spawn(move || {
                let mut said = Vec::new();
                let _ = complaint.take(MAX_SAID_BYTES).read_to_end(&mut said);
                let _ = tell.send(said);
            });
        }
        let status = wait(&mut child, limit, stop)?;
        if status.success() {
            return Ok(());
        }
        // Without it the way it ended has to do.
        let said = told.recv_timeout(SAID_TIME).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let said = said.trim();
        Err(if said.is_empty() {
            format!("it ended with {status}")
        } else {
            said.to_owned()
        })
    }
}

/// Waits until `child` has ended, for `limit` at the most, and ends it if it has not by then.
fn wait(child: &mut Child, limit: Duration, stop: &CancelSignal) -> Result<ExitStatus, String> {
    let started = Instant::now();
    loop {
        let why = match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if stop.is_cancelled() || started.elapsed() >= limit => {
                "it gave no answer in time".to_owned()
            }
            Ok(None) => {
                thread::sleep(PAUSE);
                continue;
            }
            Err(error) => error.to_string(),
        };
        end(child);
        return Err(why);
    }
}

/// Ends `child`. That fails only if it has just ended by itself.
fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// A window this program started.
impl Opened for Child {
    fn has_ended(&mut self) -> bool {
        matches!(self.try_wait(), Ok(Some(_)))
    }

    fn end(&mut self) {
        end(self);
    }
}
