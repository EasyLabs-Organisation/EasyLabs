//! The detection with stand-in probes: one that hangs, one that fails, one that panics.
//! None of these tests needs a graphics card.

mod common;

use common::*;
use easylabs_devices::probes::{ProcessorProbe, SystemProbe, default_probes};
use easylabs_devices::{
    AcceleratorKind, Backend, DetectOptions, DeviceRef, DeviceStatus, Discovery, Findings, Memory,
    Probe, ProbeError, ProbeKind, ProbeOutcome, Rules, SystemPart, Usability, Vendor, assess,
    detect,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A probe that answers with fixed findings.
struct Answers(ProbeKind, Findings);

impl Probe for Answers {
    fn kind(&self) -> ProbeKind {
        self.0
    }
    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        Ok(self.1.clone())
    }
}

/// A probe that does not answer for a long time, like a hanging driver.
struct Hangs;

impl Probe for Hangs {
    fn kind(&self) -> ProbeKind {
        ProbeKind::Graphics {
            backend: Backend::Dx12,
        }
    }
    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        std::thread::sleep(Duration::from_secs(30));
        Ok(Findings::default())
    }
}

/// A probe whose driver reports an error.
struct Fails;

impl Probe for Fails {
    fn kind(&self) -> ProbeKind {
        ProbeKind::Graphics {
            backend: Backend::Gl,
        }
    }
    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        Err(ProbeError::Driver {
            detail: "the driver refused".to_owned(),
        })
    }
}

/// A probe that panics, like a driver binding that asserts.
struct Panics;

impl Probe for Panics {
    fn kind(&self) -> ProbeKind {
        ProbeKind::System
    }
    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        panic!("stand-in for a panicking driver binding");
    }
}

fn vulkan_with_intel() -> Box<dyn Probe> {
    Box::new(Answers(
        ProbeKind::Graphics {
            backend: Backend::Vulkan,
        },
        Findings {
            adapters: vec![intel_integrated(Backend::Vulkan)],
            ..Findings::default()
        },
    ))
}

/// The time limit of a detection with a hanging probe among quick ones.
const LIMIT: Duration = Duration::from_secs(5);

#[test]
fn a_hanging_a_failing_and_a_panicking_probe_do_not_stop_the_detection() {
    let started = Instant::now();
    let inventory = detect(
        vec![
            vulkan_with_intel(),
            Box::new(Hangs),
            Box::new(Fails),
            Box::new(Panics),
        ],
        &DetectOptions {
            // Long enough for the quick probes to get a thread on a busy computer: only the
            // hanging one may run out of it.
            probe_timeout: LIMIT,
        },
    );
    let took = started.elapsed();
    // Not much longer than the limit; the margin only absorbs a busy computer.
    assert!(
        took < LIMIT + Duration::from_secs(10),
        "the detection waited {took:?}"
    );

    assert_eq!(inventory.graphics.len(), 1);
    assert_eq!(inventory.graphics[0].vendor, Vendor::Intel);
    let outcomes: Vec<(ProbeKind, ProbeOutcome)> = inventory
        .probes
        .iter()
        .map(|report| (report.probe, report.outcome.clone()))
        .collect();
    assert_eq!(
        outcomes,
        vec![
            (
                ProbeKind::Graphics {
                    backend: Backend::Vulkan
                },
                ProbeOutcome::Completed { found: 1 }
            ),
            (
                ProbeKind::Graphics {
                    backend: Backend::Dx12
                },
                ProbeOutcome::TimedOut {
                    limit_ms: u64::try_from(LIMIT.as_millis()).unwrap()
                }
            ),
            (
                ProbeKind::Graphics {
                    backend: Backend::Gl
                },
                ProbeOutcome::Failed {
                    error: ProbeError::Driver {
                        detail: "the driver refused".to_owned()
                    }
                }
            ),
            (ProbeKind::System, ProbeOutcome::Panicked),
        ]
    );

    // The judgement still works and lists the three problems.
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(assessment.problems.len(), 3);
    let gpu = DeviceRef::Graphics {
        id: "gpu0".to_owned(),
    };
    // On a Mac the engine computes with Metal alone, and it was Vulkan that found this card.
    let is_usable = assessment.verdict(&gpu).unwrap().usability != Usability::No;
    assert_eq!(is_usable, !cfg!(target_os = "macos"));
}

#[test]
fn a_detection_with_only_hanging_probes_ends_at_the_limit() {
    let started = Instant::now();
    let inventory = detect(
        vec![Box::new(Hangs), Box::new(Hangs)],
        &DetectOptions {
            probe_timeout: Duration::from_millis(200),
        },
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(inventory.graphics.is_empty());
    assert!(
        inventory
            .probes
            .iter()
            .all(|report| report.outcome == ProbeOutcome::TimedOut { limit_ms: 200 })
    );
}

#[test]
fn a_time_limit_too_large_for_the_clock_does_not_stop_the_detection() {
    for probe_timeout in [Duration::MAX, Duration::from_secs(u64::MAX / 2)] {
        let inventory = detect(vec![vulkan_with_intel()], &DetectOptions { probe_timeout });
        assert_eq!(inventory.graphics.len(), 1);
        assert_eq!(
            inventory.probes[0].outcome,
            ProbeOutcome::Completed { found: 1 }
        );
    }
}

#[test]
fn the_processor_probe_reports_threads_on_any_machine() {
    let inventory = detect(
        vec![Box::new(ProcessorProbe)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(10),
        },
    );
    assert!(inventory.cpu.available_threads.unwrap_or(0) >= 1);
    assert_eq!(inventory.os, easylabs_components::Os::current());
}

/// The kernel of Windows names the size of the memory at once, whatever becomes of the helper
/// program that is asked for the rest.
#[cfg(windows)]
#[test]
fn the_size_of_the_memory_is_known_without_the_helper_program() {
    let missing = SystemProbe::windows_cim(PathBuf::from("this-program-does-not-exist.exe"));
    let inventory = detect(
        vec![Box::new(ProcessorProbe), Box::new(missing)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(10),
        },
    );
    assert!(
        matches!(inventory.memory.total, Memory::ReportedBySystem { bytes } if bytes > 0),
        "{:?}",
        inventory.memory
    );
    assert_eq!(inventory.memory.available, Memory::Unknown);
}

#[test]
fn a_missing_helper_program_is_a_failed_probe() {
    let probe = SystemProbe::windows_cim(PathBuf::from("this-program-does-not-exist.exe"));
    let inventory = detect(
        vec![Box::new(probe)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(10),
        },
    );
    match &inventory.probes[0].outcome {
        ProbeOutcome::Failed { error } => assert_eq!(error.code(), "EL-DEVICES-103"),
        other => panic!("expected a failure, got {other:?}"),
    }
    assert_eq!(inventory.memory.total, Memory::Unknown);
}

/// On Linux the system probe reads the files of the system itself, wherever this program
/// runs and whatever its environment says, and finds the memory there.
#[cfg(target_os = "linux")]
#[test]
fn the_system_probe_reads_the_files_of_this_system() {
    let probe = SystemProbe::for_this_system().expect("Linux has a system probe");
    assert_eq!(probe, SystemProbe::linux_files(PathBuf::from("/")));
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
    let memory = findings.memory.expect("the system names its memory");
    assert!(
        matches!(memory.total, Memory::ReportedBySystem { bytes } if bytes > 0),
        "{memory:?}"
    );
    assert!(findings.cpu.is_some(), "the system names its processor");
}

/// On macOS the system probe asks the kernel, which always knows its memory and processor.
#[cfg(target_os = "macos")]
#[test]
fn the_system_probe_asks_the_kernel_of_this_mac() {
    let probe = SystemProbe::for_this_system().expect("macOS has a system probe");
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
    let memory = findings.memory.expect("the system names its memory");
    for part in [memory.total, memory.available] {
        assert!(
            matches!(part, Memory::ReportedBySystem { bytes } if bytes > 0),
            "{memory:?}"
        );
    }
    let cpu = findings.cpu.expect("the system names its processor");
    assert!(
        cpu.name.is_some() && cpu.physical_cores.is_some(),
        "{cpu:?}"
    );
    assert_eq!(findings.undetermined, [SystemPart::Accelerators]);
}

/// Marks a run of this test program as the child of
/// [`the_system_probe_does_not_take_the_windows_folder_from_the_environment`].
#[cfg(windows)]
const CHILD: &str = "EASYLABS_DEVICES_TEST_CHILD";

/// What the child of
/// [`the_system_probe_does_not_take_the_windows_folder_from_the_environment`] writes in
/// front of the outcome of its probe, so that the parent knows the probe ran in it.
#[cfg(windows)]
const CHILD_RAN: &str = "EASYLABS-DEVICES-CHILD-PROBE-OUTCOME";

/// The outcome of the system probe of this machine as one word: `completed`, or the code
/// of its error. The details stay out: they are not compared.
#[cfg(windows)]
fn system_probe_outcome() -> (String, String) {
    let probe = SystemProbe::for_this_system().expect("Windows has a system probe");
    let inventory = detect(
        vec![Box::new(probe)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(60),
        },
    );
    let outcome = &inventory.probes[0].outcome;
    let word = match outcome {
        ProbeOutcome::Completed { .. } => "completed".to_owned(),
        ProbeOutcome::Failed { error } => error.code().to_owned(),
        other => format!("{other:?}"),
    };
    (word, format!("{inventory:#?}"))
}

/// The variables of the environment that name the Windows folder can be changed by
/// whoever starts the program. The system probe must neither start a program they point
/// to nor give up when they are missing. The test starts this test program again with a
/// changed environment and lets the child run the probe.
///
/// What is checked is what the name says, and only that: the variables change nothing
/// about the outcome of the probe. The test first runs the probe here, in the environment
/// as it is, then in a child without the variables and in one where they point to a folder
/// that looks like a Windows folder, whose `powershell.exe` is no program. Had the probe
/// taken the program from the variables, it would have found none or could not have
/// started it, and failed (EL-DEVICES-103).
///
/// - Here the probe answers completely: so must the children.
/// - Here the Windows PowerShell ran and answered, but its answer could not be used
///   (EL-DEVICES-105; a session that the CIM service refuses, such as one opened over the
///   network for a person without special rights): the children must end the same way.
///   That they started the right program is checked; that its answer is complete is not,
///   and the error output says so ("NOT CHECKED").
/// - Here the probe fails in another way: nothing can be compared, and the error output
///   says so.
///
/// What the answer holds (the language of the system, its code page, how many adapters it
/// lists, how they are merged) is not checked here. Where a child does not end as expected,
/// its whole output is shown, both streams.
#[cfg(windows)]
#[test]
fn the_system_probe_does_not_take_the_windows_folder_from_the_environment() {
    let name = "the_system_probe_does_not_take_the_windows_folder_from_the_environment";
    if std::env::var_os(CHILD).is_some() {
        let (word, _) = system_probe_outcome();
        // On a line of its own: the test harness has written the name of the test before.
        println!("\n{CHILD_RAN}: {word}");
        return;
    }
    let (here, inventory) = system_probe_outcome();
    match here.as_str() {
        "completed" => {}
        "EL-DEVICES-105" => not_checked(&format!(
            "the Windows PowerShell answered, but its answer could not be used in this \
             session, also in the environment as it is (EL-DEVICES-105); that the probe \
             starts the right program is checked, that its answer is complete without the \
             variables is not. The inventory here: {inventory}"
        )),
        _ => {
            not_checked(&format!(
                "the system probe fails here in the environment as it is ({here}), so there \
                 is nothing to compare. The inventory here: {inventory}"
            ));
            return;
        }
    }
    // A folder that looks like a Windows folder; its "powershell.exe" is no program.
    let fake = Scratch::new("fake-windows");
    fake.write(
        "System32/WindowsPowerShell/v1.0/powershell.exe",
        "not a program",
    );
    let this_program = std::env::current_exe().unwrap();
    for pointed_elsewhere in [false, true] {
        let mut child = std::process::Command::new(&this_program);
        child
            .args([name, "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .stdin(std::process::Stdio::null());
        for variable in ["SystemRoot", "windir"] {
            if pointed_elsewhere {
                child.env(variable, fake.path());
            } else {
                child.env_remove(variable);
            }
        }
        let output = child.output().unwrap();
        let (stdout, stderr) = (
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let shown = format!(
            "variables pointed elsewhere: {pointed_elsewhere}, exit: {:?}, outcome here: \
             {here}\n\
             --- standard output of the child ---\n{stdout}\n\
             --- error output of the child ---\n{stderr}",
            output.status
        );
        assert!(output.status.success(), "{shown}");
        // The child ran the probe, not zero tests, and it ended as it does here.
        let expected = format!("{CHILD_RAN}: {here}");
        assert!(
            stdout.lines().any(|line| line.trim() == expected),
            "{shown}"
        );
    }
}

/// Says on the error output, past the capture of the test harness, that the check `what`
/// did not run, with the place of the call: the test harness counts the test as passed.
#[cfg(windows)]
#[track_caller]
fn not_checked(what: &str) {
    use std::io::Write as _;
    let _ = writeln!(
        std::io::stderr(),
        "NOT CHECKED: {} — {what}",
        std::panic::Location::caller()
    );
}

/// A folder below the temporary folder that is removed again when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("easylabs-devices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn linux_system_files_give_memory_processor_and_npu() {
    let root = Scratch::new("linux");
    root.write(
        "proc/meminfo",
        "MemTotal:       16303372 kB\nMemFree:         1234567 kB\nMemAvailable:   12000000 kB\n",
    );
    root.write(
        "proc/cpuinfo",
        "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 8840U\nphysical id\t: 0\ncore id\t\t: 0\n\n\
         processor\t: 1\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 8840U\nphysical id\t: 0\ncore id\t\t: 0\n\n\
         processor\t: 2\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 8840U\nphysical id\t: 0\ncore id\t\t: 1\n",
    );
    root.write(
        "sys/class/accel/accel0/device/uevent",
        "DRIVER=amdxdna\nPCI_CLASS=118000\nPCI_ID=1022:1502\n",
    );
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();

    let memory = findings.memory.unwrap();
    assert_eq!(
        memory.total,
        Memory::ReportedBySystem {
            bytes: 16_303_372 * 1024
        }
    );
    assert_eq!(
        memory.available,
        Memory::ReportedBySystem {
            bytes: 12_000_000 * 1024
        }
    );
    let cpu = findings.cpu.unwrap();
    assert_eq!(cpu.name.as_deref(), Some("AMD Ryzen 7 8840U"));
    assert_eq!(cpu.vendor.as_deref(), Some("AuthenticAMD"));
    assert_eq!(cpu.logical_processors, Some(3));
    assert_eq!(cpu.physical_cores, Some(2));
    assert_eq!(findings.accelerators.len(), 1);
    let npu = &findings.accelerators[0];
    assert_eq!(npu.kind, AcceleratorKind::ComputeAccelerator);
    assert_eq!(npu.name, "accel0 (amdxdna)");
    assert_eq!(npu.vendor_id, Some(0x1022));
    assert_eq!(npu.device_id, Some(0x1502));
    assert_eq!(npu.status, DeviceStatus::Working);
    assert_eq!(npu.found_by, Discovery::LinuxAccelClass);
}

#[test]
fn linux_without_meminfo_is_a_failed_probe_and_without_accel_has_no_npu() {
    let root = Scratch::new("linux-empty");
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    let error = probe
        .run(Instant::now() + Duration::from_secs(5))
        .unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-106");

    root.write("proc/meminfo", "MemTotal: 8000000 kB\n");
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
    assert!(findings.accelerators.is_empty());
    assert_eq!(findings.memory.unwrap().available, Memory::Unknown);
    assert_eq!(findings.cpu, None);
}

#[test]
fn linux_with_a_broken_meminfo_keeps_everything_else() {
    let root = Scratch::new("linux-broken-meminfo");
    root.write(
        "proc/cpuinfo",
        "processor\t: 0\nmodel name\t: Example CPU\nphysical id\t: 0\ncore id\t: 0\n",
    );
    root.write(
        "sys/class/accel/accel0/device/uevent",
        "DRIVER=intel_vpu\nPCI_ID=8086:7D1D\n",
    );
    root.write(
        "sys/bus/pci/devices/a/uevent",
        "DRIVER=amdgpu\nPCI_CLASS=30000\nPCI_ID=1002:747E\nPCI_SLOT_NAME=0000:03:00.0\n",
    );
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    for meminfo in [
        "MemTotal: 99999999999999999999 kB\n",
        "MemTotal: 18014398509481984 kB\n",
        "nothing here\n",
    ] {
        root.write("proc/meminfo", meminfo);
        let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(findings.memory, None, "{meminfo}");
        assert!(findings.undetermined.contains(&SystemPart::MainMemory));
        assert_eq!(findings.cpu.unwrap().name.as_deref(), Some("Example CPU"));
        assert_eq!(findings.accelerators.len(), 1);
        assert_eq!(findings.listed_adapters.len(), 1);
    }
    // One broken field leaves only that field unknown.
    root.write("proc/meminfo", "MemTotal: lots kB\nMemAvailable: 1000 kB\n");
    let memory = probe
        .run(Instant::now() + Duration::from_secs(5))
        .unwrap()
        .memory
        .unwrap();
    assert_eq!(memory.total, Memory::Unknown);
    assert_eq!(
        memory.available,
        Memory::ReportedBySystem { bytes: 1000 * 1024 }
    );
}

/// `/proc/cpuinfo` of a 64-bit ARM processor with four cores: no `model name`, no
/// `vendor_id`, no `physical id` and no `core id`; one block per core and a block about the
/// board at the end.
const ARM64_CPUINFO: &str = "processor\t: 0\nBogoMIPS\t: 108.00\nFeatures\t: fp asimd evtstrm crc32 cpuid\nCPU implementer\t: 0x41\nCPU architecture: 8\nCPU variant\t: 0x0\nCPU part\t: 0xd08\nCPU revision\t: 3\n\n\
processor\t: 1\nBogoMIPS\t: 108.00\nCPU implementer\t: 0x41\nCPU part\t: 0xd08\n\n\
processor\t: 2\nBogoMIPS\t: 108.00\nCPU implementer\t: 0x41\nCPU part\t: 0xd08\n\n\
processor\t: 3\nBogoMIPS\t: 108.00\nCPU implementer\t: 0x41\nCPU part\t: 0xd08\n\n\
Hardware\t: BCM2835\nRevision\t: c03114\nSerial\t\t: 100000001234abcd\nModel\t\t: Example Board 4 Model B\n";

#[test]
fn linux_on_arm_gives_what_the_processor_reports_and_guesses_nothing() {
    for (case, cpuinfo, topology, name, cores) in [
        // Without topology files the cores stay unknown.
        ("plain", ARM64_CPUINFO.to_owned(), Vec::new(), None, None),
        // An older kernel starts with a line about the whole processor, which is no
        // logical processor of its own.
        (
            "old-kernel",
            format!("Processor\t: AArch64 Processor rev 3 (aarch64)\n{ARM64_CPUINFO}"),
            Vec::new(),
            Some("AArch64 Processor rev 3 (aarch64)"),
            None,
        ),
        // The topology of the kernel names the threads of each core: four cores.
        (
            "topology",
            ARM64_CPUINFO.to_owned(),
            vec!["0", "1", "2", "3"],
            None,
            Some(4),
        ),
        // Two threads per core: two cores.
        (
            "smt",
            ARM64_CPUINFO.to_owned(),
            vec!["0-1", "0-1", "2-3", "2-3"],
            None,
            Some(2),
        ),
    ] {
        let root = Scratch::new(&format!("linux-arm-{case}"));
        root.write("proc/meminfo", "MemTotal: 8000000 kB\n");
        root.write("proc/cpuinfo", &cpuinfo);
        for (index, siblings) in topology.iter().enumerate() {
            root.write(
                &format!("sys/devices/system/cpu/cpu{index}/topology/thread_siblings_list"),
                &format!("{siblings}\n"),
            );
        }
        let probe = SystemProbe::linux_files(root.path().to_path_buf());
        let cpu = probe
            .run(Instant::now() + Duration::from_secs(5))
            .unwrap()
            .cpu
            .unwrap();
        assert_eq!(cpu.logical_processors, Some(4), "{case}");
        assert_eq!(cpu.name.as_deref(), name, "{case}");
        // The maker as the processor reports it: the implementer code.
        assert_eq!(cpu.vendor.as_deref(), Some("0x41"), "{case}");
        assert_eq!(cpu.physical_cores, cores, "{case}");
    }
}

#[test]
fn the_newer_topology_file_counts_cores_and_cpuinfo_pairs_come_first() {
    let root = Scratch::new("linux-arm-core-cpus");
    root.write("proc/meminfo", "MemTotal: 8000000 kB\n");
    root.write("proc/cpuinfo", ARM64_CPUINFO);
    for (index, siblings) in ["0,4", "1,5", "2,6", "3,7", "0,4", "1,5", "2,6", "3,7"]
        .iter()
        .enumerate()
    {
        root.write(
            &format!("sys/devices/system/cpu/cpu{index}/topology/core_cpus_list"),
            siblings,
        );
    }
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    let cpu = probe
        .run(Instant::now() + Duration::from_secs(5))
        .unwrap()
        .cpu
        .unwrap();
    assert_eq!(cpu.physical_cores, Some(4));

    // Where /proc/cpuinfo pairs sockets and cores, those pairs count.
    root.write(
        "proc/cpuinfo",
        "processor\t: 0\nphysical id\t: 0\ncore id\t: 0\n\nprocessor\t: 1\nphysical id\t: 0\ncore id\t: 1\n",
    );
    let cpu = probe
        .run(Instant::now() + Duration::from_secs(5))
        .unwrap()
        .cpu
        .unwrap();
    assert_eq!(cpu.physical_cores, Some(2));
    assert_eq!(cpu.logical_processors, Some(2));
}

/// The probes this crate ships, on the machine the tests run on. What they find depends on
/// the machine; what is checked holds on every machine.
#[test]
fn the_probes_of_this_machine_list_each_adapter_once_or_say_that_they_may_not() {
    let inventory = detect(
        default_probes(),
        &DetectOptions {
            probe_timeout: Duration::from_secs(60),
        },
    );
    let graphics = &inventory.graphics;
    for (position, one) in graphics.iter().enumerate() {
        let mut backends: Vec<Backend> = one.routes.iter().map(|route| route.backend).collect();
        backends.sort();
        backends.dedup();
        assert_eq!(backends.len(), one.routes.len(), "{inventory:#?}");
        for other in &graphics[position + 1..] {
            if let (Some(bus), Some(other_bus)) = (&one.pci_bus_id, &other.pci_bus_id) {
                assert_ne!(bus, other_bus, "one adapter listed twice: {inventory:#?}");
            }
            // Alike: the same maker and name, and nothing known about both tells them
            // apart. Two adapters the system lists each on its own are two (see the module
            // `merge`), and so are two with known device ids or slots that differ; how
            // many such adapters this machine has decides nothing here.
            let slot = |device: &easylabs_devices::GraphicsDevice| {
                device
                    .listed_by_system
                    .as_ref()
                    .and_then(|listed| listed.pci_slot.clone())
            };
            let slot_differs =
                |listed: &easylabs_devices::GraphicsDevice,
                 seen: &easylabs_devices::GraphicsDevice| {
                    matches!(
                        (slot(listed), &seen.pci_bus_id),
                        (Some(slot), Some(bus)) if !bus.ends_with(slot.as_str())
                    )
                };
            let alike = one.vendor_id == other.vendor_id
                && one.name == other.name
                && (one.pci_bus_id.is_none() || other.pci_bus_id.is_none())
                && !(one.listed_by_system.is_some() && other.listed_by_system.is_some())
                && !(one.device_id != 0
                    && other.device_id != 0
                    && one.device_id != other.device_id)
                && !slot_differs(one, other)
                && !slot_differs(other, one);
            if alike {
                assert!(
                    one.may_be_same_as.contains(&other.id)
                        && other.may_be_same_as.contains(&one.id),
                    "two devices that may be one do not say so: {inventory:#?}"
                );
            }
        }
    }
    assert!(inventory.cpu.available_threads.unwrap_or(0) >= 1);
}

/// A probe that fails with `error`.
struct FailsWith(ProbeError);

impl Probe for FailsWith {
    fn kind(&self) -> ProbeKind {
        ProbeKind::System
    }
    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        Err(self.0.clone())
    }
}

/// Folders of this computer that no error text may show.
fn private_folders() -> Vec<String> {
    let mut folders: Vec<String> = [
        "USERPROFILE",
        "HOME",
        "TEMP",
        "TMP",
        "LOCALAPPDATA",
        "APPDATA",
    ]
    .iter()
    .filter_map(|name| std::env::var(name).ok())
    .filter(|folder| folder.len() >= 4)
    .collect();
    folders.push(std::env::current_dir().unwrap().display().to_string());
    folders.push(std::env::temp_dir().display().to_string());
    folders
        .into_iter()
        .map(|folder| folder.trim_end_matches(['\\', '/']).to_owned())
        .filter(|folder| folder.len() >= 4)
        .collect()
}

/// Every text of `error`.
fn texts(error: &ProbeError) -> Vec<String> {
    match error {
        ProbeError::Unsupported => Vec::new(),
        ProbeError::Driver { detail }
        | ProbeError::Answer { detail }
        | ProbeError::Thread { detail } => vec![detail.clone()],
        ProbeError::Start { program, detail }
        | ProbeError::File {
            file: program,
            detail,
        } => {
            vec![program.clone(), detail.clone()]
        }
        ProbeError::Exit {
            program,
            status,
            detail,
        } => vec![program.clone(), status.clone(), detail.clone()],
        ProbeError::Deadline { program } => vec![program.clone()],
    }
}

#[test]
fn no_error_of_any_probe_shows_folders_of_this_computer_or_control_characters() {
    let folders = private_folders();
    assert!(!folders.is_empty());
    let dirty = |n: usize| {
        let mut text = String::from("start\x1b[31m\r\n\t");
        for folder in &folders {
            text.push_str(&format!(
                " {folder}\\file{n}.txt and {} ",
                folder.replace('\\', "/")
            ));
            text.push_str(&format!(" {} ", folder.to_uppercase()));
        }
        text.push_str(&"x".repeat(2_000));
        text
    };
    let errors = vec![
        ProbeError::Driver { detail: dirty(0) },
        ProbeError::Start {
            program: dirty(1),
            detail: dirty(2),
        },
        ProbeError::Exit {
            program: dirty(3),
            status: dirty(4),
            detail: dirty(5),
        },
        ProbeError::Answer { detail: dirty(6) },
        ProbeError::File {
            file: dirty(7),
            detail: dirty(8),
        },
        ProbeError::Thread { detail: dirty(9) },
        ProbeError::Deadline { program: dirty(10) },
    ];
    let count = errors.len();
    let probes: Vec<Box<dyn Probe>> = errors
        .into_iter()
        .map(|error| Box::new(FailsWith(error)) as Box<dyn Probe>)
        .collect();
    let inventory = detect(
        probes,
        &DetectOptions {
            probe_timeout: Duration::from_secs(20),
        },
    );
    let mut seen = 0;
    for report in &inventory.probes {
        let ProbeOutcome::Failed { error } = &report.outcome else {
            panic!("expected a failure: {report:?}");
        };
        seen += 1;
        let shown = format!("{error} {}", inventory.to_json().unwrap());
        assert!(!shown.chars().any(|c| c.is_control() && c != '\n'));
        for text in texts(error) {
            assert!(
                !text.chars().any(char::is_control),
                "control character in {text:?}"
            );
            assert!(text.chars().count() <= 300, "too long: {}", text.len());
        }
        let lower = shown.to_lowercase();
        for folder in &folders {
            for spelling in [folder.clone(), folder.replace('\\', "/")] {
                assert!(
                    !lower.contains(&spelling.to_lowercase()),
                    "{spelling} is shown: {shown}"
                );
            }
        }
    }
    assert_eq!(seen, count);
}

#[test]
fn linux_lists_display_controllers_on_pci_with_what_their_driver_reports() {
    let root = Scratch::new("linux-pci");
    root.write("proc/meminfo", "MemTotal: 16303372 kB\n");
    root.write("proc/cpuinfo", "processor\t: 0\n");
    // In a real system the folders are named after the slot; the names here are free,
    // because a folder name with a colon cannot be made on every system the tests run on.
    root.write(
        "sys/bus/pci/devices/a/uevent",
        "DRIVER=amdgpu\nPCI_CLASS=30000\nPCI_ID=1002:747E\nPCI_SUBSYS_ID=1002:0E3B\nPCI_SLOT_NAME=0000:03:00.0\nMODALIAS=pci:v00001002d0000747E\n",
    );
    root.write("sys/bus/pci/devices/a/mem_info_vram_total", "17163091968\n");
    root.write(
        "sys/bus/pci/devices/b/uevent",
        "DRIVER=i915\nPCI_CLASS=30000\nPCI_ID=8086:7D51\nPCI_SLOT_NAME=0000:00:02.0\n",
    );
    // A card without a driver: found, state unknown.
    root.write(
        "sys/bus/pci/devices/c/uevent",
        "PCI_CLASS=30200\nPCI_ID=10DE:2786\nPCI_SLOT_NAME=0000:01:00.0\n",
    );
    // Not a display controller: a USB controller and an NPU.
    root.write(
        "sys/bus/pci/devices/d/uevent",
        "DRIVER=xhci_hcd\nPCI_CLASS=C0330\nPCI_ID=8086:7EC0\nPCI_SLOT_NAME=0000:00:14.0\n",
    );
    root.write(
        "sys/bus/pci/devices/e/uevent",
        "DRIVER=amdxdna\nPCI_CLASS=118000\nPCI_ID=1022:1502\nPCI_SLOT_NAME=0000:c5:00.1\n",
    );
    // Broken files: garbage, control characters, a memory that is no number.
    root.write(
        "sys/bus/pci/devices/f/uevent",
        "DRIVER=\u{1b}[31mx\u{7}\nPCI_CLASS=30000\nPCI_ID=zz:\nPCI_SLOT_NAME=nowhere\n",
    );
    root.write("sys/bus/pci/devices/f/mem_info_vram_total", "lots\n");
    root.write("sys/bus/pci/devices/g/uevent", "\u{0}\u{1}garbage");
    root.write("sys/class/accel/.keep", "");
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
    let listed = &findings.listed_adapters;
    assert_eq!(listed.len(), 4, "{listed:#?}");
    let amd = &listed[0];
    assert_eq!((amd.vendor_id, amd.device_id), (0x1002, 0x747E));
    assert_eq!(amd.pci_bus_id.as_deref(), Some("0000:03:00.0"));
    assert_eq!(
        amd.dedicated_memory,
        Memory::ReportedByDriver {
            bytes: 17_163_091_968
        }
    );
    assert_eq!(amd.status, DeviceStatus::Working);
    assert_eq!(amd.found_by, Discovery::LinuxPciDisplayClass);
    assert_eq!(listed[1].dedicated_memory, Memory::Unknown);
    assert_eq!(listed[2].status, DeviceStatus::Unknown);
    assert_eq!(listed[2].vendor_id, 0x10DE);
    let broken = &listed[3];
    assert_eq!((broken.vendor_id, broken.device_id), (0, 0));
    assert_eq!(broken.pci_bus_id, None);
    assert_eq!(broken.dedicated_memory, Memory::Unknown);
    assert!(!broken.name.chars().any(char::is_control), "{broken:?}");
    assert!(findings.undetermined.is_empty(), "{findings:#?}");
}

#[test]
fn linux_without_the_folders_to_look_in_says_that_it_could_not_look() {
    let root = Scratch::new("linux-bare");
    root.write("proc/meminfo", "MemTotal: 8000000 kB\n");
    let probe = SystemProbe::linux_files(root.path().to_path_buf());
    let findings = probe.run(Instant::now() + Duration::from_secs(5)).unwrap();
    assert_eq!(
        findings.undetermined,
        vec![
            SystemPart::Processor,
            SystemPart::Accelerators,
            SystemPart::GraphicsListing
        ]
    );
    assert!(findings.accelerators.is_empty());
    assert!(findings.listed_adapters.is_empty());
}

/// A probe for systems without one: it says so instead of finding nothing.
#[test]
fn a_system_without_a_system_probe_reports_that_it_could_not_look() {
    let probe = SystemProbe::for_this_system().expect("every system has a system probe");
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
        return;
    }
    let inventory = detect(
        vec![Box::new(probe)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(10),
        },
    );
    match &inventory.probes[0].outcome {
        ProbeOutcome::Failed { error } => assert_eq!(error.code(), "EL-DEVICES-101"),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_probe_for_no_system_says_it_does_not_work_here() {
    let probe = SystemProbe::unsupported();
    let error = probe
        .run(Instant::now() + Duration::from_secs(5))
        .unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-101");
}

/// What a system probe answers and what one interface sees of the same card become one
/// device, whichever probe answers first.
#[test]
fn a_card_from_the_system_and_from_an_interface_is_one_device_in_a_detection() {
    let system = Answers(
        ProbeKind::System,
        Findings {
            listed_adapters: vec![listing(
                "NVIDIA GeForce RTX 4070",
                NVIDIA,
                0x2786,
                Some("01:00.0"),
                Memory::ReportedByDriver { bytes: 12 * GIB },
                DeviceStatus::Working,
            )],
            ..Findings::default()
        },
    );
    let vulkan = Answers(
        ProbeKind::Graphics {
            backend: Backend::Vulkan,
        },
        Findings {
            adapters: vec![nvidia(Backend::Vulkan, Some("0000:01:00.0"))],
            ..Findings::default()
        },
    );
    let inventory = detect(
        vec![Box::new(vulkan), Box::new(system)],
        &DetectOptions {
            probe_timeout: Duration::from_secs(10),
        },
    );
    assert_eq!(inventory.graphics.len(), 1, "{inventory:#?}");
    assert_eq!(
        inventory.graphics[0].memory,
        Memory::ReportedByDriver { bytes: 12 * GIB }
    );
    assert_eq!(
        inventory.probes[1].outcome,
        ProbeOutcome::Completed { found: 1 }
    );
}
