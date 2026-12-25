//! Probes and the detection that runs them.
//!
//! A [`Probe`] looks at one part of the computer and reports [`Findings`]. [`detect`] runs
//! every probe on a thread of its own and waits for each no longer than the time limit of
//! the caller. A probe that fails, panics or does not answer in time becomes a
//! [`ProbeReport`] in the inventory; the other probes go on and the detection itself never
//! fails.
//!
//! A probe that is still running at the limit is abandoned, not stopped: a thread cannot
//! be stopped from outside. Probes that start a helper program stop it themselves at the
//! deadline they are given, together with everything the helper started; that deadline
//! lies a little before the time limit (a quarter of it, at most one second). The
//! detection does not rely on that margin: it returns only once every helper its probes
//! started is confirmed gone (see the module `watch`).
//!
//! A driver that crashes ends the process it was loaded into, and no probe in that process
//! can catch it. A program that must not end with a driver takes the probes of
//! [`crate::probes::isolated_probes`], which load the drivers into processes of their own.

use crate::model::{
    Accelerator, AcceleratorKind, Backend, Capabilities, Cpu, DeviceStatus, Discovery,
    GraphicsKind, Inventory, Memory, ProbeKind, ProbeOutcome, ProbeReport, SystemMemory,
    SystemPart,
};
use crate::watch::Ledger;
use crate::{ProbeError, merge};
use easylabs_components::{Arch, Os};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A look at one part of the computer.
///
/// Implementations must be cheap to move to another thread. [`Probe::run`] should return
/// by `deadline` where it can; [`detect`] abandons it otherwise. [`detect`] passes a
/// deadline that lies a little before its own time limit.
pub trait Probe: Send + 'static {
    /// What the probe looks at.
    fn kind(&self) -> ProbeKind;

    /// Looks and reports what it found.
    ///
    /// # Errors
    ///
    /// Any [`ProbeError`]; it is recorded in the inventory as [`ProbeError::cleaned`] gives
    /// it, so that the inventory holds no folder of this computer.
    fn run(&self, deadline: Instant) -> Result<Findings, ProbeError>;
}

/// What one probe found. Every part is optional: a probe fills what it can see.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Findings {
    /// Details of the processor.
    pub cpu: Option<Cpu>,
    /// The main memory.
    pub memory: Option<SystemMemory>,
    /// Graphics adapters, each as seen through one interface.
    pub adapters: Vec<AdapterSighting>,
    /// Compute accelerators.
    pub accelerators: Vec<AcceleratorSighting>,
    /// Graphics adapters as the operating system lists them among its devices.
    pub listed_adapters: Vec<ListedAdapter>,
    /// The parts the probe was meant to look at and could not: what it would have found
    /// there is unknown, not absent.
    pub undetermined: Vec<SystemPart>,
}

impl Findings {
    /// How many devices the findings name.
    pub fn device_count(&self) -> usize {
        self.adapters.len() + self.accelerators.len() + self.listed_adapters.len()
    }
}

/// A graphics adapter as the operating system lists it among its devices, apart from any
/// graphics interface. Only adapters on PCI are listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedAdapter {
    /// The name the system gives it.
    pub name: String,
    /// The PCI vendor id, 0 if the system did not give it.
    pub vendor_id: u32,
    /// The PCI device id, 0 if the system did not give it.
    pub device_id: u32,
    /// The PCI slot: `domain:bus:device.function`, or `bus:device.function` where the
    /// system does not give the domain (Windows); then it is compared without one.
    pub pci_bus_id: Option<String>,
    /// The memory the driver reports to the system as the adapter's own; see
    /// [`crate::SystemListing::dedicated_memory`].
    pub dedicated_memory: Memory,
    /// The state the system reports.
    pub status: DeviceStatus,
    /// How it was listed.
    pub found_by: Discovery,
}

/// A graphics adapter as seen through one interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterSighting {
    /// The interface.
    pub backend: Backend,
    /// The name the driver reports.
    pub name: String,
    /// The PCI or Vulkan vendor id.
    pub vendor_id: u32,
    /// The device id.
    pub device_id: u32,
    /// The kind the driver reports.
    pub kind: GraphicsKind,
    /// The PCI bus address, if the interface reports one.
    pub pci_bus_id: Option<String>,
    /// The driver name.
    pub driver: String,
    /// The driver details.
    pub driver_info: String,
    /// What the adapter offers through this interface.
    pub capabilities: Capabilities,
    /// The memory of the adapter, if the interface reports it.
    pub memory: Memory,
}

/// A compute accelerator as the operating system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceleratorSighting {
    /// The kind.
    pub kind: AcceleratorKind,
    /// The name the operating system reports.
    pub name: String,
    /// The PCI vendor id, if the device sits on PCI.
    pub vendor_id: Option<u32>,
    /// The PCI device id, if the device sits on PCI.
    pub device_id: Option<u32>,
    /// The state the operating system reports.
    pub status: DeviceStatus,
    /// How it was found.
    pub found_by: Discovery,
}

impl AcceleratorSighting {
    /// The accelerator with the id `id`.
    pub(crate) fn into_accelerator(self, id: String) -> Accelerator {
        Accelerator {
            id,
            kind: self.kind,
            name: self.name,
            vendor: self
                .vendor_id
                .map_or(crate::model::Vendor::Other, crate::model::Vendor::from_id),
            vendor_id: self.vendor_id,
            device_id: self.device_id,
            status: self.status,
            found_by: self.found_by,
        }
    }
}

/// How the caller bounds a detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectOptions {
    /// How long the detection waits for the probes, all together, counted from the start.
    /// There is no built-in value: the caller decides how long a start may take. The
    /// probes are asked to be done a quarter of it earlier, but at most one second.
    pub probe_timeout: Duration,
}

/// How long a detection waits past its time limit, at most, for a helper program that a
/// probe started and stopped to be confirmed gone. Ending a stopped program takes the
/// system milliseconds; this bound only keeps a program the system cannot end from
/// holding the detection forever.
const HELPER_GRACE: Duration = Duration::from_secs(10);

/// Runs every probe at once and collects what they found into an [`Inventory`].
///
/// Never fails. It waits for the probes up to `options.probe_timeout`, and past it only
/// for probes that started a helper program: their helper was stopped at the deadline of
/// the probe, and the detection returns only once it is confirmed gone (the process and
/// both of its output pipes have ended) and the probe has answered, so that no helper of
/// this detection runs when it returns. That takes milliseconds; at most it waits ten
/// seconds more. Once it has returned, no probe of it can start a helper any more.
pub fn detect(probes: Vec<Box<dyn Probe>>, options: &DetectOptions) -> Inventory {
    look(probes, options, &|| false).0
}

/// [`detect`] for a caller who may give up: `given_up` is asked about twenty times a second
/// until every probe has answered. Once it says yes, every helper program is stopped, and
/// the result is `None`: what was found until then is not what the computer holds.
pub fn detect_until(
    probes: Vec<Box<dyn Probe>>,
    options: &DetectOptions,
    given_up: &dyn Fn() -> bool,
) -> Option<Inventory> {
    let (inventory, given_up) = look(probes, options, given_up);
    (!given_up).then_some(inventory)
}

/// What the probes found, and whether the caller gave up before all of them had answered.
fn look(
    probes: Vec<Box<dyn Probe>>,
    options: &DetectOptions,
    given_up: &dyn Fn() -> bool,
) -> (Inventory, bool) {
    let started = Instant::now();
    let (probe_deadline, deadline) = deadlines(started, options.probe_timeout);
    let kinds: Vec<ProbeKind> = probes.iter().map(|probe| probe.kind()).collect();
    let mut results: Vec<Option<(ProbeOutcome, Duration, Findings)>> = vec![None; kinds.len()];

    let ledger = Ledger::new(kinds.len());
    for (index, probe) in probes.into_iter().enumerate() {
        let shared = Arc::clone(&ledger);
        let spawned = std::thread::Builder::new()
            .name(format!("easylabs-probe-{index}"))
            .spawn(move || {
                let begun = Instant::now();
                // A panic in a driver binding must not take the program down; it becomes
                // the outcome of this probe.
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    shared.run_as(index, || probe.run(probe_deadline))
                }))
                .ok();
                shared.answer(index, (found, begun.elapsed()));
            });
        if let Err(error) = spawned {
            let error = ProbeError::Thread {
                detail: error.to_string(),
            };
            ledger.answer(index, (Some(Err(error)), Duration::ZERO));
        }
    }

    let grace = later_by(deadline, HELPER_GRACE);
    let (answers, given_up) = ledger.collect(deadline, grace, given_up);
    for (index, answer) in answers.into_iter().enumerate() {
        let Some((found, took)) = answer else {
            continue;
        };
        let entry = match found {
            Some(Ok(findings)) => {
                let findings = crate::plausible::findings(findings);
                (
                    ProbeOutcome::Completed {
                        found: u32::try_from(findings.device_count()).unwrap_or(u32::MAX),
                    },
                    took,
                    findings,
                )
            }
            Some(Err(error)) => (
                ProbeOutcome::Failed {
                    error: error.cleaned(),
                },
                took,
                Findings::default(),
            ),
            None => (ProbeOutcome::Panicked, took, Findings::default()),
        };
        if let Some(slot) = results.get_mut(index) {
            *slot = Some(entry);
        }
    }

    let limit_ms = millis(options.probe_timeout);
    let mut reports = Vec::with_capacity(kinds.len());
    let mut all_findings = Vec::with_capacity(kinds.len());
    for (kind, result) in kinds.into_iter().zip(results) {
        let (outcome, took, findings) = result.unwrap_or_else(|| {
            (
                ProbeOutcome::TimedOut { limit_ms },
                options.probe_timeout,
                Findings::default(),
            )
        });
        reports.push(ProbeReport {
            probe: kind,
            outcome,
            elapsed_ms: millis(took),
        });
        all_findings.push((kind, findings));
    }
    let inventory = merge::assemble(Os::current(), Arch::current(), all_findings, reports);
    (inventory, given_up)
}

/// For a detection that started at `started` with the time limit `limit`: the instant the
/// probes are asked to be done by, and the instant the detection stops waiting for them.
/// The first lies [`head_start`] before the second, so that a probe that stops a helper
/// program at its deadline is still heard.
pub(crate) fn deadlines(started: Instant, limit: Duration) -> (Instant, Instant) {
    (
        later_by(started, limit - head_start(limit)),
        later_by(started, limit),
    )
}

/// How much earlier than the time limit `limit` the probes are asked to be done.
pub(crate) fn head_start(limit: Duration) -> Duration {
    (limit / 4).min(Duration::from_secs(1))
}

/// `start` plus `wait`. Where the sum is beyond what the clock can hold, `wait` is halved
/// until it fits: a time limit that large means no limit in practice.
pub(crate) fn later_by(start: Instant, wait: Duration) -> Instant {
    let mut step = wait;
    loop {
        // Halving ends at zero at the latest, and `start` plus zero always exists.
        if let Some(later) = start.checked_add(step) {
            return later;
        }
        step /= 2;
    }
}

/// `duration` in whole milliseconds, saturating.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
