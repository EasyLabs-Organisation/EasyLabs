//! What Windows reports through its CIM service (WMI), asked through Windows PowerShell.
//!
//! The standard library has no call for the size of the main memory, and asking Windows
//! directly needs `unsafe`, which this crate does not use. Windows PowerShell ships with
//! every Windows since Windows 7 and can ask the CIM service without `unsafe` on this
//! side. One fixed script asks for four things:
//!
//! - `Win32_OperatingSystem`: total and free main memory, in KiB.
//! - `Win32_Processor`: name, maker, cores and logical processors of each socket.
//! - `Win32_PnPEntity` of the device class `ComputeAccelerator`,
//!   `{f01a9d53-3ff6-48d2-9f97-c8a7004be10c}`: the class in which Windows lists NPUs.
//!   The device is found by its class, never by its name.
//! - `Win32_PnPEntity` of the device class `Display`,
//!   `{4d36e968-e325-11ce-bfc1-08002be10318}`, on PCI: the graphics adapters as Windows
//!   lists them, also those whose driver offers no graphics interface. With each its slot
//!   and the memory its driver reports as dedicated ([`SCRIPT`]).
//!
//! The answer is one line of JSON.
//!
//! The program is the Windows PowerShell in the Windows folder as the kernel names it
//! ([`folder`]), never one found through the environment, and it gets an environment of
//! its own ([`environment`]).

use crate::error::clean_name;
use crate::model::{
    AcceleratorKind, Cpu, DeviceStatus, Discovery, Memory, SystemMemory, SystemPart,
};
use crate::{AcceleratorSighting, Findings, ListedAdapter, ProbeError};
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The start of [`SCRIPT`], as a literal for `concat!`.
macro_rules! prelude {
    () => {
        "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; \
         $ErrorActionPreference='Stop'; $failed = @(); "
    };
}

/// The start of [`SCRIPT`]. Windows PowerShell writes to a pipe in the code page of the
/// console, often an OEM code page such as 850 that cannot hold every name; the answer is
/// switched to UTF-8 without a byte order mark first. An error stops a query, not the
/// script: each query catches its own and names itself in `$failed`.
/// Only a test on Windows runs it on its own.
#[cfg(all(test, windows))]
pub(crate) const PRELUDE: &str = prelude!();

/// The arguments that run [`SCRIPT`] in Windows PowerShell. The execution policy is left as
/// it is: it does not apply to `-Command`, and overriding it can be refused by policy.
pub(crate) const ARGUMENTS: [&str; 5] = [
    "-NoLogo",
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    SCRIPT,
];

/// The script. It holds no double quote, because Windows PowerShell 5.1 mangles double
/// quotes in a `-Command` argument; text is quoted with single quotes only.
///
/// The graphics adapters are those of the device class `Display` on PCI. For each, the
/// slot comes from the device properties `DEVPKEY_Device_BusNumber` and
/// `DEVPKEY_Device_Address` (numbers, the same in every language), and the dedicated
/// memory from the value `HardwareInformation.qwMemorySize` that the driver writes into
/// its own key below the class key, which `DEVPKEY_Device_Driver` names. A lookup that
/// fails leaves that value out and keeps the adapter.
pub(crate) const SCRIPT: &str = concat!(
    prelude!(),
    "\
try { $os = Get-CimInstance -ClassName Win32_OperatingSystem -Property TotalVisibleMemorySize,FreePhysicalMemory } \
catch { $os = $null; $failed += 'memory' }; \
try { $cpu = @(Get-CimInstance -ClassName Win32_Processor -Property Name,Manufacturer,NumberOfCores,NumberOfLogicalProcessors) } \
catch { $cpu = @(); $failed += 'processors' }; \
try { $acc = @(Get-CimInstance -ClassName Win32_PnPEntity -Filter 'ClassGuid=''{f01a9d53-3ff6-48d2-9f97-c8a7004be10c}''' -Property Name,Status,PNPDeviceID,Present,ConfigManagerErrorCode) } \
catch { $acc = @(); $failed += 'accelerators' }; \
try { $gpu = @(Get-CimInstance -ClassName Win32_PnPEntity -Filter 'ClassGuid=''{4d36e968-e325-11ce-bfc1-08002be10318}''' -Property DeviceID,Name,Status,PNPDeviceID,Present,ConfigManagerErrorCode) } \
catch { $gpu = @(); $failed += 'graphics' }; ",
    r"$shown = @($gpu | Where-Object { $_.PNPDeviceID -like 'PCI\*' } | ForEach-Object { $d = $_; $bus = $null; $address = $null; $bytes = $null; ",
    r"try { $p = @((Invoke-CimMethod -InputObject $d -MethodName GetDeviceProperties -Arguments @{ devicePropertyKeys = [string[]]@('DEVPKEY_Device_BusNumber','DEVPKEY_Device_Address','DEVPKEY_Device_Driver') }).deviceProperties); ",
    r"$bus = @($p | Where-Object { $_.KeyName -eq 'DEVPKEY_Device_BusNumber' } | ForEach-Object { $_.Data })[0]; ",
    r"$address = @($p | Where-Object { $_.KeyName -eq 'DEVPKEY_Device_Address' } | ForEach-Object { $_.Data })[0]; ",
    r"$driver = @($p | Where-Object { $_.KeyName -eq 'DEVPKEY_Device_Driver' } | ForEach-Object { $_.Data })[0]; ",
    r"if ($driver -is [string] -and $driver -match '^\{4d36e968-e325-11ce-bfc1-08002be10318\}\\[0-9]{4}$') { ",
    r"$bytes = (Get-ItemProperty -LiteralPath ('HKLM:\SYSTEM\CurrentControlSet\Control\Class\' + $driver)).'HardwareInformation.qwMemorySize'; ",
    r"if ($bytes -isnot [long]) { $bytes = $null } } } catch { }; ",
    r"[pscustomobject]@{ name=$d.Name; status=$d.Status; error_code=$d.ConfigManagerErrorCode; present=$d.Present; instance=$d.PNPDeviceID; bus=$bus; address=$address; dedicated_bytes=$bytes } }); ",
    "\
[pscustomobject]@{ total_kib=$os.TotalVisibleMemorySize; free_kib=$os.FreePhysicalMemory; \
processors=@($cpu | ForEach-Object { [pscustomobject]@{ name=$_.Name; manufacturer=$_.Manufacturer; cores=$_.NumberOfCores; threads=$_.NumberOfLogicalProcessors } }); \
accelerators=@($acc | ForEach-Object { [pscustomobject]@{ name=$_.Name; status=$_.Status; error_code=$_.ConfigManagerErrorCode; present=$_.Present; instance=$_.PNPDeviceID } }); \
graphics=@($shown); \
failed=@($failed) } \
| ConvertTo-Json -Compress -Depth 4"
);

// The most entries read from one list of the answer: no computer has more processor
// sockets, accelerators or graphics adapters. A list that holds more is not trusted, and
// what it should list is unknown.
use crate::plausible::{self, Listed, MAX_LISTED, agreed, read_list};
use std::convert::Infallible;

/// Reads the answer of [`SCRIPT`].
///
/// The answer is read field by field: a field that is missing or of another type than the
/// script writes is unknown, and the rest of the answer still counts. Names lose control
/// characters and are cut ([`clean_name`]). A device listed twice under one instance id
/// is one device; where its entries contradict each other, the values they disagree on
/// are unknown. Devices the system lists as not present are left out, and so are
/// graphics adapters that are not on PCI (remote and virtual displays). A list whose
/// query failed, that is missing, or that is not a list of devices is
/// [`Findings::undetermined`]: its devices are unknown, not absent. So is a list with more
/// than [`MAX_LISTED`] entries: it is not read at all. A query that failed says nothing,
/// whatever values the answer gives in its place. The values are checked for their range
/// and against each other where they are assembled ([`crate::assemble`]). Every list is
/// read by the one bounded reader ([`read_list`]), and the order of the entries of a list
/// decides nothing.
///
/// # Errors
///
/// [`ProbeError::Answer`] if `text` is not a JSON object, if the queries for memory,
/// processors and accelerators all failed, or if the list of failed queries holds more
/// than [`MAX_LISTED`] entries: then no query is known to have run. A query that failed
/// alone, and a list of devices that is too long, leave their part unknown.
pub(crate) fn parse(text: &str) -> Result<Findings, ProbeError> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let answer: Value = serde_json::from_str(text).map_err(|error| ProbeError::Answer {
        detail: error.to_string(),
    })?;
    if !answer.is_object() {
        return Err(ProbeError::Answer {
            detail: "the answer is not a JSON object".to_owned(),
        });
    }
    let failed: Vec<&str> = match list(&answer, "failed") {
        Listed::Whole(entries) | Listed::Part(entries) => {
            entries.into_iter().filter_map(Value::as_str).collect()
        }
        // An answer without the list names no query that failed.
        Listed::Unknown => Vec::new(),
        // Which queries failed is not known, so none is known to have run.
        Listed::Overfull => {
            return Err(ProbeError::Answer {
                detail: format!("the list of failed queries holds more than {MAX_LISTED} entries"),
            });
        }
    };
    if ["memory", "processors", "accelerators"]
        .iter()
        .all(|query| failed.contains(query))
    {
        return Err(ProbeError::Answer {
            detail: "every query of the CIM service failed".to_owned(),
        });
    }
    // A query that failed says nothing, whatever values stand in its place.
    let asked = |query: &str| !failed.contains(&query);
    let mut undetermined = Vec::new();
    if !asked("memory") {
        undetermined.push(SystemPart::MainMemory);
    }
    let kib = |key: &str| {
        asked("memory")
            .then(|| number(&answer, key))
            .flatten()
            .and_then(|kib| kib.checked_mul(1024))
            .map_or(Memory::Unknown, |bytes| Memory::ReportedBySystem { bytes })
    };
    let memory = SystemMemory {
        total: kib("total_kib"),
        available: kib("free_kib"),
    };
    let processors = asked_objects(&answer, "processors", asked("processors"))
        .entries(SystemPart::Processor, &mut undetermined);
    let processors_whole = !undetermined.contains(&SystemPart::Processor);
    // A count over all sockets; unknown if any socket did not report one, or if the list
    // of sockets was not read whole: a sum over part of them would be too low.
    // A socket with more cores than logical processors contradicts itself, and the sums
    // would hide it.
    let contradicted = processors.iter().any(|socket| {
        matches!(
            (number(socket, "cores"), number(socket, "threads")),
            (Some(cores), Some(threads)) if cores > threads
        )
    });
    let total = |key: &str| {
        if processors.is_empty() || !processors_whole || contradicted {
            return None;
        }
        processors.iter().try_fold(0_u32, |sum, socket| {
            number(socket, key)
                .and_then(|value| plausible::count(u32::try_from(value).ok()))
                .and_then(|value| sum.checked_add(value))
        })
    };
    // A name the sockets agree on; unknown where they disagree, for then the order of the
    // sockets would decide.
    let agreed = |key: &str| {
        let names: BTreeSet<String> = processors
            .iter()
            .filter_map(|socket| name(socket, key))
            .collect();
        (names.len() == 1)
            .then(|| names.into_iter().next())
            .flatten()
    };
    let cpu = Cpu {
        name: agreed("name"),
        vendor: agreed("manufacturer"),
        physical_cores: total("cores"),
        logical_processors: total("threads"),
        ..Cpu::default()
    };
    let accelerators = asked_objects(&answer, "accelerators", asked("accelerators"))
        .entries(SystemPart::Accelerators, &mut undetermined);
    let accelerators = present_devices(accelerators)
        .into_iter()
        .map(|device| {
            let (vendor_id, device_id) = device
                .instance
                .as_deref()
                .and_then(pci_ids)
                .map_or((None, None), |(vendor, device)| {
                    (Some(vendor), Some(device))
                });
            AcceleratorSighting {
                kind: AcceleratorKind::ComputeAccelerator,
                name: device.name.unwrap_or_default(),
                vendor_id,
                device_id,
                status: device.status,
                found_by: Discovery::WindowsDeviceClass,
            }
        })
        .collect();
    let graphics = asked_objects(&answer, "graphics", asked("graphics"))
        .entries(SystemPart::GraphicsListing, &mut undetermined);
    let listed_adapters = present_devices(graphics)
        .into_iter()
        .filter(|device| {
            device
                .instance
                .as_deref()
                .is_some_and(|instance| instance.to_ascii_uppercase().starts_with("PCI\\"))
        })
        .map(|device| {
            let (vendor_id, device_id) = device
                .instance
                .as_deref()
                .and_then(pci_ids)
                .unwrap_or((0, 0));
            ListedAdapter {
                name: device.name.unwrap_or_default(),
                vendor_id,
                device_id,
                pci_bus_id: device.slot,
                dedicated_memory: device.dedicated,
                status: device.status,
                found_by: Discovery::WindowsDisplayClass,
            }
        })
        .collect();
    Ok(Findings {
        cpu: Some(cpu),
        memory: Some(memory),
        adapters: Vec::new(),
        accelerators,
        listed_adapters,
        undetermined,
    })
}

/// The list `key` of `value`, read by the one bounded reader: unknown where it is missing
/// or `null`, the one entry where a single value stands in place of a list (Windows
/// PowerShell writes a list of one that way in some versions), and overfull for a list of
/// more than [`MAX_LISTED`] entries.
fn list<'a>(value: &'a Value, key: &str) -> Listed<&'a Value> {
    match value.get(key) {
        None | Some(Value::Null) => Listed::Unknown,
        Some(Value::Array(entries)) => {
            read_list(entries.iter().map(Ok::<&Value, Infallible>), MAX_LISTED)
        }
        Some(one) => read_list([Ok::<&Value, Infallible>(one)], MAX_LISTED),
    }
}

/// The objects of the list `key` of `value`. A list that holds anything but objects is
/// read in part: it says nothing certain about what it should list.
fn objects<'a>(value: &'a Value, key: &str) -> Listed<&'a Value> {
    list(value, key).and_then(|entries| {
        read_list(
            entries.into_iter().map(|entry| {
                if entry.is_object() {
                    Ok(entry)
                } else {
                    Err(())
                }
            }),
            MAX_LISTED,
        )
    })
}

/// [`objects`] of a query that ran; unknown for a query that failed.
fn asked_objects<'a>(value: &'a Value, key: &str, asked: bool) -> Listed<&'a Value> {
    if asked {
        objects(value, key)
    } else {
        Listed::Unknown
    }
}

/// The whole number `key` of `value`, if it is one.
fn number(value: &Value, key: &str) -> Option<u64> {
    value.get(key)?.as_u64()
}

/// The text `key` of `value` as a name ([`clean_name`]), if it is a text and not empty.
fn name(value: &Value, key: &str) -> Option<String> {
    Some(clean_name(value.get(key)?.as_str()?)).filter(|name| !name.is_empty())
}

/// What the answer says about one Plug and Play device.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PnpDevice {
    /// The name, cleaned.
    name: Option<String>,
    /// The state.
    status: DeviceStatus,
    /// The device instance id, as the system wrote it.
    instance: Option<String>,
    /// The PCI slot as `bus:device.function`, if the answer gives a valid one.
    slot: Option<String>,
    /// The memory the driver reports as dedicated, if the answer gives one.
    dedicated: Memory,
}

/// The devices of `entries` that the system lists as present, each instance id once, in
/// the order in which each instance id first comes. A device without an instance id
/// (missing or empty) is kept as a device of its own.
///
/// The entries of one instance id are one device, whatever their order: a value they all
/// give alike is its value, and a value they give differently (also where one gives it
/// and another does not) is unknown. Whether it is present is such a value: a device that
/// one entry lists as present and another as not present is unknown and kept.
///
/// A device is working only if the system says so twice: no problem code (0) and the
/// status `OK`. Windows writes both as fixed values in every language.
fn present_devices(entries: Vec<&Value>) -> Vec<PnpDevice> {
    // Each device with the presence its entries agree on.
    let mut groups: Vec<Vec<(PnpDevice, Option<bool>)>> = Vec::new();
    for entry in entries {
        // An empty instance id names no device: two devices without one are two devices.
        // Windows compares instance ids without regard to the case of their letters.
        let instance = entry
            .get("instance")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|instance| !instance.is_empty())
            .map(str::to_ascii_uppercase);
        let code = number(entry, "error_code").and_then(|code| u32::try_from(code).ok());
        let status = match (code, entry.get("status").and_then(Value::as_str)) {
            (Some(0), Some("OK")) => DeviceStatus::Working,
            (Some(code), _) if code != 0 => DeviceStatus::Problem { code },
            _ => DeviceStatus::Unknown,
        };
        let dedicated = number(entry, "dedicated_bytes")
            .filter(|bytes| *bytes > 0)
            .map_or(Memory::Unknown, |bytes| Memory::ReportedByDriver { bytes });
        let device = PnpDevice {
            name: name(entry, "name"),
            status,
            instance,
            slot: slot(number(entry, "bus"), number(entry, "address")),
            dedicated,
        };
        let present = entry.get("present").and_then(Value::as_bool);
        let same = groups.iter_mut().find(|group| {
            device.instance.is_some()
                && group.first().map(|(first, _)| &first.instance) == Some(&device.instance)
        });
        match same {
            Some(group) => group.push((device, present)),
            None => groups.push(vec![(device, present)]),
        }
    }
    groups
        .into_iter()
        .filter_map(|group| {
            let present = agreed(group.iter().map(|(_, present)| *present)).flatten();
            if present == Some(false) {
                return None;
            }
            let devices: Vec<PnpDevice> = group.into_iter().map(|(device, _)| device).collect();
            Some(PnpDevice {
                name: agreed(devices.iter().map(|device| &device.name))
                    .cloned()
                    .flatten(),
                status: agreed(devices.iter().map(|device| device.status))
                    .unwrap_or(DeviceStatus::Unknown),
                instance: devices.first().and_then(|device| device.instance.clone()),
                slot: agreed(devices.iter().map(|device| &device.slot))
                    .cloned()
                    .flatten(),
                dedicated: agreed(devices.iter().map(|device| device.dedicated))
                    .unwrap_or(Memory::Unknown),
            })
        })
        .collect()
}

/// The PCI slot `bus:device.function` from the bus number and the address that Windows
/// gives a PCI device (the device number in the upper and the function number in the
/// lower 16 bits), if both are there and in range.
fn slot(bus: Option<u64>, address: Option<u64>) -> Option<String> {
    let (bus, address) = (bus?, address?);
    let (device, function) = (address >> 16, address & 0xFFFF);
    (bus <= 0xFF && device <= 0x1F && function <= 0x7)
        .then(|| format!("{bus:02x}:{device:02x}.{function:x}"))
}

/// The PCI vendor and device id from a Windows device instance id such as
/// `PCI\VEN_8086&DEV_7D1D&SUBSYS_...`, in any case of letters. An id given twice with
/// different values, or not as a number, is unknown: the order of the parts decides
/// nothing.
pub(crate) fn pci_ids(instance: &str) -> Option<(u32, u32)> {
    let upper = instance.to_ascii_uppercase();
    let rest = upper.strip_prefix("PCI\\")?;
    let id = |prefix: &str| {
        agreed(
            rest.split(['&', '\\'])
                .filter_map(|part| part.strip_prefix(prefix))
                .map(|hex| u32::from_str_radix(hex, 16).ok()),
        )
        .flatten()
    };
    id("VEN_").zip(id("DEV_"))
}

/// The Windows folder as the kernel names it, not as the environment of this program says.
///
/// The variables `SystemRoot` and `windir` are set by whoever starts this program and can
/// point anywhere; a program started from there would run with the rights of this one.
/// The kernel object `\SystemRoot` is set when Windows starts and points to the folder
/// Windows runs from. The path is resolved to a plain path on a local drive, and anything
/// else is refused.
///
/// # Errors
///
/// A text that says why the folder could not be found.
#[cfg(windows)]
pub(crate) fn folder() -> Result<PathBuf, String> {
    let resolved = std::fs::canonicalize(r"\\?\GLOBALROOT\SystemRoot")
        .map_err(|error| format!("the Windows folder could not be found: {error}"))?;
    let text = resolved
        .to_str()
        .ok_or("the path of the Windows folder is not valid Unicode")?;
    let plain = text.strip_prefix(r"\\?\").unwrap_or(text);
    if !matches!(plain.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()) {
        return Err("the Windows folder is not on a local drive".to_owned());
    }
    let folder = PathBuf::from(plain);
    if !folder.join("System32").is_dir() {
        return Err("the Windows folder has no System32 folder".to_owned());
    }
    Ok(folder)
}

/// The Windows folder; there is none on other systems.
#[cfg(not(windows))]
pub(crate) fn folder() -> Result<PathBuf, String> {
    Err("this system is not Windows".to_owned())
}

/// The Windows PowerShell that ships with Windows, in the Windows folder `windows`.
pub(crate) fn powershell(windows: &Path) -> PathBuf {
    windows
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

/// The whole environment of a helper program, built from the Windows folder `windows`
/// alone. Nothing of the environment of this program is passed on: neither variables that
/// could lead the helper to other programs or modules, nor anything private.
pub(crate) fn environment(windows: &Path) -> Vec<(&'static str, OsString)> {
    let system = windows.join("System32");
    let drive: OsString = windows
        .components()
        .next()
        .map_or_else(OsString::new, |prefix| prefix.as_os_str().to_owned());
    vec![
        ("SystemRoot", windows.as_os_str().to_owned()),
        ("windir", windows.as_os_str().to_owned()),
        ("SystemDrive", drive),
        ("PATH", system.as_os_str().to_owned()),
        (
            "PSModulePath",
            system
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("Modules")
                .into_os_string(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer of the script on one computer, with the instance id cut after the device
    /// id.
    const ANSWER: &str = r#"{"total_kib":33554432,"free_kib":20971520,"processors":[{"name":"Intel(R) Example CPU 100","manufacturer":"GenuineIntel","cores":16,"threads":16}],"accelerators":[{"name":"Intel(R) AI Boost","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086\u0026DEV_7D1D\u0026SUBSYS_00000000"}]}"#;

    #[test]
    fn the_script_has_no_double_quote_and_asks_for_the_device_class() {
        assert!(!SCRIPT.contains('"'));
        assert!(SCRIPT.contains("{f01a9d53-3ff6-48d2-9f97-c8a7004be10c}"));
    }

    #[test]
    fn an_answer_is_read() {
        let findings = parse(ANSWER).unwrap();
        let memory = findings.memory.unwrap();
        assert_eq!(
            memory.total,
            Memory::ReportedBySystem {
                bytes: 33_554_432 * 1024
            }
        );
        assert_eq!(
            memory.available,
            Memory::ReportedBySystem {
                bytes: 20_971_520 * 1024
            }
        );
        let cpu = findings.cpu.unwrap();
        assert_eq!(cpu.name.as_deref(), Some("Intel(R) Example CPU 100"));
        assert_eq!(cpu.physical_cores, Some(16));
        assert_eq!(cpu.logical_processors, Some(16));
        assert_eq!(findings.accelerators.len(), 1);
        let npu = &findings.accelerators[0];
        assert_eq!(npu.vendor_id, Some(0x8086));
        assert_eq!(npu.device_id, Some(0x7D1D));
        assert_eq!(npu.status, DeviceStatus::Working);
        assert_eq!(npu.found_by, Discovery::WindowsDeviceClass);
    }

    #[test]
    fn sockets_add_up_and_problems_and_gaps_are_kept() {
        let text = r#"{"total_kib":null,"free_kib":1,"processors":[{"name":"A","manufacturer":null,"cores":8,"threads":16},{"name":"A","manufacturer":null,"cores":8,"threads":null}],"accelerators":[{"name":"X","status":"Error","error_code":28,"present":true,"instance":"ROOT\\X\\0000"},{"name":"Gone","status":null,"error_code":null,"present":false,"instance":null}]}"#;
        let findings = parse(text).unwrap();
        assert_eq!(findings.memory.unwrap().total, Memory::Unknown);
        let cpu = findings.cpu.unwrap();
        assert_eq!(cpu.physical_cores, Some(16));
        assert_eq!(cpu.logical_processors, None);
        assert_eq!(findings.accelerators.len(), 1);
        assert_eq!(
            findings.accelerators[0].status,
            DeviceStatus::Problem { code: 28 }
        );
        assert_eq!(findings.accelerators[0].vendor_id, None);
    }

    #[test]
    fn a_broken_answer_is_an_error() {
        assert_eq!(
            parse("Get-CimInstance : access denied").unwrap_err().code(),
            "EL-DEVICES-105"
        );
    }

    /// Windows PowerShell writes to a pipe in the code page of the console, which is an
    /// OEM code page such as 850 on many systems; the script must switch to UTF-8 first.
    #[cfg(windows)]
    #[test]
    fn names_beyond_ascii_arrive_intact_under_an_oem_code_page() {
        let folder = folder().unwrap();
        let script = format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::GetEncoding(850); {PRELUDE}\
             [pscustomobject]@{{ name='\u{dc}mlaut\u{ae} \u{4e2d}' }} | ConvertTo-Json -Compress"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let answer = crate::probes::command::run(
            &powershell(&folder),
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ],
            &environment(&folder),
            deadline,
        )
        .unwrap();
        let value: serde_json::Value =
            serde_json::from_str(answer.trim_start_matches('\u{feff}').trim()).unwrap();
        assert_eq!(value["name"], "\u{dc}mlaut\u{ae} \u{4e2d}", "{answer:?}");
    }

    #[test]
    fn the_execution_policy_is_left_alone() {
        assert!(
            !ARGUMENTS
                .iter()
                .any(|argument| argument.eq_ignore_ascii_case("-ExecutionPolicy"))
        );
        assert_eq!(ARGUMENTS.last(), Some(&SCRIPT));
    }

    #[test]
    fn each_query_fails_on_its_own() {
        // Four queries, each in a try of its own that names it when it fails, and one
        // lookup per graphics adapter that leaves only its own values out when it fails.
        assert_eq!(SCRIPT.matches("Get-CimInstance").count(), 4);
        for query in ["memory", "processors", "accelerators", "graphics"] {
            assert_eq!(
                SCRIPT.matches(&format!("$failed += '{query}'")).count(),
                1,
                "{query}"
            );
        }
        assert_eq!(SCRIPT.matches("$failed +=").count(), 4);
        assert_eq!(SCRIPT.matches("try {").count(), 5);
        assert_eq!(SCRIPT.matches("catch {").count(), 5);
    }

    #[test]
    fn an_answer_with_one_failed_query_keeps_the_others() {
        let text = r#"{"total_kib":null,"free_kib":null,"processors":[{"name":"A","manufacturer":"B","cores":4,"threads":8}],"accelerators":[],"failed":["memory"]}"#;
        let findings = parse(text).unwrap();
        assert_eq!(findings.memory.unwrap().total, Memory::Unknown);
        assert_eq!(findings.cpu.unwrap().logical_processors, Some(8));
    }

    #[test]
    fn an_answer_in_which_every_query_failed_is_an_error() {
        let text = r#"{"total_kib":null,"free_kib":null,"processors":[],"accelerators":[],"failed":["memory","processors","accelerators"]}"#;
        assert_eq!(parse(text).unwrap_err().code(), "EL-DEVICES-105");
    }

    /// An answer as the script writes it, with `accelerators` in place of the list.
    fn with_accelerators(accelerators: &str) -> String {
        format!(
            r#"{{"total_kib":1024,"free_kib":512,"processors":[{{"name":"A","manufacturer":"B","cores":4,"threads":8}}],"accelerators":{accelerators},"failed":[]}}"#
        )
    }

    #[test]
    fn a_field_of_the_wrong_type_leaves_only_that_field_unknown() {
        let text = r#"{"total_kib":"33554432","free_kib":1,"processors":[{"name":7,"manufacturer":"GenuineIntel","cores":"16","threads":16}],"accelerators":[{"name":"X","status":"OK","error_code":"0","present":"yes","instance":"PCI\\VEN_8086&DEV_7D1D&SUBSYS_00000000"}],"failed":[]}"#;
        let findings = parse(text).unwrap();
        let memory = findings.memory.unwrap();
        assert_eq!(memory.total, Memory::Unknown);
        assert_eq!(memory.available, Memory::ReportedBySystem { bytes: 1024 });
        let cpu = findings.cpu.unwrap();
        assert_eq!(cpu.name, None);
        assert_eq!(cpu.vendor.as_deref(), Some("GenuineIntel"));
        assert_eq!(cpu.physical_cores, None);
        assert_eq!(cpu.logical_processors, Some(16));
        assert_eq!(findings.accelerators.len(), 1);
        assert_eq!(findings.accelerators[0].status, DeviceStatus::Unknown);
        assert_eq!(findings.accelerators[0].vendor_id, Some(0x8086));
    }

    #[test]
    fn names_lose_control_characters_and_are_cut() {
        let long = "N".repeat(5_000);
        let text = with_accelerators(&format!(
            r#"[{{"name":"Intel(R)\u001b[31m AI\r\n\tBoost\u0000","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D1D"}},{{"name":"{long}","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D1E"}}]"#
        ));
        let findings = parse(&text).unwrap();
        assert_eq!(findings.accelerators[0].name, "Intel(R) [31m AI Boost");
        assert!(findings.accelerators[1].name.chars().count() <= 200);
        let shown = format!("{findings:?}");
        assert!(
            !findings
                .accelerators
                .iter()
                .any(|device| device.name.chars().any(char::is_control))
        );
        assert!(!shown.contains("\\u{1b}"));
    }

    #[test]
    fn a_device_listed_twice_with_one_instance_id_is_one_device() {
        let device = r#"{"name":"Intel(R) AI Boost","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D1D&SUBSYS_00000000\\4&1&0&58"}"#;
        let lower = device.replace("VEN_8086&DEV_7D1D", "ven_8086&dev_7d1d");
        let text = with_accelerators(&format!("[{device},{lower}]"));
        assert_eq!(parse(&text).unwrap().accelerators.len(), 1);
        // Two devices with the same ids but their own instance ids are two devices.
        let other = device.replace("&58", "&60");
        let text = with_accelerators(&format!("[{device},{other}]"));
        assert_eq!(parse(&text).unwrap().accelerators.len(), 2);
    }

    #[test]
    fn a_single_device_written_without_a_list_is_read() {
        let text = with_accelerators(
            r#"{"name":"Intel(R) AI Boost","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D1D"}"#,
        );
        assert_eq!(parse(&text).unwrap().accelerators.len(), 1);
    }

    #[test]
    fn an_empty_or_cut_answer_is_an_error() {
        for text in [
            "",
            "   \r\n",
            "\u{feff}",
            "{\"total_kib\":1",
            "null",
            "[]",
            "42",
        ] {
            assert_eq!(
                parse(text).unwrap_err().code(),
                "EL-DEVICES-105",
                "{text:?}"
            );
        }
    }

    /// A list longer than any computer holds is not trusted: none of its entries is read and
    /// its part is unknown. The other parts of the answer still count.
    #[test]
    fn an_answer_listing_more_devices_than_any_computer_has_is_refused() {
        let device = r#"{"name":"X","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D1D"}"#;
        for count in [MAX_LISTED + 1, 10_000] {
            let many = vec![device; count].join(",");
            let findings = parse(&with_accelerators(&format!("[{many}]"))).unwrap();
            assert!(findings.accelerators.is_empty(), "{count}");
            assert!(
                findings.undetermined.contains(&SystemPart::Accelerators),
                "{count}"
            );
            let memory = findings.memory.unwrap();
            assert_eq!(
                memory.total,
                Memory::ReportedBySystem { bytes: 1024 * 1024 }
            );
            assert_eq!(findings.cpu.unwrap().logical_processors, Some(8));
        }
        // As many as a computer may hold are read.
        let most = vec![device; MAX_LISTED].join(",");
        let findings = parse(&with_accelerators(&format!("[{most}]"))).unwrap();
        assert!(!findings.undetermined.contains(&SystemPart::Accelerators));
        assert_eq!(
            findings.accelerators.len(),
            1,
            "one instance id, one device"
        );
    }

    #[test]
    fn the_language_of_the_names_changes_nothing_but_the_names() {
        let english = with_accelerators(
            r#"[{"name":"Neural processor","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_1022&DEV_1502"}]"#,
        );
        let german = english.replace(
            "Neural processor",
            "Neuronaler Prozessor (\u{e4}\u{f6}\u{fc}\u{df})",
        );
        let (one, other) = (parse(&english).unwrap(), parse(&german).unwrap());
        let mut renamed = other.accelerators[0].clone();
        assert_eq!(
            renamed.name,
            "Neuronaler Prozessor (\u{e4}\u{f6}\u{fc}\u{df})"
        );
        renamed.name.clone_from(&one.accelerators[0].name);
        assert_eq!(renamed, one.accelerators[0]);
    }

    /// An answer as the script writes it, with `graphics` in place of the list.
    fn with_graphics(graphics: &str) -> String {
        format!(
            r#"{{"total_kib":1024,"free_kib":512,"processors":[],"accelerators":[],"graphics":{graphics},"failed":[]}}"#
        )
    }

    #[test]
    fn graphics_adapters_on_pci_are_listed_with_their_slot_and_dedicated_memory() {
        let text = with_graphics(
            r#"[
            {"name":"NVIDIA GeForce RTX 4070","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_10DE&DEV_2786&SUBSYS_00000000","bus":1,"address":0,"dedicated_bytes":12884901888},
            {"name":"Intel(R) Arc(TM) 140T GPU","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_8086&DEV_7D51","bus":0,"address":131072,"dedicated_bytes":null},
            {"name":"Microsoft Basic Display Adapter","status":"Error","error_code":43,"present":true,"instance":"PCI\\VEN_1002&DEV_747E","bus":3,"address":65537},
            {"name":"Microsoft Remote Display Adapter","status":"OK","error_code":0,"present":true,"instance":"SWD\\REMOTEDISPLAYENUM\\1"},
            {"name":"Gone","status":"OK","error_code":0,"present":false,"instance":"PCI\\VEN_10DE&DEV_1234"}
        ]"#,
        );
        let findings = parse(&text).unwrap();
        let listed = &findings.listed_adapters;
        assert_eq!(listed.len(), 3, "{listed:#?}");
        assert_eq!(listed[0].vendor_id, 0x10DE);
        assert_eq!(listed[0].device_id, 0x2786);
        assert_eq!(listed[0].pci_bus_id.as_deref(), Some("01:00.0"));
        assert_eq!(
            listed[0].dedicated_memory,
            Memory::ReportedByDriver {
                bytes: 12 * (1 << 30)
            }
        );
        assert_eq!(listed[0].status, DeviceStatus::Working);
        assert_eq!(listed[0].found_by, Discovery::WindowsDisplayClass);
        assert_eq!(listed[1].pci_bus_id.as_deref(), Some("00:02.0"));
        assert_eq!(listed[1].dedicated_memory, Memory::Unknown);
        assert_eq!(listed[2].pci_bus_id.as_deref(), Some("03:01.1"));
        assert_eq!(listed[2].status, DeviceStatus::Problem { code: 43 });
        assert_eq!(listed[2].name, "Microsoft Basic Display Adapter");
        assert!(findings.undetermined.is_empty());
        assert_eq!(findings.device_count(), 3);
    }

    #[test]
    fn a_slot_or_a_memory_that_is_not_one_is_unknown() {
        let device = |bus: &str, address: &str, bytes: &str| {
            format!(
                r#"{{"name":"X","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_10DE&DEV_2786","bus":{bus},"address":{address},"dedicated_bytes":{bytes}}}"#
            )
        };
        for (bus, address, bytes) in [
            ("256", "0", "1"),
            ("1", "2097152", "0"),
            ("1", "8", "-5"),
            ("\"1\"", "0", "[0,0,240,255]"),
            ("null", "null", "\"12884901888\""),
            ("-1", "0", "1.5"),
        ] {
            let findings = parse(&with_graphics(&format!(
                "[{}]",
                device(bus, address, bytes)
            )))
            .unwrap();
            let listed = &findings.listed_adapters[0];
            assert_eq!(listed.pci_bus_id, None, "{bus} {address}");
            if bytes != "1" {
                assert_eq!(listed.dedicated_memory, Memory::Unknown, "{bytes}");
            }
        }
    }

    #[test]
    fn a_failed_or_missing_query_is_undetermined_and_not_none() {
        let text = r#"{"total_kib":1024,"free_kib":512,"processors":[],"accelerators":[],"graphics":[],"failed":["accelerators","graphics"]}"#;
        let findings = parse(text).unwrap();
        assert_eq!(
            findings.undetermined,
            vec![SystemPart::Accelerators, SystemPart::GraphicsListing]
        );
        // An answer without the list at all says nothing about it either.
        let text = r#"{"total_kib":1024,"free_kib":512,"processors":[],"failed":[]}"#;
        let findings = parse(text).unwrap();
        assert_eq!(
            findings.undetermined,
            vec![SystemPart::Accelerators, SystemPart::GraphicsListing]
        );
        // A list of the wrong kind is no list of devices.
        let text = r#"{"total_kib":1024,"free_kib":512,"processors":[],"accelerators":"none","graphics":[42,"x"],"failed":[]}"#;
        let findings = parse(text).unwrap();
        assert!(findings.accelerators.is_empty());
        assert!(findings.listed_adapters.is_empty());
        assert_eq!(
            findings.undetermined,
            vec![SystemPart::Accelerators, SystemPart::GraphicsListing]
        );
    }

    #[test]
    fn the_same_graphics_adapter_listed_twice_is_one_adapter() {
        let device = r#"{"name":"NVIDIA GeForce RTX 4070","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_10DE&DEV_2786&SUBSYS_00000000\\4&1&0&0008","bus":1,"address":0,"dedicated_bytes":12884901888}"#;
        let text = with_graphics(&format!("[{device},{device}]"));
        assert_eq!(parse(&text).unwrap().listed_adapters.len(), 1);
    }

    #[test]
    fn pci_ids_come_from_the_instance_id_only() {
        assert_eq!(
            pci_ids("PCI\\VEN_10DE&DEV_2786&SUBSYS_1"),
            Some((0x10DE, 0x2786))
        );
        assert_eq!(pci_ids("ACPI\\INTC1085\\0"), None);
        assert_eq!(pci_ids("PCI\\VEN_ZZZZ&DEV_1"), None);
    }

    /// The findings of `text` as an inventory holds them, after every check.
    fn assembled(text: &str) -> crate::Inventory {
        let findings = parse(text).unwrap();
        crate::assemble(
            Some(easylabs_components::Os::Windows),
            None,
            vec![(crate::ProbeKind::System, findings)],
            vec![],
        )
    }

    #[test]
    fn graphics_adapters_in_slot_zero_are_two_adapters_without_a_slot() {
        let card = |memory: u64| {
            format!(
                r#"{{"name":"Card","status":"OK","error_code":0,"present":true,"instance":"PCI\\VEN_10DE&DEV_2786&SUBSYS_{memory}","bus":0,"address":0,"dedicated_bytes":{memory}}}"#
            )
        };
        let text = with_graphics(&format!("[{},{}]", card(8 << 30), card(12 << 30)));
        let inventory = assembled(&text);
        assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
        for device in &inventory.graphics {
            assert_eq!(device.listed_by_system.as_ref().unwrap().pci_slot, None);
        }
    }

    #[test]
    fn devices_without_an_instance_id_are_each_a_device() {
        let text = with_accelerators(
            r#"[{"name":"NPU A","status":"OK","error_code":0,"present":true,"instance":""},{"name":"NPU B","status":"OK","error_code":0,"present":true,"instance":"  "}]"#,
        );
        let names: Vec<String> = parse(&text)
            .unwrap()
            .accelerators
            .into_iter()
            .map(|found| found.name)
            .collect();
        assert_eq!(names, ["NPU A", "NPU B"]);
    }

    #[test]
    fn memory_and_counts_that_cannot_be_are_unknown_and_say_so() {
        for (total, free, cores, threads, physical_cores) in [
            (r#""16.384,5""#, r#""8.192""#, "8", "16", Some(8)),
            ("0", "0", "0", "0", None),
            ("1024", "536870912", "16", "8", None),
        ] {
            let text = format!(
                r#"{{"total_kib":{total},"free_kib":{free},"processors":[{{"name":"A","manufacturer":"B","cores":{cores},"threads":{threads}}}],"accelerators":[],"failed":[]}}"#
            );
            let inventory = assembled(&text);
            assert_eq!(inventory.memory.total, Memory::Unknown, "{text}");
            assert_eq!(inventory.memory.available, Memory::Unknown, "{text}");
            assert!(
                inventory
                    .undetermined
                    .iter()
                    .any(|entry| entry.part == SystemPart::MainMemory),
                "{text}"
            );
            assert_eq!(inventory.cpu.physical_cores, physical_cores, "{text}");
        }
    }
}
