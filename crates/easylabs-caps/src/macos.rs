//! The cap on macOS: EasyLabs looks at the processes under it twenty times a second and acts.
//!
//! macOS offers no bound that one program could put on another. `RLIMIT_DATA` and `RLIMIT_AS`
//! count address space that is only reserved, too, and cannot be set below what a process has
//! already; the bounds the kernel keeps for the memory in use are for the administrator; cores
//! cannot be given out at all. What every program may do with its own children is used instead:
//!
//! - the group: the child leads a process group of its own from before its first instruction,
//!   and what it starts belongs to it. A process that leaves the group on purpose escapes.
//! - memory: the kernel says for each process what it holds. A group that holds more than its
//!   bound together is ended, and [`Group::ended`] says why.
//! - processor time: a program that computes with `rayon` starts only as many threads as its
//!   share of the cores, because the child is told so. A group that uses more than its share all
//!   the same is stopped for moments until it is back at it.
//! - the end: dropping the cap ends the group.
//!
//! As long as there is a cap, the system does not slow this program down for being out of sight.
//!
//! What that cannot do: between two looks a group can be above its bound. While the program that
//! looks is stopped itself, as by Ctrl+Z in a terminal, nobody looks. If it is ended by force,
//! the worker of EasyLabs ends because its input does, and the kernel ends a group that is
//! stopped at that moment.

use crate::{
    CapError, CapLimits, Ended, SpawnError,
    desktop::Awake,
    watch::{LOOK, Step, Usage, Watch, share_of_cores},
};
use std::{
    collections::BTreeMap,
    ffi::{c_int, c_uint, c_void},
    io,
    os::unix::process::CommandExt,
    process::{Child, Command},
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// `SIGKILL`, `SIGSTOP` and `SIGCONT` of `sys/signal.h`. Linux has other numbers for the last
/// two.
const SIGNAL_KILL: c_int = 9;
const SIGNAL_STOP: c_int = 17;
const SIGNAL_CONTINUE: c_int = 19;
/// `ESRCH` of `sys/errno.h`: there is no such process or group.
const NO_SUCH_PROCESS: i32 = 3;
/// `PROC_PGRP_ONLY` of `sys/proc_info.h`: only the processes of one group.
const OF_ONE_GROUP: u32 = 2;
/// `RUSAGE_INFO_V0` of `sys/resource.h`, the version of [`ProcessUsage`].
const USAGE_VERSION: c_int = 0;
/// `QOS_CLASS_USER_INTERACTIVE` of `sys/qos.h`: before everything that computes.
const BEFORE_ALL_WORK: c_uint = 0x21;
/// The most processes of a group that are looked at. Nothing EasyLabs starts has more than a
/// few.
const MAX_PROCESSES: usize = 16_384;
/// The variable from which `rayon` takes the number of its threads.
const THREADS_VARIABLE: &str = "RAYON_NUM_THREADS";

/// `struct rusage_info_v0` of `sys/resource.h`.
#[repr(C)]
#[derive(Default)]
struct ProcessUsage {
    uuid: [u8; 16],
    /// In ticks of the clock of the kernel, see [`Timebase`], like the next one.
    user_time: u64,
    system_time: u64,
    package_idle_wakeups: u64,
    interrupt_wakeups: u64,
    page_ins: u64,
    wired_bytes: u64,
    resident_bytes: u64,
    /// What the system counts for the process, as its program "Activity Monitor" shows it.
    footprint_bytes: u64,
    started: u64,
    ended: u64,
}

/// `struct mach_timebase_info` of `mach/mach_time.h`: a tick lasts `numerator / denominator`
/// nanoseconds.
#[repr(C)]
#[derive(Clone, Copy)]
struct Timebase {
    numerator: u32,
    denominator: u32,
}

unsafe extern "C" {
    /// `kill` of `signal.h`; a negative process means the process group of that number.
    fn kill(process: c_int, signal: c_int) -> c_int;
    /// `proc_listpids` of `libproc.h`; returns how many bytes it filled in.
    fn proc_listpids(kind: u32, of: u32, buffer: *mut c_void, bytes: c_int) -> c_int;
    /// `proc_pid_rusage` of `libproc.h`.
    fn proc_pid_rusage(process: c_int, version: c_int, usage: *mut c_void) -> c_int;
    /// `mach_timebase_info` of `mach/mach_time.h`.
    fn mach_timebase_info(info: *mut Timebase) -> c_int;
    /// `pthread_set_qos_class_self_np` of `pthread/qos.h`.
    fn pthread_set_qos_class_self_np(class: c_uint, relative: c_int) -> c_int;
}

/// The process group of a capped child and the thread that looks at it. Dropping it ends every
/// process still in it.
#[derive(Debug)]
pub(crate) struct Group {
    id: c_int,
    /// While this end is open, the thread looks.
    looking: Option<Sender<c_int>>,
    /// Says at its end whether the group was gone before.
    looker: Option<JoinHandle<bool>>,
    ended: Arc<OnceLock<Ended>>,
    /// A program that is slowed down behind other windows would look too seldom.
    _awake: Awake,
}

impl Group {
    /// Why the cap ended the group, if it did.
    pub(crate) fn ended(&self) -> Option<Ended> {
        self.ended.get().copied()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // The thread ends at once. Afterwards nobody sends signals to a group whose number the
        // system may give to another one later.
        drop(self.looking.take());
        let gone = self
            .looker
            .take()
            .is_some_and(|looker| looker.join().unwrap_or(false));
        if !gone {
            signal(self.id, SIGNAL_KILL);
        }
    }
}

/// Starts `command` with the bounds `limits`, which were checked before.
pub(crate) fn spawn(
    command: &mut Command,
    limits: CapLimits,
) -> Result<(Child, Group), SpawnError> {
    let cores = thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let cores = share_of_cores(cores, limits.cpu_percent);
    let base = timebase()?;
    // The thread that looks runs before there is anything to look at: without it nothing is
    // started.
    let (looking, told) = mpsc::channel();
    let ended = Arc::new(OnceLock::new());
    let looker = thread::Builder::new()
        .name("easylabs-cap".to_owned())
        .spawn({
            let ended = Arc::clone(&ended);
            let watch = Watch::new(limits, cores);
            move || {
                told.recv()
                    .is_ok_and(|id| look_at(id, base, watch, &told, &ended))
            }
        })
        .map_err(|error| CapError::Os {
            operation: "starting the thread of the cap",
            detail: error.to_string(),
        })?;
    command.process_group(0);
    command.env(THREADS_VARIABLE, cores.to_string());
    let mut child = command.spawn().map_err(SpawnError::Start)?;
    let id = c_int::try_from(child.id()).ok().filter(|id| *id > 1);
    let Some(id) = id.filter(|id| looking.send(*id).is_ok()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CapError::NotConfirmed {
            what: "the process group of the program",
        }
        .into());
    };
    let group = Group {
        id,
        looking: Some(looking),
        looker: Some(looker),
        ended,
        _awake: Awake::begin("EasyLabs computes"),
    };
    Ok((child, group))
}

/// Looks at the group `id` until `told` is closed or nobody is left in it, and does what `watch`
/// decides. Says whether the group was gone.
fn look_at(
    id: c_int,
    base: Timebase,
    mut watch: Watch,
    told: &Receiver<c_int>,
    ended: &OnceLock<Ended>,
) -> bool {
    // SAFETY: the call takes two numbers and changes the calling thread alone. If it is refused,
    // the thread runs like every other.
    let _ = unsafe { pthread_set_qos_class_self_np(BEFORE_ALL_WORK, 0) };
    let mut before = Instant::now();
    loop {
        let usage = usage_of(id, base);
        if usage.is_none() && is_gone(id) {
            return true;
        }
        let now = Instant::now();
        let step = watch.look(now - before, usage);
        before = now;
        match step {
            Step::Nothing => {}
            Step::Hold => signal(id, SIGNAL_STOP),
            Step::GoOn => signal(id, SIGNAL_CONTINUE),
            Step::End(reason) => {
                // First the reason, then the end: whoever sees the end finds the reason.
                let _ = ended.set(reason);
                signal(id, SIGNAL_KILL);
            }
        }
        match told.recv_timeout(LOOK) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(_) | Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Sends `signal` to every process of the group `id`.
fn signal(id: c_int, signal: c_int) {
    // SAFETY: the call takes two numbers and touches no memory. `id` is the process group of a
    // child, never 0 or 1, so it cannot mean the caller's own group or every process.
    let _ = unsafe { kill(-id, signal) };
}

/// Whether no process is left in the group `id`; one that ended and was not yet asked how does
/// not count.
fn is_gone(id: c_int) -> bool {
    // SAFETY: as in `signal`; the signal 0 is sent to nobody and only asks.
    let there = unsafe { kill(-id, 0) } == 0;
    !there && io::Error::last_os_error().raw_os_error() == Some(NO_SUCH_PROCESS)
}

/// What the processes of the group `id` use; none if there is none, or if the system does not
/// say it for one that is there.
fn usage_of(id: c_int, base: Timebase) -> Option<Usage> {
    let mut memory_bytes = 0_u64;
    let mut processor = BTreeMap::new();
    for process in processes_of(id)? {
        let mut found = ProcessUsage::default();
        // SAFETY: the pointer leads to a value of the type the version stands for, which the
        // call fills in.
        let refused = unsafe {
            proc_pid_rusage(process, USAGE_VERSION, (&raw mut found).cast::<c_void>()) != 0
        };
        if refused {
            if io::Error::last_os_error().raw_os_error() == Some(NO_SUCH_PROCESS) {
                // It has ended since the list was made.
                continue;
            }
            return None;
        }
        memory_bytes = memory_bytes.saturating_add(found.footprint_bytes);
        let ticks = found.user_time.saturating_add(found.system_time);
        processor.insert(process, time_of(ticks, base));
    }
    (!processor.is_empty()).then_some(Usage {
        memory_bytes,
        processor,
    })
}

/// The numbers of the processes in the group `id`; none if the system names none.
fn processes_of(id: c_int) -> Option<Vec<c_int>> {
    let group = u32::try_from(id).ok()?;
    let mut room = 64;
    loop {
        let mut found: Vec<c_int> = vec![0; room];
        let bytes = c_int::try_from(size_of_val(found.as_slice())).ok()?;
        // SAFETY: `found` has room for the `bytes` bytes the call is told it may fill in.
        let filled = unsafe {
            proc_listpids(
                OF_ONE_GROUP,
                group,
                found.as_mut_ptr().cast::<c_void>(),
                bytes,
            )
        };
        let count = usize::try_from(filled).ok()? / size_of::<c_int>();
        if count == 0 {
            return None;
        }
        // A list that fills the room may go on.
        if count < room || room >= MAX_PROCESSES {
            found.truncate(count);
            return Some(found);
        }
        room *= 4;
    }
}

/// How long a tick of the clock of the kernel lasts on this machine.
fn timebase() -> Result<Timebase, CapError> {
    let mut base = Timebase {
        numerator: 0,
        denominator: 0,
    };
    // SAFETY: the pointer leads to a value of the type the call fills in.
    let refused = unsafe { mach_timebase_info(&raw mut base) } != 0;
    if refused || base.numerator == 0 || base.denominator == 0 {
        return Err(CapError::NotConfirmed {
            what: "the clock of the kernel",
        });
    }
    Ok(base)
}

/// `ticks` of the clock of the kernel as a time.
fn time_of(ticks: u64, base: Timebase) -> Duration {
    let nanos = u128::from(ticks) * u128::from(base.numerator) / u128::from(base.denominator);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
