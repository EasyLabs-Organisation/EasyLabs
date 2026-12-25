//! Resource cap for worker processes, the free space of a disk ([`free_disk_bytes`]), two folders
//! that take each other's name in one step ([`exchange_names`]), whether this account may write to
//! a folder ([`may_write`]) and whether one belongs to another account ([`is_of_another_account`])
//! or to the administrator ([`is_of_administrator`]),
//! checking a signature ([`signature`]), keeping the computer awake while
//! it computes ([`KeepAwake`]), how far the time of this computer is ahead of world time
//! ([`local_offset_seconds`]), and, on Windows, opening a web page or a folder through the shell
//! and showing a plain message window (module `shell`), on macOS what a program with a window asks
//! of the system (module `desktop`).
//!
//! A cap bounds two things for a process and everything that process starts: the memory it
//! may commit and the share of processor time it may use. It keeps a runaway job from
//! freezing the machine. It is **not** a sandbox: a capped process can still read and write
//! files, open network connections and use graphics memory without bound.
//!
//! There are three ways to use it:
//!
//! - [`Caps::spawn`] starts a child process under a cap. The child runs no instruction
//!   before the cap is in place, so neither it nor anything it starts can escape the cap.
//!   This is the way to start a program that is not trusted.
//! - [`Caps::attach`] caps a child process that is already running. What the child starts
//!   before the cap is in place escapes it; the caller has to keep the child idle until
//!   then and has to end the child if the cap fails. Only for a child the caller trusts.
//! - [`cap_current_process`] caps the calling process itself for the rest of its life. A
//!   launcher uses it before it starts the real program, which then inherits the cap from
//!   its first instruction on. The program `easylabs-cap` is such a launcher.
//!
//! ```no_run
//! use easylabs_caps::{CapLimits, Caps};
//! use std::process::{Command, Stdio};
//!
//! let mut command = Command::new("easylabs-worker");
//! command.stdin(Stdio::piped());
//! let limits = CapLimits { cpu_percent: 50, memory_mib: 4096 };
//! let (mut worker, caps) = Caps::spawn(&mut command, limits)?;
//! // Keep `caps` until the worker has ended: dropping it ends the worker and everything
//! // it started.
//! worker.wait()?;
//! drop(caps);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Bounds outside their range are refused on every system:
//!
//! ```
//! use easylabs_caps::{CapError, CapLimits, cap_current_process};
//!
//! let refused = cap_current_process(CapLimits { cpu_percent: 0, memory_mib: 512 });
//! assert_eq!(refused, Err(CapError::CpuPercentOutOfRange { value: 0 }));
//! ```
//!
//! On Windows the cap is a Job Object. On Linux [`Caps::spawn`] bounds the child by the means
//! every account has: the memory bound then counts for each process under the cap and not for
//! all of them together, and the processor share is a share of the cores, rounded down to
//! whole ones, at least one. On macOS, which has no such bounds, [`Caps::spawn`] looks at the
//! child and everything it starts twenty times a second: together over their memory they are
//! ended, and [`Caps::ended`] says why; over their share of the cores they are stopped for
//! moments. The other two ways are not built on Linux and macOS and return
//! [`CapError::Unsupported`]. Other systems are not supported yet: there every attempt returns
//! that error and [`supported`] is `false`.

mod awake;
#[cfg(target_os = "macos")]
pub mod desktop;
mod disk;
mod error;
#[cfg(target_vendor = "apple")]
pub mod flush;
mod folders;
#[cfg(windows)]
pub mod handles;
mod limits;
#[cfg(target_os = "linux")]
mod linux;
mod local_time;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
pub mod names;
#[cfg(windows)]
pub mod shell;
pub mod signature;
#[cfg(target_os = "macos")]
pub mod sysctl;
#[cfg(any(target_os = "macos", test))]
mod watch;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

pub use awake::{KeepAwake, is_kept_awake};
pub use disk::free_disk_bytes;
pub use error::{CapError, SpawnError};
pub use folders::{exchange_names, is_of_administrator, is_of_another_account, may_write};
pub use limits::{CapLimits, Ended, MAX_MEMORY_MIB};
pub use local_time::local_offset_seconds;

use std::process::{Child, Command};

/// A resource cap that is in place on a child process.
///
/// Dropping the value ends every process that is still under the cap. Keep it for as long
/// as the child may run.
#[derive(Debug)]
pub struct Caps {
    limits: CapLimits,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    #[cfg(target_os = "linux")]
    _group: linux::Group,
    #[cfg(target_os = "macos")]
    group: macos::Group,
}

impl Caps {
    /// Puts `child` and everything it starts from now on under a cap with `limits`.
    ///
    /// The child should not have started its real work yet: what it starts before this call
    /// returns escapes the cap for good. A child that is not trusted is started with
    /// [`Caps::spawn`] instead, which leaves no such time. When the call fails after the child was already placed
    /// under the cap, the child is ended; in every other failure it keeps running uncapped,
    /// so the caller has to end it.
    ///
    /// # Errors
    ///
    /// [`CapError::CpuPercentOutOfRange`] and [`CapError::MemoryOutOfRange`] for bounds
    /// outside their range, [`CapError::Unsupported`] on systems other than Windows,
    /// [`CapError::Os`] when the operating system refuses a call, and
    /// [`CapError::NotConfirmed`] when the cap cannot be read back as requested.
    pub fn attach(child: &Child, limits: CapLimits) -> Result<Self, CapError> {
        let native = limits.to_native()?;
        #[cfg(windows)]
        {
            let (job, confirmed) = windows::create_job(native)?;
            windows::assign_child(&job, child)?;
            Ok(Self {
                limits: confirmed,
                _job: job,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (child, native);
            Err(CapError::Unsupported)
        }
    }

    /// Starts `command` as a child process that is under a cap with `limits` from its first
    /// instruction on, together with everything it starts.
    ///
    /// On Windows the child is started held: its first thread does not run until the child
    /// is in the job of the cap and that is confirmed. When the cap cannot be put in place,
    /// the child is ended before it ran a single instruction. Creation flags set on
    /// `command` before are replaced. The child opens no console window and does not share
    /// the console of the caller: its input and output are best connected through pipes, and
    /// Ctrl+C reaches the caller alone.
    ///
    /// On Linux the child puts the bounds on itself before its program begins, and leads a
    /// process group of its own, which dropping the cap ends. A bound the caller is under
    /// itself is never widened: [`Caps::limits`] then reports the stricter one.
    ///
    /// On macOS the child leads such a group as well, and a thread of this program looks at it
    /// from its first instruction on. Its environment names the number of threads its share of
    /// the cores allows, in the variable `RAYON_NUM_THREADS`.
    ///
    /// On other systems nothing is started and the call returns [`CapError::Unsupported`].
    ///
    /// # Errors
    ///
    /// [`SpawnError::Start`] when the program cannot be started, [`SpawnError::Cap`] with
    /// the errors of [`Caps::attach`] when the cap cannot be put in place.
    pub fn spawn(command: &mut Command, limits: CapLimits) -> Result<(Child, Self), SpawnError> {
        Self::spawn_with(command, limits, |_| ())
    }

    /// [`Caps::spawn`], which calls `before_cap` after the start of the child and before the
    /// cap is put in place.
    pub(crate) fn spawn_with(
        command: &mut Command,
        limits: CapLimits,
        before_cap: impl FnOnce(&Child),
    ) -> Result<(Child, Self), SpawnError> {
        let native = limits.to_native()?;
        #[cfg(windows)]
        {
            // The job comes first: when it cannot be made, nothing is started.
            let (job, confirmed) = windows::create_job(native)?;
            let mut child = windows::spawn_held(command).map_err(SpawnError::Start)?;
            before_cap(&child);
            let placed = windows::assign_child(&job, &child).and_then(|()| windows::resume(&child));
            if let Err(error) = placed {
                // The child has not run yet: it is ended before its first instruction.
                end_held(&mut child);
                return Err(error.into());
            }
            Ok((
                child,
                Self {
                    limits: confirmed,
                    _job: job,
                },
            ))
        }
        #[cfg(target_os = "linux")]
        {
            // The bounds are in place before the child can be seen.
            let _ = before_cap;
            let (child, group, confirmed) = linux::spawn(command, limits, native)?;
            Ok((
                child,
                Self {
                    limits: confirmed,
                    _group: group,
                },
            ))
        }
        #[cfg(target_os = "macos")]
        {
            // The bounds were checked with the conversion; the system itself gets none.
            let _ = (native, before_cap);
            let (child, group) = macos::spawn(command, limits)?;
            Ok((child, Self { limits, group }))
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = (command, native, before_cap);
            Err(CapError::Unsupported.into())
        }
    }

    /// The bounds as the operating system reports them for this cap.
    ///
    /// When the calling process is itself under a cap, the stricter of the two applies.
    pub fn limits(&self) -> CapLimits {
        self.limits
    }

    /// Why the cap ended the processes under it by itself, if it did.
    ///
    /// Only on macOS. Windows and Linux refuse memory beyond the bound to the process that asks
    /// for it, so there the cap never ends one and the answer is always none.
    pub fn ended(&self) -> Option<Ended> {
        #[cfg(target_os = "macos")]
        {
            self.group.ended()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

/// Puts the calling process and everything it starts from now on under a cap with `limits`.
///
/// The cap cannot be lifted or widened again. It lasts until the calling process ends; at
/// that moment every process it started under the cap is ended as well. The memory of the
/// calling process counts towards the bound.
///
/// Returns the bounds as the operating system reports them.
///
/// # Errors
///
/// The same as [`Caps::attach`].
pub fn cap_current_process(limits: CapLimits) -> Result<CapLimits, CapError> {
    let native = limits.to_native()?;
    #[cfg(windows)]
    {
        let (job, confirmed) = windows::create_job(native)?;
        windows::assign_current_process(job)?;
        Ok(confirmed)
    }
    #[cfg(not(windows))]
    {
        let _ = native;
        Err(CapError::Unsupported)
    }
}

/// Whether this operating system offers a resource cap that this crate can use, at least
/// through [`Caps::spawn`].
pub fn supported() -> bool {
    cfg!(any(windows, target_os = "linux", target_os = "macos"))
}

/// The main memory of this machine in MiB, as the operating system reports it.
///
/// The safety profiles derive the memory of a worker from it.
///
/// # Errors
///
/// [`CapError::Unsupported`] on systems other than Windows, Linux and macOS, and
/// [`CapError::Os`] when the operating system refuses the call.
pub fn machine_memory_mib() -> Result<u64, CapError> {
    #[cfg(windows)]
    {
        let bytes_per_mib = u64::try_from(limits::BYTES_PER_MIB).unwrap_or(u64::MAX);
        Ok(windows::physical_memory_bytes()? / bytes_per_mib)
    }
    #[cfg(target_os = "linux")]
    {
        linux::machine_memory_mib()
    }
    #[cfg(target_os = "macos")]
    {
        let bytes = sysctl::number(c"hw.memsize").map_err(|error| CapError::Os {
            operation: "sysctlbyname",
            detail: error.to_string(),
        })?;
        Ok(bytes / 1024 / 1024)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err(CapError::Unsupported)
    }
}

/// Ends `child`, which was started held and never ran, and waits a short time for it to be
/// gone. A process that never ran ends at once; the wait has a limit all the same.
#[cfg(windows)]
fn end_held(child: &mut Child) {
    const POLL: std::time::Duration = std::time::Duration::from_millis(10);
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(10);
    let _ = child.kill();
    let deadline = std::time::Instant::now() + LIMIT;
    while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
}
