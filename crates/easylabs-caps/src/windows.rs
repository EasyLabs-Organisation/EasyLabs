//! The calls of Windows this crate makes. Most of them are the cap: a Job Object with a
//! bound on committed memory and a hard processor rate.
//!
//! The declarations follow the Windows SDK headers `winnt.h` and `jobapi2.h`. A job is
//! created unnamed and with a handle that child processes do not inherit, so only this
//! process can change or close it. Closing the last handle ends every process in the job.

use crate::{
    CapError, CapLimits,
    limits::{BYTES_PER_MIB, NativeLimits},
    shell::ShellError,
};
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;

/// `JOB_OBJECT_LIMIT_JOB_MEMORY`: the job as a whole has a bound on committed memory.
const LIMIT_JOB_MEMORY: u32 = 0x0000_0200;
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: closing the last handle ends all processes.
const LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
/// `JOB_OBJECT_CPU_RATE_CONTROL_ENABLE`.
const CPU_RATE_ENABLE: u32 = 0x1;
/// `JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP`: the rate is a ceiling, not a weight.
const CPU_RATE_HARD_CAP: u32 = 0x4;

/// The limit flags of every job this module creates. `JOB_OBJECT_LIMIT_BREAKAWAY_OK` is
/// deliberately absent: no process may leave the job.
const LIMIT_FLAGS: u32 = LIMIT_JOB_MEMORY | LIMIT_KILL_ON_JOB_CLOSE;
/// The processor rate flags of every job this module creates.
const CPU_RATE_FLAGS: u32 = CPU_RATE_ENABLE | CPU_RATE_HARD_CAP;

/// A structure that `SetInformationJobObject` and `QueryInformationJobObject` exchange.
///
/// # Safety
///
/// The implementing type must have exactly the layout that Windows defines for the
/// information class [`Self::CLASS`], and every bit pattern must be a valid value of it.
unsafe trait JobInformation: Default {
    /// The `JOBOBJECTINFOCLASS` value that selects this structure.
    const CLASS: u32;
    /// The size of the structure in bytes, as the system calls expect it.
    const LENGTH: u32 = size_of::<Self>() as u32;
}

/// `JOBOBJECT_BASIC_LIMIT_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

/// `IO_COUNTERS`.
#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io_counters: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

/// `JOBOBJECT_CPU_RATE_CONTROL_INFORMATION`. Its second member is a union; with a hard cap
/// it holds the rate in hundredths of a percent as one `DWORD`.
#[repr(C)]
#[derive(Default)]
struct CpuRate {
    control_flags: u32,
    cpu_rate: u32,
}

// SAFETY: `ExtendedLimit` mirrors JOBOBJECT_EXTENDED_LIMIT_INFORMATION field by field with
// `repr(C)`; it consists of integers only, and 9 is JobObjectExtendedLimitInformation.
unsafe impl JobInformation for ExtendedLimit {
    const CLASS: u32 = 9;
}

// SAFETY: `CpuRate` mirrors JOBOBJECT_CPU_RATE_CONTROL_INFORMATION with `repr(C)`; it
// consists of integers only, and 15 is JobObjectCpuRateControlInformation.
unsafe impl JobInformation for CpuRate {
    const CLASS: u32 = 15;
}

// A change to the structures that alters their size must not compile unnoticed.
const _: () = assert!(size_of::<CpuRate>() == 8);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ExtendedLimit>() == 144);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<ExtendedLimit>() == 112);

/// `MEMORYSTATUSEX` (`sysinfoapi.h`).
#[repr(C)]
#[derive(Default)]
struct MemoryStatus {
    length: u32,
    memory_load: u32,
    total_physical: u64,
    available_physical: u64,
    total_page_file: u64,
    available_page_file: u64,
    total_virtual: u64,
    available_virtual: u64,
    available_extended_virtual: u64,
}

const _: () = assert!(size_of::<MemoryStatus>() == 64);

/// `THREADENTRY32` (`tlhelp32.h`).
#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread_id: u32,
    owner_process_id: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

const _: () = assert!(size_of::<ThreadEntry>() == 28);

/// `CREATE_SUSPENDED`: the first thread of a new process waits until it is resumed.
const CREATE_SUSPENDED: u32 = 0x0000_0004;
/// `CREATE_NO_WINDOW`: a console program gets a console without a window. Started by a
/// program without a console, it would otherwise open a black window of its own.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `TH32CS_SNAPTHREAD`: a snapshot of every thread of the system.
const SNAPSHOT_THREADS: u32 = 0x0000_0004;
/// `THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION`.
const THREAD_RESUME_ACCESS: u32 = 0x0002 | 0x0800;
/// `ERROR_NO_MORE_FILES`: a snapshot has no further entry.
const ERROR_NO_MORE_FILES: i32 = 18;
/// What `ResumeThread` returns when it fails: `(DWORD)-1`.
const RESUME_FAILED: u32 = u32::MAX;
/// `INVALID_HANDLE_VALUE`: what `CreateToolhelp32Snapshot` returns when it fails.
const INVALID_HANDLE_VALUE: RawHandle = std::ptr::without_provenance_mut(usize::MAX);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> RawHandle;
    fn Thread32First(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, thread_id: u32) -> RawHandle;
    fn GetProcessIdOfThread(thread: RawHandle) -> u32;
    fn ResumeThread(thread: RawHandle) -> u32;
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatus) -> i32;
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(
        job: RawHandle,
        class: u32,
        information: *const c_void,
        length: u32,
    ) -> i32;
    fn QueryInformationJobObject(
        job: RawHandle,
        class: u32,
        information: *mut c_void,
        length: u32,
        returned_length: *mut u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn IsProcessInJob(process: RawHandle, job: RawHandle, result: *mut i32) -> i32;
    fn GetCurrentProcess() -> RawHandle;
}

/// The error for a system call that just failed on this thread.
fn os_error(operation: &'static str) -> CapError {
    CapError::Os {
        operation,
        detail: std::io::Error::last_os_error().to_string(),
    }
}

/// The physical main memory of the machine in bytes.
pub(crate) fn physical_memory_bytes() -> Result<u64, CapError> {
    let mut status = MemoryStatus {
        length: size_of::<MemoryStatus>() as u32,
        ..MemoryStatus::default()
    };
    // SAFETY: the pointer is valid and writable for the whole structure, whose layout is
    // MEMORYSTATUSEX and whose first member states its size, as the call requires. The
    // structure consists of integers only, so whatever Windows writes is a valid value.
    // Windows does not keep the pointer.
    let succeeded = unsafe { GlobalMemoryStatusEx(&mut status) };
    if succeeded == 0 {
        return Err(os_error("GlobalMemoryStatusEx"));
    }
    Ok(status.total_physical)
}

/// Writes `information` to `job`.
fn set<Information: JobInformation>(
    job: &OwnedHandle,
    information: &Information,
) -> Result<(), CapError> {
    // SAFETY: `job` is an open job handle. The pointer is valid for `LENGTH` bytes for the
    // whole call, and `JobInformation` guarantees that class and layout belong together.
    // Windows does not keep the pointer.
    let succeeded = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            Information::CLASS,
            std::ptr::from_ref(information).cast(),
            Information::LENGTH,
        )
    };
    if succeeded == 0 {
        return Err(os_error("SetInformationJobObject"));
    }
    Ok(())
}

/// Reads the structure `Information` from `job`.
fn query<Information: JobInformation>(job: &OwnedHandle) -> Result<Information, CapError> {
    let mut information = Information::default();
    let mut returned_length = 0;
    // SAFETY: `job` is an open job handle. The pointer is valid and writable for `LENGTH`
    // bytes, `JobInformation` guarantees that class and layout belong together and that
    // whatever Windows writes is a valid value. Windows keeps neither pointer.
    let succeeded = unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            Information::CLASS,
            std::ptr::from_mut(&mut information).cast(),
            Information::LENGTH,
            &mut returned_length,
        )
    };
    if succeeded == 0 {
        return Err(os_error("QueryInformationJobObject"));
    }
    if returned_length != Information::LENGTH {
        return Err(CapError::NotConfirmed {
            what: "the size of the job information",
        });
    }
    Ok(information)
}

/// Creates an unnamed job with `limits` and returns it with the bounds read back from it.
pub(crate) fn create_job(limits: NativeLimits) -> Result<(OwnedHandle, CapLimits), CapError> {
    // SAFETY: both arguments may be null; that asks for default security, a handle that
    // child processes do not inherit, and no name.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(os_error("CreateJobObjectW"));
    }
    // SAFETY: `raw` is a handle that was just created, is not null and is owned by nobody
    // else; ownership passes to `OwnedHandle` exactly once.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };

    set(
        &job,
        &ExtendedLimit {
            basic: BasicLimit {
                limit_flags: LIMIT_FLAGS,
                ..BasicLimit::default()
            },
            job_memory_limit: limits.memory_bytes,
            ..ExtendedLimit::default()
        },
    )?;
    set(
        &job,
        &CpuRate {
            control_flags: CPU_RATE_FLAGS,
            cpu_rate: limits.cpu_rate,
        },
    )?;

    let memory: ExtendedLimit = query(&job)?;
    let processor: CpuRate = query(&job)?;
    let confirmed = memory.basic.limit_flags == LIMIT_FLAGS
        && memory.job_memory_limit == limits.memory_bytes
        && processor.control_flags == CPU_RATE_FLAGS
        && processor.cpu_rate == limits.cpu_rate;
    let read_back = u8::try_from(processor.cpu_rate / 100)
        .ok()
        .zip(u32::try_from(memory.job_memory_limit / BYTES_PER_MIB).ok())
        .filter(|_| confirmed)
        .map(|(cpu_percent, memory_mib)| CapLimits {
            cpu_percent,
            memory_mib,
        })
        .ok_or(CapError::NotConfirmed {
            what: "the requested bounds",
        })?;
    Ok((job, read_back))
}

/// Places `process` in `job`.
///
/// # Safety
///
/// `job` must be an open job handle. `process` must be a process handle that is valid for
/// the duration of the call and carries the rights `PROCESS_SET_QUOTA` and
/// `PROCESS_TERMINATE`.
unsafe fn assign(job: RawHandle, process: RawHandle) -> Result<(), CapError> {
    // SAFETY: the caller guarantees both handles; Windows keeps neither.
    if unsafe { AssignProcessToJobObject(job, process) } == 0 {
        return Err(os_error("AssignProcessToJobObject"));
    }
    Ok(())
}

/// Checks that `process` is a member of `job`.
///
/// # Safety
///
/// `job` must be an open job handle. `process` must be a process handle that is valid for
/// the duration of the call and carries the right `PROCESS_QUERY_LIMITED_INFORMATION`.
unsafe fn confirm_membership(job: RawHandle, process: RawHandle) -> Result<(), CapError> {
    let mut is_member = 0;
    // SAFETY: the caller guarantees both handles; the result pointer is valid for the
    // call and not kept.
    if unsafe { IsProcessInJob(process, job, &mut is_member) } == 0 {
        return Err(os_error("IsProcessInJob"));
    }
    if is_member == 0 {
        return Err(CapError::NotConfirmed {
            what: "the membership of the process in the job",
        });
    }
    Ok(())
}

/// Places `child` in `job`.
///
/// When this fails, the caller drops `job`; that ends the child if it had been placed.
pub(crate) fn assign_child(job: &OwnedHandle, child: &Child) -> Result<(), CapError> {
    let (job, process) = (job.as_raw_handle(), child.as_raw_handle());
    // SAFETY: `job` is borrowed from its owner. `child` owns its process handle, which the
    // standard library opened with all access rights; the borrow keeps it open.
    let assigned = unsafe { assign(job, process) };
    assigned?;
    // SAFETY: as above.
    unsafe { confirm_membership(job, process) }
}

/// Places the calling process in `job` and keeps the job open until the process ends.
pub(crate) fn assign_current_process(job: OwnedHandle) -> Result<(), CapError> {
    // SAFETY: the function has no preconditions. It returns a pseudo handle that always
    // denotes the calling process, carries all access rights and needs no closing.
    let this_process = unsafe { GetCurrentProcess() };
    let job_handle = job.as_raw_handle();
    // SAFETY: `job` is still owned here, and `this_process` is the pseudo handle above.
    // When the call fails, this process is not in the job and dropping `job` is harmless.
    let assigned = unsafe { assign(job_handle, this_process) };
    assigned?;
    // From here on, closing the job would end this very process. The handle therefore
    // stays open until the process ends, which is also when the cap is meant to end.
    std::mem::forget(job);
    // SAFETY: the job handle was just leaked and therefore stays open; `this_process` is
    // the pseudo handle above.
    unsafe { confirm_membership(job_handle, this_process) }
}

/// Starts `command` with its first thread held, so that the program runs no instruction
/// until [`resume`] lets it, and without a console window. Replaces the creation flags set
/// on `command` before.
pub(crate) fn spawn_held(command: &mut Command) -> std::io::Result<Child> {
    command
        .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
        .spawn()
}

/// Lets every thread of `child`, started by [`spawn_held`], run.
///
/// A process that was started held has exactly one thread, and it cannot end before it
/// runs; so the thread found in the snapshot is still the thread of `child` when it is
/// resumed. That is checked all the same before it is resumed.
pub(crate) fn resume(child: &Child) -> Result<(), CapError> {
    let process_id = child.id();
    // SAFETY: the call has no preconditions; the process id is ignored for this kind of
    // snapshot. On failure it returns `INVALID_HANDLE_VALUE`, which is checked below.
    let raw = unsafe { CreateToolhelp32Snapshot(SNAPSHOT_THREADS, 0) };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(os_error("CreateToolhelp32Snapshot"));
    }
    // SAFETY: `raw` is a valid snapshot handle that was just created and is owned by
    // nobody else; ownership passes to `OwnedHandle` exactly once, which closes it on every
    // way out of this function.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = ThreadEntry {
        size: size_of::<ThreadEntry>() as u32,
        ..ThreadEntry::default()
    };
    // SAFETY: `snapshot` is open. The pointer is valid and writable for the whole
    // structure, whose layout is THREADENTRY32 and whose first member states its size, as
    // the call requires; it consists of integers only. Windows does not keep the pointer.
    let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    let mut resumed = 0_usize;
    while found {
        if entry.owner_process_id == process_id {
            resume_thread(entry.thread_id, process_id)?;
            resumed += 1;
        }
        // SAFETY: as for `Thread32First` above; the size member is still set.
        found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    let ended = std::io::Error::last_os_error();
    if ended.raw_os_error() != Some(ERROR_NO_MORE_FILES) {
        return Err(CapError::Os {
            operation: "Thread32Next",
            detail: ended.to_string(),
        });
    }
    if resumed == 0 {
        return Err(CapError::NotConfirmed {
            what: "the thread of the started process",
        });
    }
    Ok(())
}

/// Resumes the thread `thread_id`, once it is confirmed to belong to `process_id`.
fn resume_thread(thread_id: u32, process_id: u32) -> Result<(), CapError> {
    // SAFETY: the call has no preconditions; it returns null on failure, which is checked.
    let raw = unsafe { OpenThread(THREAD_RESUME_ACCESS, 0, thread_id) };
    if raw.is_null() {
        return Err(os_error("OpenThread"));
    }
    // SAFETY: `raw` is a valid thread handle that was just opened and is owned by nobody
    // else; ownership passes to `OwnedHandle` exactly once, which closes it on every way out
    // of this function.
    let thread = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: `thread` is open and carries THREAD_QUERY_LIMITED_INFORMATION.
    let owner = unsafe { GetProcessIdOfThread(thread.as_raw_handle()) };
    if owner != process_id {
        return Err(CapError::NotConfirmed {
            what: "the thread of the started process",
        });
    }
    // SAFETY: `thread` is open and carries THREAD_SUSPEND_RESUME.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == RESUME_FAILED {
        return Err(os_error("ResumeThread"));
    }
    Ok(())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_bytes_for_caller: *mut u64,
        total_bytes: *mut u64,
        total_free_bytes: *mut u64,
    ) -> i32;
}

/// The bytes the calling user may still write on the disk that holds `folder`, which has
/// to exist. Disk quotas are respected.
pub(crate) fn free_bytes_for_caller(folder: &std::path::Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;

    let mut name: Vec<u16> = folder.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the folder name holds a NUL character",
        ));
    }
    name.push(0);
    let mut free_for_caller: u64 = 0;
    // SAFETY: `name` is a NUL-terminated UTF-16 string that lives for the whole call. The
    // first out pointer is valid and writable for one u64; the other two may be null, as
    // the documentation of GetDiskFreeSpaceExW allows. Windows does not keep the pointers.
    let succeeded = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut free_for_caller,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if succeeded == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(free_for_caller)
}

/// `SHELLEXECUTEINFOW` (`shellapi.h`).
#[repr(C)]
struct ShellExecuteInfo {
    size: u32,
    mask: u32,
    window: *mut c_void,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    instance: *mut c_void,
    id_list: *mut c_void,
    class: *const u16,
    class_key: *mut c_void,
    hot_key: u32,
    icon_or_monitor: *mut c_void,
    process: *mut c_void,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ShellExecuteInfo>() == 112);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<ShellExecuteInfo>() == 60);

/// `SEE_MASK_NOASYNC`: the call returns only once the target was handed over, which a thread
/// without a message loop that ends right after needs.
const SHELL_NO_ASYNC: u32 = 0x0000_0100;
/// `SEE_MASK_FLAG_NO_UI`: an error is returned, not shown in a window of the system.
const SHELL_NO_UI: u32 = 0x0000_0400;
/// `SW_SHOWNORMAL`.
const SHOW_NORMAL: i32 = 1;
/// `COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`, as the documentation of
/// `ShellExecuteExW` asks for.
const COM_FOR_SHELL: u32 = 0x2 | 0x4;

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfo) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, mode: u32) -> i32;
    fn CoUninitialize();
}

/// Hands `target` to the shell with `verb`, without arguments. The caller has checked
/// `target` ([`crate::shell`]).
///
/// The call runs on a thread of its own, because it needs COM in a mode that the thread of
/// the caller may not be in.
pub(crate) fn shell_execute(
    verb: &str,
    target: impl IntoIterator<Item = u16>,
) -> Result<(), ShellError> {
    let failed = |detail: String| ShellError::Failed { detail };
    let verb = wide(verb.encode_utf16())?;
    let target = wide(target)?;
    std::thread::Builder::new()
        .name("easylabs-shell".to_owned())
        .spawn(move || {
            // SAFETY: the first argument is reserved and has to be null. The thread was just
            // started and ends below, so nothing else depends on its mode of COM.
            let started = unsafe { CoInitializeEx(null(), COM_FOR_SHELL) } >= 0;
            let result = shell_execute_here(&verb, &target);
            if started {
                // SAFETY: balances the successful call above, on the same thread.
                unsafe { CoUninitialize() };
            }
            result
        })
        .map_err(|error| failed(error.to_string()))?
        .join()
        .unwrap_or_else(|_| Err(failed("the call ended unexpectedly".to_owned())))
}

/// `text` as a NUL-terminated UTF-16 string; refused if it holds a NUL itself, which would
/// cut it short.
fn wide(text: impl IntoIterator<Item = u16>) -> Result<Vec<u16>, ShellError> {
    let mut text: Vec<u16> = text.into_iter().collect();
    if text.contains(&0) {
        return Err(ShellError::Refused {
            reason: "it holds a NUL character",
        });
    }
    text.push(0);
    Ok(text)
}

/// Calls the shell on this thread. Both strings end with a NUL.
fn shell_execute_here(verb: &[u16], target: &[u16]) -> Result<(), ShellError> {
    let mut info = ShellExecuteInfo {
        size: size_of::<ShellExecuteInfo>() as u32,
        mask: SHELL_NO_ASYNC | SHELL_NO_UI,
        window: std::ptr::null_mut(),
        verb: verb.as_ptr(),
        file: target.as_ptr(),
        parameters: null(),
        directory: null(),
        show: SHOW_NORMAL,
        instance: std::ptr::null_mut(),
        id_list: std::ptr::null_mut(),
        class: null(),
        class_key: std::ptr::null_mut(),
        hot_key: 0,
        icon_or_monitor: std::ptr::null_mut(),
        process: std::ptr::null_mut(),
    };
    // SAFETY: the pointer is valid and writable for the whole structure, whose layout is
    // SHELLEXECUTEINFOW and whose first member states its size, as the call requires. `verb`
    // and `target` are NUL-terminated UTF-16 strings that live for the whole call; the other
    // pointers may be null. The mask does not ask for a process handle, so there is none to
    // close.
    let succeeded = unsafe { ShellExecuteExW(&mut info) };
    if succeeded == 0 {
        return Err(ShellError::Failed {
            detail: std::io::Error::last_os_error().to_string(),
        });
    }
    Ok(())
}

/// `MB_OK | MB_ICONERROR | MB_SETFOREGROUND`: one button, the sign of an error, and in front
/// of the windows of other programs.
const MESSAGE_STYLE: u32 = 0x0000_0010 | 0x0001_0000;

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, style: u32) -> i32;
}

/// Shows `text` in a message window of Windows until the person closes it.
pub(crate) fn message_box(title: &str, text: &str) -> Result<(), ShellError> {
    let title = wide(title.encode_utf16())?;
    let text = wide(text.encode_utf16())?;
    // SAFETY: both strings are NUL-terminated UTF-16 strings that live for the whole call,
    // which returns only once the window is closed. The owner may be null: the message then
    // belongs to no window of the program.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MESSAGE_STYLE,
        )
    };
    if answer == 0 {
        return Err(ShellError::Failed {
            detail: std::io::Error::last_os_error().to_string(),
        });
    }
    Ok(())
}

/// `ES_CONTINUOUS`: what a thread asks for holds until it asks for something else.
const UNTIL_CHANGED: u32 = 0x8000_0000;
/// `ES_SYSTEM_REQUIRED`: the computer does not go to sleep by itself. The screen has a flag of
/// its own, `ES_DISPLAY_REQUIRED`, which this crate does not ask for.
pub(crate) const COMPUTER_NEEDED: u32 = 0x0000_0001;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(state: u32) -> u32;
}

/// Tells Windows what the calling thread needs from now on, [`COMPUTER_NEEDED`] or 0 for
/// nothing, and returns what it asked for before. A refusal changes nothing and looks like a
/// thread that asked for nothing.
pub(crate) fn thread_needs(flags: u32) -> u32 {
    // SAFETY: the call takes a number and no memory, and changes nothing but what Windows keeps
    // about the calling thread, which it forgets when that thread ends.
    let before = unsafe { SetThreadExecutionState(UNTIL_CHANGED | flags) };
    before & !UNTIL_CHANGED
}
