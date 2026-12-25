//! Unit tests of the cap. The Windows tests start this test program a second time as the
//! process to cap; `test_worker` is the part that runs in that second process.

use crate::{
    CapError, CapLimits, MAX_MEMORY_MIB,
    limits::{BYTES_PER_MIB, NativeLimits},
};

fn limits(cpu_percent: u8, memory_mib: u32) -> CapLimits {
    CapLimits {
        cpu_percent,
        memory_mib,
    }
}

#[test]
fn limits_reject_invalid_inputs() {
    assert_eq!(
        limits(25, 128).to_native(),
        Ok(NativeLimits {
            cpu_rate: 2500,
            memory_bytes: 128 * BYTES_PER_MIB,
        })
    );
    assert_eq!(
        limits(0, 128).to_native(),
        Err(CapError::CpuPercentOutOfRange { value: 0 })
    );
    assert_eq!(
        limits(101, 128).to_native(),
        Err(CapError::CpuPercentOutOfRange { value: 101 })
    );
    assert_eq!(
        limits(25, 0).to_native(),
        Err(CapError::MemoryOutOfRange {
            value: 0,
            maximum: MAX_MEMORY_MIB,
        })
    );
    assert_eq!(
        limits(25, u32::MAX).to_native(),
        Err(CapError::MemoryOutOfRange {
            value: u32::MAX,
            maximum: MAX_MEMORY_MIB,
        })
    );
}

#[test]
fn limits_accept_both_ends_of_each_range() {
    assert!(limits(1, 1).to_native().is_ok());
    assert!(limits(100, MAX_MEMORY_MIB).to_native().is_ok());
    assert!(limits(100, MAX_MEMORY_MIB + 1).to_native().is_err());
}

#[test]
fn every_error_has_its_own_stable_code() {
    let errors = [
        CapError::CpuPercentOutOfRange { value: 0 },
        CapError::MemoryOutOfRange {
            value: 0,
            maximum: MAX_MEMORY_MIB,
        },
        CapError::Unsupported,
        CapError::Os {
            operation: "CreateJobObjectW",
            detail: String::new(),
        },
        CapError::NotConfirmed { what: "the bounds" },
    ];
    let codes: Vec<&str> = errors.iter().map(CapError::code).collect();
    assert_eq!(
        codes,
        [
            "EL-CAPS-001",
            "EL-CAPS-002",
            "EL-CAPS-003",
            "EL-CAPS-004",
            "EL-CAPS-005"
        ]
    );
}

#[test]
fn support_is_reported_where_a_cap_is_built() {
    let built = cfg!(any(windows, target_os = "linux", target_os = "macos"));
    assert_eq!(crate::supported(), built);
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
fn the_main_memory_of_the_machine_is_reported_in_mib() {
    let memory = crate::machine_memory_mib().unwrap();
    // Every machine that runs one of these systems has more than 64 MiB and less than 1 PiB.
    assert!(memory > 64 && memory < 1 << 30, "{memory} MiB");
    assert_eq!(crate::machine_memory_mib().unwrap(), memory);
}

#[cfg(not(windows))]
#[test]
fn other_systems_report_unsupported() {
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    assert_eq!(crate::machine_memory_mib(), Err(CapError::Unsupported));
    assert_eq!(
        crate::cap_current_process(limits(25, 128)),
        Err(CapError::Unsupported)
    );
    assert_eq!(
        crate::cap_current_process(limits(0, 128)),
        Err(CapError::CpuPercentOutOfRange { value: 0 })
    );
}

#[cfg(windows)]
mod windows {
    use super::limits;
    use crate::{CapError, Caps, limits::BYTES_PER_MIB};
    use std::io::{Read, Write};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    /// Set in the second process; its value selects what that process does.
    const WORKER_VARIABLE: &str = "EASYLABS_CAPS_TEST_WORKER";

    fn child(marker: &str) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::windows::test_worker",
                "--ignored",
                "--nocapture",
            ])
            .env(WORKER_VARIABLE, marker)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn end(child: &mut Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    fn attach(child: &mut Child) -> Caps {
        Caps::attach(child, limits(25, 128)).unwrap_or_else(|error| {
            end(child);
            panic!("{error} [{}]", error.code());
        })
    }

    fn exit(child: &mut Child) -> ExitStatus {
        // Keep failed cleanup from hanging the test process indefinitely.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some(exit) = child.try_wait().unwrap() {
                return exit;
            }
            thread::sleep(Duration::from_millis(15));
        }
        end(child);
        panic!("the capped test worker did not exit");
    }

    /// Not a check: the part of the tests above that runs in the second process. It is
    /// ignored, so that an ordinary run lists it as ignored instead of counting it as passed;
    /// the second process is started with `--ignored`.
    #[test]
    #[ignore = "the second process of the tests of the job; started by them, checks nothing alone"]
    fn test_worker() {
        let Ok(marker) = std::env::var(WORKER_VARIABLE) else {
            return;
        };
        let mut byte = [0];
        std::io::stdin().read_exact(&mut byte).unwrap();
        if marker == "alloc" && byte == *b"M" {
            // Ask for one allocation just above the 128 MiB bound of the job.
            let mut buffer = Vec::<u8>::new();
            let refused = buffer.try_reserve_exact(129 * BYTES_PER_MIB).is_err();
            std::process::exit(if refused { 42 } else { 43 });
        }
        std::process::exit(44);
    }

    #[test]
    fn windows_job_reads_back_and_enforces_committed_memory() {
        let mut child = child("alloc");
        let caps = attach(&mut child);
        assert_eq!(caps.limits(), limits(25, 128));
        child.stdin.as_mut().unwrap().write_all(b"M").unwrap();
        assert_eq!(exit(&mut child).code(), Some(42));
    }

    #[test]
    fn closing_job_terminates_the_blocked_worker() {
        let mut child = child("wait");
        let caps = attach(&mut child);
        assert!(child.try_wait().unwrap().is_none());
        drop(caps);
        // Ending a job may report status zero on Windows. The writing end of the worker's
        // input stays open, so the worker cannot leave its read on its own.
        let _status = exit(&mut child);
    }

    #[test]
    fn refused_limits_leave_the_worker_running() {
        let mut child = child("wait");
        let result = Caps::attach(&child, limits(0, 128));
        let still_running = child.try_wait().unwrap().is_none();
        end(&mut child);
        assert_eq!(
            result.map(|caps| caps.limits()),
            Err(CapError::CpuPercentOutOfRange { value: 0 })
        );
        assert!(still_running);
    }
}

#[cfg(windows)]
mod start {
    //! A child started under a cap whose very first act is to start a child of its own.
    //! The test program is started a second and a third time for them; `start_helper` is
    //! the part that runs there.

    use super::limits;
    use crate::{CapError, Caps, SpawnError};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    /// Set in the helper processes; its value says which of the two a process is.
    const ROLE: &str = "EASYLABS_CAPS_TEST_START_ROLE";
    /// Set in the helper processes: the folder they share with the test.
    const FOLDER: &str = "EASYLABS_CAPS_TEST_START_FOLDER";
    /// The longest a helper lives, whatever happens to the test.
    const HELPER_LIFE: Duration = Duration::from_secs(90);

    /// A folder of its own for one test, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-caps-start-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Ends every helper that is still there, then removes the folder.
            let _ = fs::write(self.0.join("stop"), b"");
            lock_frees(&self.0.join("grandchild.lock"), Duration::from_secs(10));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn helper(role: &str, folder: &Path) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "tests::start::start_helper", "--nocapture"])
            .env(ROLE, role)
            .env(FOLDER, folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Waits until `path` exists, at most `limit`; whether it does.
    fn appears(path: &Path, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while !path.exists() {
            if Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Whether the lock on the file at `path` is free within `limit`, which means that the
    /// process that held it has ended. A file that is not there is free.
    fn lock_frees(path: &Path, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            match fs::OpenOptions::new().write(true).open(path) {
                Err(_) => return true,
                Ok(file) if file.try_lock().is_ok() => return true,
                Ok(_) => {}
            }
            if Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for the file `stop`, at most [`HELPER_LIFE`], then ends the process.
    fn live_until_stopped(folder: &Path) -> ! {
        appears(&folder.join("stop"), HELPER_LIFE);
        std::process::exit(0);
    }

    #[test]
    fn start_helper() {
        let (Ok(role), Some(folder)) = (std::env::var(ROLE), std::env::var_os(FOLDER)) else {
            return;
        };
        let folder = PathBuf::from(folder);
        match role.as_str() {
            "child" => {
                // The first act of the child: it starts a child of its own.
                let mut grandchild = helper("grandchild", &folder).spawn().unwrap();
                appears(&folder.join("stop"), HELPER_LIFE);
                // The grandchild ends on the same signal, or after the same time.
                let _ = grandchild.wait();
                std::process::exit(0);
            }
            "grandchild" => {
                let lock = fs::File::create(folder.join("grandchild.lock")).unwrap();
                lock.lock().unwrap();
                fs::write(folder.join("grandchild.ready"), b"").unwrap();
                live_until_stopped(&folder);
            }
            _ => std::process::exit(2),
        }
    }

    #[test]
    fn what_a_child_starts_first_is_under_its_cap_and_ends_with_it() {
        let scratch = Scratch::new();
        let folder = &scratch.0;
        let ready = folder.join("grandchild.ready");
        let mut command = helper("child", folder);
        // A child that ran before its cap is in place would start its own child in this
        // time; a child that is held until then cannot.
        let (mut child, caps) = Caps::spawn_with(&mut command, limits(50, 256), |_| {
            appears(&ready, Duration::from_secs(5));
        })
        .unwrap();
        let grandchild_started = appears(&ready, Duration::from_secs(120));
        drop(caps);
        let grandchild_ended = lock_frees(&folder.join("grandchild.lock"), Duration::from_secs(30));
        let _ = child.kill();
        let _ = child.wait();
        drop(scratch);
        assert!(grandchild_started, "the child did not start its own child");
        assert!(
            grandchild_ended,
            "the child of the child outlived the cap: it was started before the cap was in place"
        );
    }

    #[test]
    fn bounds_outside_their_range_start_nothing() {
        let scratch = Scratch::new();
        let mut command = helper("child", &scratch.0);
        let refused = Caps::spawn(&mut command, limits(0, 256)).map(|_| ());
        assert!(
            matches!(
                refused,
                Err(SpawnError::Cap(CapError::CpuPercentOutOfRange { value: 0 }))
            ),
            "{refused:?}"
        );
        let ready = scratch.0.join("grandchild.ready");
        assert!(!appears(&ready, Duration::from_secs(2)));
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_error_of_the_start() {
        let scratch = Scratch::new();
        let mut command = Command::new(scratch.0.join("missing.exe"));
        let refused = Caps::spawn(&mut command, limits(50, 256)).map(|_| ());
        assert!(matches!(refused, Err(SpawnError::Start(_))), "{refused:?}");
    }
}
