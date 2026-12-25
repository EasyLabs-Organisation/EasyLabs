//! Live measurements of a machine: memory, graphics memory and load.
//!
//! The worker measures them on the machine and prints one sample per line while a run is
//! followed (see [`Frame::Resources`](crate::Frame::Resources)). The format is a JSON
//! object with these rules:
//!
//! - It is not an [`Event`](easylabs_ir::Event): events are the record of a run and
//!   `easylabs-ir` refuses unknown kinds, while samples are passing values of which only
//!   the latest matters. So samples are never written to the event file, and the event
//!   format does not change.
//! - Sizes are whole mebibytes (`_mib`) and loads whole percent: exact, comparable and
//!   free of rounding questions; finer steps do not help a display.
//! - Everything a machine may not have is optional (`null` or absent): the limit of the
//!   container, the figures of the worker process, the load, every graphics card value
//!   `nvidia-smi` reports as `[N/A]`. A machine without a graphics card has `"gpus": []`.
//! - `schema_version` and refused unknown fields, as for every format of EasyLabs.

use crate::RemoteError;
use serde::{Deserialize, Serialize};

/// The version of the sample format this build reads and writes.
pub const RESOURCES_SCHEMA_VERSION: u32 = 1;

/// One measurement of a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceSample {
    /// The version of the format: [`RESOURCES_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Milliseconds since the worker command started.
    pub at_ms: u64,
    /// The load of all processors of the machine, 0 to 100.
    #[serde(default)]
    pub cpu_percent: Option<u8>,
    /// Memory in use on the machine (`MemTotal - MemAvailable`). From the worker in a container
    /// with a limit: what the container uses, without the files the system can drop.
    pub ram_used_mib: u64,
    /// All memory of the machine (`MemTotal`).
    pub ram_total_mib: u64,
    /// The memory limit of the container, if it has one (from the file of its cgroup).
    #[serde(default)]
    pub ram_limit_mib: Option<u64>,
    /// The resident memory of the training process (`VmRSS`).
    #[serde(default)]
    pub process_rss_mib: Option<u64>,
    /// The highest resident memory of the training process so far (`VmHWM`).
    #[serde(default)]
    pub process_peak_mib: Option<u64>,
    /// One entry per graphics card.
    pub gpus: Vec<GpuSample>,
}

/// One measurement of a graphics card. Its debug output leaves out the name of the card:
/// that is text of the machine.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuSample {
    /// The number of the card on the machine, from 0.
    pub index: u32,
    /// The name the driver gives, such as `Tesla T4`: text of the machine, one line of at
    /// most [`MAX_REMOTE_NAME_BYTES`](crate::limits::MAX_REMOTE_NAME_BYTES) without a
    /// character that changes how other text shows (checked when a sample is read).
    pub name: String,
    /// Graphics memory in use.
    pub mem_used_mib: u64,
    /// All graphics memory.
    pub mem_total_mib: u64,
    /// The load of the card, 0 to 100.
    #[serde(default)]
    pub util_percent: Option<u8>,
    /// The temperature in degrees Celsius.
    #[serde(default)]
    pub temperature_c: Option<i32>,
}

impl std::fmt::Debug for GpuSample {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GpuSample")
            .field("index", &self.index)
            .field("name", &format_args!("<{} bytes>", self.name.len()))
            .field("mem_used_mib", &self.mem_used_mib)
            .field("mem_total_mib", &self.mem_total_mib)
            .field("util_percent", &self.util_percent)
            .field("temperature_c", &self.temperature_c)
            .finish()
    }
}

impl ResourceSample {
    /// Reads and checks one sample.
    pub fn from_json(text: &str) -> Result<Self, RemoteError> {
        let refused = || RemoteError::protocol("a resource sample is not in the sample format");
        let value = easylabs_ir::parse(text.as_bytes()).map_err(|_| refused())?;
        if !value.is_object() {
            return Err(refused());
        }
        let sample = Self::deserialize(&value).map_err(|_| refused())?;
        sample.check().map_err(RemoteError::protocol)?;
        Ok(sample)
    }

    /// The sample as one line of JSON, without a line break.
    pub fn to_json(&self) -> Result<String, RemoteError> {
        self.check().map_err(RemoteError::protocol)?;
        serde_json::to_string(self)
            .map_err(|_| RemoteError::protocol("a resource sample could not be written"))
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.schema_version != RESOURCES_SCHEMA_VERSION {
            return Err("unsupported schema version");
        }
        if self.ram_used_mib > self.ram_total_mib {
            return Err("more memory in use than there is");
        }
        if self.cpu_percent.is_some_and(|load| load > 100) {
            return Err("processor load over 100 percent");
        }
        for gpu in &self.gpus {
            check_card_name(&gpu.name)?;
            if gpu.mem_used_mib > gpu.mem_total_mib {
                return Err("more graphics memory in use than there is");
            }
            if gpu.util_percent.is_some_and(|load| load > 100) {
                return Err("graphics card load over 100 percent");
            }
        }
        Ok(())
    }
}

/// The name of a graphics card is data of the machine that is shown as it is: one line of
/// at most [`MAX_REMOTE_NAME_BYTES`](crate::limits::MAX_REMOTE_NAME_BYTES) without a
/// character that changes how other text shows.
fn check_card_name(name: &str) -> Result<(), &'static str> {
    crate::remote_text::check_line(name, crate::limits::MAX_REMOTE_NAME_BYTES)
        .map_err(|_| "a graphics card name that is too long or holds a control character")
}

/// The memory figures of `/proc/meminfo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemInfo {
    /// `MemTotal` in MiB.
    pub total_mib: u64,
    /// `MemAvailable` in MiB.
    pub available_mib: u64,
}

/// Reads `MemTotal` and `MemAvailable` from the text of `/proc/meminfo` (values in kB).
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let field = |name: &str| -> Option<u64> {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
            Some(kib / 1024)
        })
    };
    Some(MemInfo {
        total_mib: field("MemTotal")?,
        available_mib: field("MemAvailable")?,
    })
}

/// Reads the memory limit in the file of a cgroup in MiB: `memory.max`, or
/// `memory.limit_in_bytes` of the first version (bytes, or `max` for no limit).
pub fn parse_cgroup_memory_max(text: &str) -> Option<u64> {
    text.trim()
        .parse::<u64>()
        .ok()
        .map(|bytes| bytes / (1024 * 1024))
}

/// Reads the output of
/// `nvidia-smi --query-gpu=index,name,memory.used,memory.total,utilization.gpu,temperature.gpu --format=csv,noheader,nounits`.
///
/// Empty output means no card. `[N/A]` for load or temperature becomes `None`.
pub fn parse_nvidia_smi(text: &str) -> Result<Vec<GpuSample>, RemoteError> {
    let refused = |_line: &str| RemoteError::protocol("a line of nvidia-smi is not understood");
    let optional = |field: &str| -> Option<String> {
        let field = field.trim();
        (!field.starts_with('[') && !field.is_empty()).then(|| field.to_owned())
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            let [index, name, used, total, util, temperature] = fields[..] else {
                return Err(refused(line));
            };
            let number = |field: &str| field.trim().parse::<u64>().map_err(|_| refused(line));
            check_card_name(name.trim()).map_err(|_| refused(line))?;
            let sample = GpuSample {
                index: index.trim().parse().map_err(|_| refused(line))?,
                name: name.trim().to_owned(),
                mem_used_mib: number(used)?,
                mem_total_mib: number(total)?,
                util_percent: optional(util)
                    .map(|value| value.parse().map_err(|_| refused(line)))
                    .transpose()?,
                temperature_c: optional(temperature)
                    .map(|value| value.parse().map_err(|_| refused(line)))
                    .transpose()?,
            };
            Ok(sample)
        })
        .collect()
}

/// The cards among the lines `text` of the driver, as [`parse_nvidia_smi`] reads them. A driver
/// that is broken says sentences instead, or in between, and they are left out.
pub(crate) fn known_cards(text: &str) -> Vec<GpuSample> {
    text.lines()
        .filter_map(|line| parse_nvidia_smi(line).ok())
        .flatten()
        .collect()
}
