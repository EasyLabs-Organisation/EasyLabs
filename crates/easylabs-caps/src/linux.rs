//! The cap on Linux: bounds the child puts on itself after its start and before the first
//! instruction of its program.
//!
//! A control group could bound a tree of processes as a job does on Windows, but making one
//! needs rights an account on a server or in a container seldom has. What every account may do
//! is used instead:
//!
//! - memory: `RLIMIT_DATA`, the private writable memory of a process. Every process under the
//!   cap has the bound for itself, not all of them together. Address space that is only
//!   reserved, as the drivers of graphics cards do on a large scale, does not count.
//! - processor time: the share of the cores the caller may use, at least one of them. The
//!   child sees only these cores and starts as many threads.
//! - the end: the child leads a process group of its own; dropping the cap ends the group. A
//!   process that leaves the group on purpose escapes that.
//!
//! What a process starts inherits both bounds, and no account but the administrator can lift
//! them again.

use crate::{CapError, CapLimits, SpawnError, limits::BYTES_PER_MIB, limits::NativeLimits};
use std::{
    ffi::{c_int, c_ulong},
    io,
    os::unix::process::CommandExt,
    process::{Child, Command},
};

/// `RLIMIT_DATA` of `sys/resource.h`.
const LIMIT_OF_DATA: c_int = 2;
/// `SIGKILL` of `signal.h`.
const SIGNAL_KILL: c_int = 9;
/// The words of a set of cores: 8192 cores, the most a kernel is built for.
const CORE_WORDS: usize = 8192 / c_ulong::BITS as usize;

/// A set of cores, one bit each, as `sched.h` lays it out.
type Cores = [c_ulong; CORE_WORDS];

/// `struct rlimit` of `sys/resource.h`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ResourceLimit {
    current: c_ulong,
    maximum: c_ulong,
}

unsafe extern "C" {
    /// `getrlimit` of `sys/resource.h`.
    fn getrlimit(resource: c_int, limit: *mut ResourceLimit) -> c_int;
    /// `setrlimit` of `sys/resource.h`.
    fn setrlimit(resource: c_int, limit: *const ResourceLimit) -> c_int;
    /// `sched_getaffinity` of `sched.h`.
    fn sched_getaffinity(process: c_int, bytes: usize, cores: *mut c_ulong) -> c_int;
    /// `sched_setaffinity` of `sched.h`.
    fn sched_setaffinity(process: c_int, bytes: usize, cores: *const c_ulong) -> c_int;
    /// `kill` of `signal.h`; a negative process means the process group of that number.
    fn kill(process: c_int, signal: c_int) -> c_int;
}

/// The process group of a capped child. Dropping it ends every process still in it.
#[derive(Debug)]
pub(crate) struct Group(c_int);

impl Drop for Group {
    fn drop(&mut self) {
        // SAFETY: the call takes two numbers and touches no memory. The number is the process
        // group the child was started in, never 0 or 1, so it cannot mean the caller's own
        // group or every process.
        let _ = unsafe { kill(-self.0, SIGNAL_KILL) };
    }
}

/// Starts `command` with the bounds `limits`, which are `native` in the units of the system.
pub(crate) fn spawn(
    command: &mut Command,
    limits: CapLimits,
    native: NativeLimits,
) -> Result<(Child, Group, CapLimits), SpawnError> {
    // Everything is worked out here: between the start of the child and its program only calls
    // that need no memory of their own are allowed.
    let data = data_limit(native)?;
    let cores = share_of(&allowed_cores()?, limits.cpu_percent);
    let bounds = move || {
        // SAFETY: both pointers lead to values the closure owns, of the size the calls are
        // told; both calls only copy from them.
        let refused = unsafe {
            setrlimit(LIMIT_OF_DATA, &raw const data) != 0
                || sched_setaffinity(0, size_of::<Cores>(), cores.as_ptr()) != 0
        };
        if refused {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    command.process_group(0);
    // SAFETY: the closure runs in the child between `fork` and `exec`. It makes two system
    // calls and reads the error number; it takes no lock and no memory.
    unsafe { command.pre_exec(bounds) };
    let mut child = command.spawn().map_err(SpawnError::Start)?;
    let Some(group) = c_int::try_from(child.id()).ok().filter(|id| *id > 1) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CapError::NotConfirmed {
            what: "the process group of the program",
        }
        .into());
    };
    let memory_mib = usize::try_from(data.current).unwrap_or(usize::MAX) / BYTES_PER_MIB;
    let confirmed = CapLimits {
        cpu_percent: limits.cpu_percent,
        memory_mib: u32::try_from(memory_mib).unwrap_or(limits.memory_mib),
    };
    Ok((child, Group(group), confirmed))
}

/// The bound on the data of a process: the one asked for, or the one the caller itself is
/// under if that is stricter.
fn data_limit(native: NativeLimits) -> Result<ResourceLimit, CapError> {
    let mut own = ResourceLimit {
        current: 0,
        maximum: 0,
    };
    // SAFETY: the pointer leads to a value of the type the call fills in.
    if unsafe { getrlimit(LIMIT_OF_DATA, &raw mut own) } != 0 {
        return Err(refused("getrlimit"));
    }
    let asked = c_ulong::try_from(native.memory_bytes).unwrap_or(c_ulong::MAX);
    let bound = asked.min(own.current).min(own.maximum);
    Ok(ResourceLimit {
        current: bound,
        maximum: bound,
    })
}

/// The cores the calling process may use.
fn allowed_cores() -> Result<Cores, CapError> {
    let mut cores: Cores = [0; CORE_WORDS];
    // SAFETY: the pointer leads to as many bytes as the call is told it may fill in.
    if unsafe { sched_getaffinity(0, size_of::<Cores>(), cores.as_mut_ptr()) } < 0 {
        return Err(refused("sched_getaffinity"));
    }
    Ok(cores)
}

/// The first `percent` percent of `cores`, rounded down, but at least one.
fn share_of(cores: &Cores, percent: u8) -> Cores {
    let all: u32 = cores.iter().map(|word| word.count_ones()).sum();
    let mut left = (all.saturating_mul(u32::from(percent)) / 100).max(1);
    let mut share: Cores = [0; CORE_WORDS];
    for (word, kept) in cores.iter().zip(&mut share) {
        for bit in 0..c_ulong::BITS {
            let core = word & (1 << bit);
            if core != 0 && left > 0 {
                *kept |= core;
                left -= 1;
            }
        }
    }
    share
}

/// The main memory of the machine in MiB, from `/proc/meminfo`.
pub(crate) fn machine_memory_mib() -> Result<u64, CapError> {
    let error = |detail: String| CapError::Os {
        operation: "reading /proc/meminfo",
        detail,
    };
    let text =
        std::fs::read_to_string("/proc/meminfo").map_err(|found| error(found.to_string()))?;
    total_mib(&text).ok_or_else(|| error("it names no MemTotal".to_owned()))
}

/// `MemTotal` of the text of `/proc/meminfo`, which counts in KiB, in MiB.
fn total_mib(text: &str) -> Option<u64> {
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib / 1024)
}

/// The error of the call `operation` that just failed.
fn refused(operation: &'static str) -> CapError {
    CapError::Os {
        operation,
        detail: io::Error::last_os_error().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{CORE_WORDS, Cores, share_of, total_mib};
    use crate::{CapLimits, Caps, limits::BYTES_PER_MIB};
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    /// Set in the capped child; its value selects what the child does.
    const ROLE: &str = "EASYLABS_CAPS_TEST_LINUX_ROLE";

    fn cores(first: std::ffi::c_ulong) -> Cores {
        let mut cores = [0; CORE_WORDS];
        cores[0] = first;
        cores
    }

    #[test]
    fn a_share_of_the_cores_is_rounded_down_but_never_empty() {
        assert_eq!(share_of(&cores(0b1111), 50), cores(0b0011));
        assert_eq!(share_of(&cores(0b1111), 100), cores(0b1111));
        assert_eq!(share_of(&cores(0b1111), 74), cores(0b0011));
        assert_eq!(share_of(&cores(0b0110), 1), cores(0b0010));
        // Only cores the caller may use itself.
        assert_eq!(share_of(&cores(0b1010_1010), 50), cores(0b0000_1010));
    }

    #[test]
    fn the_memory_of_the_machine_is_read_from_the_kernel() {
        assert_eq!(
            total_mib("MemTotal:       16303456 kB\nMemFree: 1 kB\n"),
            Some(15921)
        );
        assert_eq!(total_mib("MemFree: 1 kB\n"), None);
        assert_eq!(total_mib("MemTotal: many kB\n"), None);
        assert!(super::machine_memory_mib().unwrap() > 64);
    }

    /// Starts this test program again as a capped child in `role` and returns it.
    fn capped(role: &str) -> (std::process::Child, Caps) {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "linux::tests::capped_child",
                "--ignored",
                "--nocapture",
            ])
            .env(ROLE, role)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let limits = CapLimits {
            cpu_percent: 1,
            memory_mib: 256,
        };
        let (child, caps) = Caps::spawn(&mut command, limits).unwrap();
        assert_eq!(caps.limits(), limits);
        (child, caps)
    }

    /// Not a check: the part of the tests here that runs in the capped child. It is ignored, so
    /// that an ordinary run lists it as ignored instead of counting it as passed; the child is
    /// started with `--ignored`.
    #[test]
    #[ignore = "the capped child of the tests here; started by them, checks nothing alone"]
    fn capped_child() {
        match std::env::var(ROLE).as_deref() {
            Ok("bounds") => {
                let mut buffer = Vec::<u8>::new();
                let memory = buffer.try_reserve_exact(257 * BYTES_PER_MIB).is_err();
                let cores = std::thread::available_parallelism().unwrap().get();
                std::process::exit(if memory && cores == 1 { 42 } else { 43 });
            }
            Ok("family") => {
                // A child of the child, which holds the output open for as long as it lives.
                let mut grandchild = Command::new("/bin/sleep").arg("60").spawn().unwrap();
                println!("ready");
                std::io::stdout().flush().unwrap();
                grandchild.wait().unwrap();
            }
            _ => {}
        }
    }

    #[test]
    fn the_child_has_its_bounds_from_its_first_instruction() {
        let (mut child, caps) = capped("bounds");
        assert_eq!(child.wait().unwrap().code(), Some(42));
        drop(caps);
    }

    #[test]
    fn dropping_the_cap_ends_the_child_and_what_it_started() {
        let (mut child, caps) = capped("family");
        let mut output = child.stdout.take().unwrap();
        let mut seen = Vec::new();
        let mut byte = [0];
        while !seen.ends_with(b"ready") {
            assert_eq!(output.read(&mut byte).unwrap(), 1, "the child ended early");
            seen.push(byte[0]);
        }
        let started = Instant::now();
        drop(caps);
        // The output ends only when the last process that holds it is gone.
        output.read_to_end(&mut seen).unwrap();
        child.wait().unwrap();
        assert!(started.elapsed() < Duration::from_secs(30));
    }
}
