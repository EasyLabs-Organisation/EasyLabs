//! What Linux reports in its system files.
//!
//! - `/proc/meminfo`: `MemTotal` and `MemAvailable`.
//! - `/proc/cpuinfo`: name, maker, logical processors, and physical cores as the distinct
//!   pairs of `physical id` and `core id`. ARM processors report no `model name`, no
//!   `vendor_id` and no core ids: the maker is then the `CPU implementer` code as
//!   reported, the name is the line about the whole processor where an older kernel
//!   writes one, and nothing is looked up from part numbers.
//! - `/sys/devices/system/cpu/cpu*/topology`: the physical cores as the distinct sets of
//!   threads that share a core (`core_cpus_list`, or `thread_siblings_list` of older
//!   kernels), where `/proc/cpuinfo` pairs no cores.
//! - `/sys/class/accel/*/device/uevent`: compute accelerators of the kernel class `accel`,
//!   where the NPU drivers of Intel (`intel_vpu`) and AMD (`amdxdna`) register. The device
//!   is found by its class, never by its name.
//! - `/sys/bus/pci/devices/*/uevent`: the PCI devices of the base class 3 (display
//!   controller), with or without a driver: the graphics adapters as the system lists
//!   them. Linux keeps no product names; the name is that of the driver. The memory is
//!   `mem_info_vram_total` where the driver writes it (`amdgpu` does); other drivers
//!   report none, and it stays unknown.
//!
//! A file or folder that is missing or cannot be read means the part could not be looked
//! at ([`Findings::undetermined`]), not that it holds nothing; the other parts still
//! count. So does a folder with more entries than are read, and one with more devices of
//! a kind than any computer has: none of its devices is kept. Every folder and every list
//! of devices is read by the one bounded reader ([`read_list`]).
//!
//! The order of the lines of a file and of the entries of a folder decides nothing: a line
//! given twice with one value is one line, and a key given twice with different values is
//! unknown.
//!
//! The files are read below a root folder, so that tests can hand in a folder of their own.

use crate::error::clean_name;
use crate::model::{
    AcceleratorKind, Cpu, DeviceStatus, Discovery, Memory, SystemMemory, SystemPart,
};
use crate::{AcceleratorSighting, Findings, ListedAdapter, ProbeError};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::path::Path;

/// The most bytes read from one system file.
const MAX_FILE: u64 = 4 << 20;
/// The most entries looked at in one folder of devices. A computer has a few hundred PCI
/// devices at most.
pub(crate) const MAX_ENTRIES: usize = 4096;
// The most devices of one kind read: a folder that holds more is not trusted, and its part
// is unknown. Every list goes through the one bounded reader.
use crate::plausible::{Listed, MAX_LISTED, agreed, read_list};

/// Reads memory, processor, accelerators and the listed graphics adapters below `root`.
///
/// Each part stands on its own: a file that is missing or cannot be read leaves its part
/// unknown ([`Findings::undetermined`]) and the other parts still count.
///
/// # Errors
///
/// The error of `/proc/meminfo` if no part at all could be looked at: then the probe has
/// found nothing it can stand by.
pub(crate) fn read(root: &Path) -> Result<Findings, ProbeError> {
    let memory = read_file(root, "proc/meminfo").and_then(|text| parse_meminfo(&text));
    // A missing cpuinfo leaves the processor details unknown; it does not fail the probe.
    let cpu = read_file(root, "proc/cpuinfo").ok().map(|text| {
        let mut cpu = parse_cpuinfo(&text);
        if cpu.physical_cores.is_none() {
            cpu.physical_cores = topology_cores(root);
        }
        cpu
    });
    let mut undetermined = Vec::new();
    if memory.is_err() {
        undetermined.push(SystemPart::MainMemory);
    }
    if cpu.is_none() {
        undetermined.push(SystemPart::Processor);
    }
    let accelerators = accelerators(root).entries(SystemPart::Accelerators, &mut undetermined);
    let listed_adapters =
        display_controllers(root).entries(SystemPart::GraphicsListing, &mut undetermined);
    let memory = match memory {
        Ok(memory) => Some(memory),
        Err(error) if undetermined.len() == 4 => return Err(error),
        Err(_) => None,
    };
    Ok(Findings {
        cpu,
        memory,
        adapters: Vec::new(),
        accelerators,
        listed_adapters,
        undetermined,
    })
}

/// The text of the system file `relative` below `root`. Bytes that are not UTF-8 are
/// replaced: the files are not trusted to be text.
fn read_file(root: &Path, relative: &str) -> Result<String, ProbeError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(root.join(relative))
        .and_then(|file| file.take(MAX_FILE).read_to_end(&mut bytes))
        .map_err(|error| ProbeError::File {
            file: format!("/{relative}"),
            detail: error.to_string(),
        })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The names of the entries of the folder `relative` below `root`, sorted, read by the one
/// bounded reader: unknown where the folder cannot be read, overfull past
/// [`MAX_ENTRIES`] entries, in part where an entry could not be read.
fn entries(root: &Path, relative: &str) -> Listed<String> {
    let Ok(folder) = std::fs::read_dir(root.join(relative)) else {
        return Listed::Unknown;
    };
    let named =
        folder.map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()));
    match read_list(named, MAX_ENTRIES) {
        Listed::Whole(mut names) => {
            names.sort();
            Listed::Whole(names)
        }
        Listed::Part(mut names) => {
            names.sort();
            Listed::Part(names)
        }
        other => other,
    }
}

/// The values of `key` in the text of a `uevent` file, each read by `read`: the one value
/// every line of the key gives, `None` where there is no such line or two lines give
/// different values (also one that `read` cannot read), so that the order of the lines
/// decides nothing.
fn uevent_read<T: PartialEq>(
    uevent: &str,
    key: &str,
    read: impl Fn(&str) -> Option<T>,
) -> Option<T> {
    agreed(
        uevent
            .lines()
            .filter_map(|line| {
                line.strip_prefix(key)
                    .and_then(|rest| rest.strip_prefix('='))
                    .map(str::trim)
            })
            .map(read),
    )
    .flatten()
}

/// The PCI vendor and device id from the `PCI_ID` value of a `uevent` file.
fn uevent_ids(uevent: &str) -> Option<(u32, u32)> {
    uevent_read(uevent, "PCI_ID", |ids| {
        let (vendor, device) = ids.split_once(':')?;
        Some((
            u32::from_str_radix(vendor.trim(), 16).ok()?,
            u32::from_str_radix(device.trim(), 16).ok()?,
        ))
    })
}

/// The driver from the `DRIVER` value of a `uevent` file, cleaned, if there is one.
fn uevent_driver(uevent: &str) -> Option<String> {
    uevent_read(uevent, "DRIVER", |driver| {
        Some(clean_name(driver)).filter(|driver| !driver.is_empty())
    })
}

/// The graphics adapters among the PCI devices below `root/sys/bus/pci/devices`, in the
/// order of their folders. More than [`MAX_LISTED`] are none: the list is overfull.
fn display_controllers(root: &Path) -> Listed<ListedAdapter> {
    entries(root, "sys/bus/pci/devices").and_then(|names| {
        let adapters = names.into_iter().filter_map(|name| {
            let folder = format!("sys/bus/pci/devices/{name}");
            // A device that is gone since the folder was listed is gone.
            let uevent = read_file(root, &format!("{folder}/uevent")).ok()?;
            parse_display_controller(&name, &uevent, || {
                read_file(root, &format!("{folder}/mem_info_vram_total")).ok()
            })
            .map(Ok::<ListedAdapter, Infallible>)
        });
        read_list(adapters, MAX_LISTED)
    })
}

/// The graphics adapter in the PCI device folder `name` with the `uevent` text `uevent`,
/// if the device is a display controller; `vram` reads the memory file of its driver.
pub(crate) fn parse_display_controller(
    name: &str,
    uevent: &str,
    vram: impl FnOnce() -> Option<String>,
) -> Option<ListedAdapter> {
    let class = uevent_read(uevent, "PCI_CLASS", |class| {
        u32::from_str_radix(class, 16).ok()
    })?;
    if class >> 16 != 0x03 {
        return None;
    }
    let (vendor_id, device_id) = uevent_ids(uevent).unwrap_or((0, 0));
    let slot = |text: &str| {
        crate::merge::bus_address(text)
            .filter(|bus| crate::merge::is_canonical(bus) && text.matches(':').count() == 2)
    };
    // The slot the file names, or else the name of the folder, which the kernel gives
    // after the slot. A slot the file names twice differently is none the file names.
    let pci_bus_id = uevent_read(uevent, "PCI_SLOT_NAME", slot).or_else(|| slot(name));
    let driver = uevent_driver(uevent);
    let dedicated_memory = vram()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .filter(|bytes| *bytes > 0)
        .map_or(Memory::Unknown, |bytes| Memory::ReportedByDriver { bytes });
    Some(ListedAdapter {
        name: driver.clone().unwrap_or_default(),
        vendor_id,
        device_id,
        pci_bus_id,
        dedicated_memory,
        // Bound to a driver is the most the folder says about the state.
        status: if driver.is_some() {
            DeviceStatus::Working
        } else {
            DeviceStatus::Unknown
        },
        found_by: Discovery::LinuxPciDisplayClass,
    })
}

/// Total and available memory from the text of `/proc/meminfo`. A field that is missing,
/// is not a number of KiB, or is written twice with different values is unknown; the other
/// field still counts.
///
/// # Errors
///
/// [`ProbeError::Answer`] if neither field could be read.
pub(crate) fn parse_meminfo(text: &str) -> Result<SystemMemory, ProbeError> {
    let field = |name: &str| -> Option<u64> {
        let mut values = text.lines().filter_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            Some(
                rest.trim()
                    .strip_suffix("kB")
                    .and_then(|kib| kib.trim().parse::<u64>().ok())
                    .and_then(|kib| kib.checked_mul(1024)),
            )
        });
        let first = values.next()??;
        values.all(|other| other == Some(first)).then_some(first)
    };
    let (total, available) = (field("MemTotal"), field("MemAvailable"));
    if total.is_none() && available.is_none() {
        return Err(ProbeError::Answer {
            detail: "/proc/meminfo has neither MemTotal nor MemAvailable".to_owned(),
        });
    }
    let memory = |bytes: Option<u64>| {
        bytes.map_or(Memory::Unknown, |bytes| Memory::ReportedBySystem { bytes })
    };
    Ok(SystemMemory {
        total: memory(total),
        available: memory(available),
    })
}

/// Processor details from the text of `/proc/cpuinfo`.
///
/// Each logical processor is a block of lines that ends with an empty line. The logical
/// processors are the distinct numbers of the `processor` lines: a block written twice is
/// one processor. The physical cores are the distinct pairs of `physical id` and `core id`,
/// paired within the block in whatever order they come; they are unknown unless every
/// processor names its core with numbers, for a count over part of them would be wrong.
/// A name or maker is the one all blocks that give one agree on, and unknown where they
/// disagree: then the order of the blocks would decide. A line written twice in a block is
/// one line; written twice with different values, it holds no number, and a block whose
/// `processor` line holds no number leaves both counts unknown. Two blocks of one
/// processor that place it on different cores leave the cores unknown.
pub(crate) fn parse_cpuinfo(text: &str) -> Cpu {
    /// A physical core: the `physical id` of its socket (if a block gives one) and its
    /// `core id`.
    type Core = (Option<u32>, u32);
    let mut said: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    // Each logical processor with the cores its blocks place it on (`None` for a block
    // that names no core with numbers).
    let mut placed: BTreeMap<u32, BTreeSet<Option<Core>>> = BTreeMap::new();
    let mut every_processor_numbered = true;
    let mut block = Block::default();
    for line in text.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            let ended = std::mem::take(&mut block);
            match ended.processor {
                None => {}
                Some(None) => every_processor_numbered = false,
                Some(Some(number)) => {
                    let core = match ended.core {
                        Some(Some(core)) if ended.socket != Some(None) => {
                            Some((ended.socket.flatten(), core))
                        }
                        _ => None,
                    };
                    placed.entry(number).or_default().insert(core);
                }
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            // A logical processor is numbered; an older ARM kernel also writes a line
            // `Processor : <name>` about the whole processor, which is none.
            "processor" => block.processor = once_more(block.processor, value),
            "model name" | "Processor" | "vendor_id" | "CPU implementer" => {
                let value = clean_name(value);
                if !value.is_empty() {
                    said.entry(key).or_default().insert(value);
                }
            }
            "physical id" => block.socket = once_more(block.socket, value),
            "core id" => block.core = once_more(block.core, value),
            _ => {}
        }
    }
    let one_said = |key: &str| match said.get(key) {
        Some(values) if values.len() == 1 => values.first().cloned(),
        _ => None,
    };
    let given = |key: &str| said.get(key).is_some_and(|values| !values.is_empty());
    // Every processor on exactly one core, named with numbers; else a count over the
    // cores would be wrong.
    let every_core_named = placed
        .values()
        .all(|cores| cores.len() == 1 && cores.iter().all(Option::is_some));
    let cores: BTreeSet<Core> = placed.values().flatten().flatten().copied().collect();
    Cpu {
        name: if given("model name") {
            one_said("model name")
        } else {
            one_said("Processor")
        },
        vendor: if given("vendor_id") {
            one_said("vendor_id")
        } else {
            one_said("CPU implementer")
        },
        physical_cores: u32::try_from(cores.len())
            .ok()
            .filter(|count| *count > 0 && every_core_named && every_processor_numbered),
        logical_processors: u32::try_from(placed.len())
            .ok()
            .filter(|count| *count > 0 && every_processor_numbered),
        ..Cpu::default()
    }
}

/// What one block of `/proc/cpuinfo` says: the number of the processor, and its socket and
/// core, each `Some(None)` where the line is there and holds no number.
#[derive(Default)]
struct Block {
    processor: Option<Option<u32>>,
    socket: Option<Option<u32>>,
    core: Option<Option<u32>>,
}

/// A number line of a block after one more line `value`: the number where every such line
/// of the block gives it, `Some(None)` where one holds no number or two differ.
fn once_more(seen: Option<Option<u32>>, value: &str) -> Option<Option<u32>> {
    let number = value.parse::<u32>().ok();
    match seen {
        None => Some(number),
        Some(earlier) if earlier == number => Some(earlier),
        Some(_) => Some(None),
    }
}

/// The physical cores as the distinct sets of threads sharing a core that the kernel lists
/// below `root/sys/devices/system/cpu`, or `None` where it lists none or the folder was not
/// read whole ([`MAX_ENTRIES`]): a count from part of the folder would be too low.
fn topology_cores(root: &Path) -> Option<u32> {
    let Listed::Whole(names) = entries(root, "sys/devices/system/cpu") else {
        return None;
    };
    let mut cores = BTreeSet::new();
    for name in names {
        let numbered = name
            .strip_prefix("cpu")
            .is_some_and(|number| number.parse::<u32>().is_ok());
        if !numbered {
            continue;
        }
        // The newer and the older name of the file say the same; where both are there and
        // differ, the threads of this processor, and so the count, are unknown.
        let given: Vec<String> = ["core_cpus_list", "thread_siblings_list"]
            .iter()
            .filter_map(|file| {
                read_file(
                    root,
                    &format!("sys/devices/system/cpu/{name}/topology/{file}"),
                )
                .ok()
            })
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect();
        if given.is_empty() {
            continue;
        }
        cores.insert(agreed(given)?);
    }
    u32::try_from(cores.len()).ok().filter(|count| *count > 0)
}

/// The compute accelerators below `root/sys/class/accel`, in the order of their names. The
/// kernel names them `accel` and a number; other entries are not accelerators. More than
/// [`MAX_LISTED`] are none: the list is overfull.
fn accelerators(root: &Path) -> Listed<AcceleratorSighting> {
    entries(root, "sys/class/accel").and_then(|names| {
        let found = names
            .into_iter()
            .filter(|name| {
                name.strip_prefix("accel").is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                })
            })
            .map(|name| {
                let uevent = read_file(root, &format!("sys/class/accel/{name}/device/uevent"))
                    .unwrap_or_default();
                Ok::<AcceleratorSighting, Infallible>(parse_accel(&name, &uevent))
            });
        read_list(found, MAX_LISTED)
    })
}

/// The accelerator `name` (such as `accel0`) from the text of its device `uevent` file.
pub(crate) fn parse_accel(name: &str, uevent: &str) -> AcceleratorSighting {
    let driver = uevent_driver(uevent);
    let ids = uevent_ids(uevent);
    let name = clean_name(name);
    AcceleratorSighting {
        kind: AcceleratorKind::ComputeAccelerator,
        name: match &driver {
            Some(driver) => clean_name(&format!("{name} ({driver})")),
            None => name,
        },
        vendor_id: ids.map(|(vendor, _)| vendor),
        device_id: ids.map(|(_, device)| device),
        // Bound to a driver is the most the class says about the state.
        status: if driver.is_some() {
            DeviceStatus::Working
        } else {
            DeviceStatus::Unknown
        },
        found_by: Discovery::LinuxAccelClass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cores_are_counted_whatever_the_order_of_the_fields() {
        // Two sockets with two cores each; in the second block the core id comes before
        // the physical id.
        let text = "processor\t: 0\nphysical id\t: 0\ncore id\t: 0\n\n\
                    processor\t: 1\ncore id\t: 0\nphysical id\t: 1\n\n\
                    processor\t: 2\nphysical id\t: 0\ncore id\t: 1\n\n\
                    processor\t: 3\nphysical id\t: 1\ncore id\t: 1\n";
        let cpu = parse_cpuinfo(text);
        assert_eq!(cpu.logical_processors, Some(4));
        assert_eq!(cpu.physical_cores, Some(4));
    }

    #[test]
    fn names_from_system_files_lose_control_characters_and_are_cut() {
        let long = "N".repeat(5_000);
        let text = format!(
            "processor\t: 0\nmodel name\t: Example\u{1b}[2J CPU\u{7}\nvendor_id\t: {long}\n"
        );
        let cpu = parse_cpuinfo(&text);
        assert_eq!(cpu.name.as_deref(), Some("Example [2J CPU"));
        assert!(cpu.vendor.unwrap().chars().count() <= 200);
        let npu = parse_accel(
            "accel0",
            "DRIVER=intel\u{1b}]0;x\u{7}_vpu\nPCI_ID=8086:7D1D\n",
        );
        assert!(!npu.name.chars().any(char::is_control), "{:?}", npu.name);
    }

    #[test]
    fn an_empty_driver_is_no_driver() {
        let npu = parse_accel("accel0", "DRIVER=\nPCI_ID=8086:7D1D\n");
        assert_eq!(npu.name, "accel0");
        assert_eq!(npu.status, DeviceStatus::Unknown);
        assert_eq!(npu.vendor_id, Some(0x8086));
    }
}
