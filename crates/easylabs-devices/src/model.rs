//! What the computer holds: the [`Inventory`] and its parts.
//!
//! Every value here was reported by a probe. Nothing is derived from a product name, and an
//! amount nobody reported is [`Memory::Unknown`], never a guess.

use crate::DevicesError;
use easylabs_components::{Arch, Os};
use serde::{Deserialize, Serialize};

/// The schema version of [`Inventory`] that this crate writes.
///
/// Version 2 added [`GraphicsDevice::may_be_same_as`], which readers of version 1 refuse.
/// Version 3 added [`GraphicsDevice::listed_by_system`] and [`Inventory::undetermined`],
/// which readers of version 2 refuse. Documents of versions 1 and 2 are still read; they
/// are written again as the current version.
pub const INVENTORY_SCHEMA_VERSION: u32 = 3;

/// The oldest schema version of [`Inventory`] that this crate reads.
pub const INVENTORY_OLDEST_SCHEMA_VERSION: u32 = 1;

/// Everything the probes found on one computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    /// Always [`INVENTORY_SCHEMA_VERSION`] when written by this crate.
    pub schema_version: u32,
    /// The operating system the detection ran on, if it is one of the known ones.
    pub os: Option<Os>,
    /// The processor architecture the detection ran on, if it is one of the known ones.
    pub arch: Option<Arch>,
    /// The processor.
    pub cpu: Cpu,
    /// The main memory.
    pub memory: SystemMemory,
    /// The graphics adapters, each listed once with every interface it was reached through.
    pub graphics: Vec<GraphicsDevice>,
    /// Compute accelerators that are not graphics adapters, such as NPUs.
    pub accelerators: Vec<Accelerator>,
    /// What each probe did, including those that failed or ran out of time.
    pub probes: Vec<ProbeReport>,
    /// The parts of the computer a probe was meant to look at and could not, such as the
    /// NPUs when the operating system offers no list of them. An empty list of devices
    /// means "none found" only where its part is not named here. Empty in documents of
    /// version 2 and older, which did not record it.
    #[serde(default)]
    pub undetermined: Vec<Undetermined>,
}

impl Inventory {
    /// Reads an inventory from JSON. Unknown fields are refused.
    ///
    /// # Errors
    ///
    /// [`DevicesError::UnsupportedSchemaVersion`] for a schema version outside
    /// [`INVENTORY_OLDEST_SCHEMA_VERSION`] to [`INVENTORY_SCHEMA_VERSION`] and
    /// [`DevicesError::Json`] for anything that is not an inventory. An older version is
    /// read as the current one, so that it is written again as the current one.
    pub fn from_json(text: &str) -> Result<Self, DevicesError> {
        let mut inventory: Self = crate::json::read(
            text,
            "inventory",
            INVENTORY_OLDEST_SCHEMA_VERSION..=INVENTORY_SCHEMA_VERSION,
        )?;
        inventory.schema_version = INVENTORY_SCHEMA_VERSION;
        Ok(inventory)
    }

    /// Writes the inventory as indented JSON.
    ///
    /// # Errors
    ///
    /// [`DevicesError::NotWritable`] if the value cannot be written.
    pub fn to_json(&self) -> Result<String, DevicesError> {
        crate::json::write(self)
    }

    /// The graphics device with this id.
    pub fn graphics_device(&self, id: &str) -> Option<&GraphicsDevice> {
        self.graphics.iter().find(|device| device.id == id)
    }

    /// The accelerator with this id.
    pub fn accelerator(&self, id: &str) -> Option<&Accelerator> {
        self.accelerators.iter().find(|device| device.id == id)
    }
}

/// The processor. A field is `None` when no probe could report it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cpu {
    /// The name the operating system reports.
    pub name: Option<String>,
    /// The maker as the processor reports it, for example `GenuineIntel`.
    pub vendor: Option<String>,
    /// Physical cores over all sockets.
    pub physical_cores: Option<u32>,
    /// Logical processors over all sockets.
    pub logical_processors: Option<u32>,
    /// The threads this process may run at once, as the standard library reports it. It can
    /// be lower than [`Self::logical_processors`] under an affinity or a resource cap.
    pub available_threads: Option<u32>,
    /// The instruction set extensions that were checked and those that are present.
    pub instruction_sets: InstructionSets,
}

impl Cpu {
    /// Fills every field that is still `None` from `other`, and takes the instruction sets of
    /// `other` if none were checked yet.
    pub fn fill_from(&mut self, other: Cpu) {
        self.name = self.name.take().or(other.name);
        self.vendor = self.vendor.take().or(other.vendor);
        self.physical_cores = self.physical_cores.or(other.physical_cores);
        self.logical_processors = self.logical_processors.or(other.logical_processors);
        self.available_threads = self.available_threads.or(other.available_threads);
        if self.instruction_sets.checked.is_empty() {
            self.instruction_sets = other.instruction_sets;
        }
    }
}

/// Instruction set extensions of the processor.
///
/// Only the extensions in [`Self::checked`] were asked for; one that is not listed there is
/// unknown, not absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstructionSets {
    /// The extensions that were checked, by their name in the Rust standard library.
    pub checked: Vec<String>,
    /// The checked extensions that are present.
    pub present: Vec<String>,
}

/// An amount of memory and where it comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum Memory {
    /// Measured by EasyLabs itself.
    Measured {
        /// The amount in bytes.
        bytes: u64,
    },
    /// Reported by a device driver.
    ReportedByDriver {
        /// The amount in bytes.
        bytes: u64,
    },
    /// Reported by the operating system.
    ReportedBySystem {
        /// The amount in bytes.
        bytes: u64,
    },
    /// Nobody reported it.
    #[default]
    Unknown,
}

impl Memory {
    /// The amount in bytes, if it is known.
    pub fn bytes(&self) -> Option<u64> {
        match *self {
            Self::Measured { bytes }
            | Self::ReportedByDriver { bytes }
            | Self::ReportedBySystem { bytes } => Some(bytes),
            Self::Unknown => None,
        }
    }
}

/// The main memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemMemory {
    /// All main memory the operating system can use.
    pub total: Memory,
    /// The part that is free for a new program at the moment of the probe.
    pub available: Memory,
}

/// The maker of a device, from its PCI or Vulkan vendor id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    /// NVIDIA (0x10DE).
    Nvidia,
    /// AMD (0x1002 for graphics, 0x1022 for other devices).
    Amd,
    /// Intel (0x8086).
    Intel,
    /// Apple (0x106B).
    Apple,
    /// Qualcomm (0x5143, 0x17CB).
    Qualcomm,
    /// Arm (0x13B5).
    Arm,
    /// Microsoft (0x1414), for example its software renderer.
    Microsoft,
    /// Mesa (0x10005), for example its software renderer llvmpipe.
    Mesa,
    /// A maker this crate has no name for; see the vendor id next to it.
    Other,
}

impl Vendor {
    /// The maker for a PCI or Vulkan vendor id.
    pub fn from_id(id: u32) -> Self {
        match id {
            0x10DE => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            0x106B => Self::Apple,
            0x5143 | 0x17CB => Self::Qualcomm,
            0x13B5 => Self::Arm,
            0x1414 => Self::Microsoft,
            0x10005 => Self::Mesa,
            _ => Self::Other,
        }
    }
}

/// What kind of graphics adapter a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsKind {
    /// A card of its own with its own memory.
    Discrete,
    /// Graphics built into the processor, sharing the main memory.
    Integrated,
    /// A graphics adapter of a virtual machine.
    Virtual,
    /// A software renderer that computes on the processor.
    Software,
    /// The driver did not say.
    Other,
}

/// A graphics interface through which a graphics adapter can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    /// Vulkan.
    Vulkan,
    /// Direct3D 12.
    Dx12,
    /// Metal.
    Metal,
    /// OpenGL or OpenGL ES.
    Gl,
}

/// What a graphics adapter offers through one interface, as far as the engine needs it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Compute shaders are available. The engine computes with nothing else.
    pub compute_shaders: bool,
    /// 16-bit floating point numbers in shaders.
    pub shader_f16: bool,
    /// 64-bit floating point numbers in shaders.
    pub shader_f64: bool,
    /// 64-bit integers in shaders.
    pub shader_int64: bool,
    /// Subgroup operations.
    pub subgroups: bool,
    /// Timestamps for measuring time on the device.
    pub timestamp_query: bool,
    /// The most storage buffers one shader stage may use.
    pub max_storage_buffers_per_shader_stage: u32,
    /// The largest storage buffer binding, in bytes.
    pub max_storage_buffer_binding_size: u64,
    /// The largest buffer, in bytes.
    pub max_buffer_size: u64,
    /// The most invocations of one compute workgroup.
    pub max_compute_invocations_per_workgroup: u32,
    /// The most shared memory of one compute workgroup, in bytes.
    pub max_compute_workgroup_storage_size: u32,
}

/// How a route was matched to its device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pairing {
    /// This route is the one the device was first seen through.
    First,
    /// Same vendor and PCI bus address: certainly the same adapter.
    PciBus,
    /// Same vendor and device id, matched in order because a bus address was missing. Only
    /// done where the interface lists exactly as many adapters of that id as there are
    /// devices of that id it has not reached yet. With two identical adapters the routes
    /// may belong to the other one of the pair.
    Order,
    /// The interface gave no device id (OpenGL on Windows reports 0); matched to the one
    /// device of the same vendor id, name and kind, where the interface lists that name only
    /// once. Otherwise the route stays a device of its own and is marked as possibly the
    /// same adapter.
    Name,
}

/// One interface through which a graphics adapter was reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// The interface.
    pub backend: Backend,
    /// The driver name the interface reports.
    pub driver: String,
    /// The driver details the interface reports, often its version.
    pub driver_info: String,
    /// What the adapter offers through this interface.
    pub capabilities: Capabilities,
    /// How this route was matched to the device.
    pub pairing: Pairing,
}

/// One graphics adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphicsDevice {
    /// The id within this inventory, such as `gpu0`.
    pub id: String,
    /// The name the driver reports.
    pub name: String,
    /// The maker, from [`Self::vendor_id`].
    pub vendor: Vendor,
    /// The PCI or Vulkan vendor id.
    pub vendor_id: u32,
    /// The device id the driver reports.
    pub device_id: u32,
    /// The kind of adapter, as the driver reports it.
    pub kind: GraphicsKind,
    /// The PCI bus address, if an interface reported one.
    pub pci_bus_id: Option<String>,
    /// The memory of the adapter.
    pub memory: Memory,
    /// Every interface the adapter was reached through, in the order of the probes.
    pub routes: Vec<Route>,
    /// The ids of other devices of this inventory that may be the same adapter. The
    /// sightings could not be told apart with certainty: an interface reported neither a
    /// bus address nor a device id that settles it, or it listed what may be one adapter
    /// twice. Such sightings are kept apart rather than merged on a guess. Empty when
    /// nothing speaks for it.
    #[serde(default)]
    pub may_be_same_as: Vec<String>,
    /// How the operating system lists the adapter, apart from any graphics interface, if
    /// it does. An adapter the system lists and no interface reached has no routes: it was
    /// found, but EasyLabs cannot compute on it.
    #[serde(default)]
    pub listed_by_system: Option<SystemListing>,
}

/// A graphics adapter as the operating system lists it among its devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemListing {
    /// The name the system gives the adapter. Without a driver of its maker it can be a
    /// generic name, such as that of a basic display driver.
    pub name: String,
    /// The state the system reports.
    pub status: DeviceStatus,
    /// The memory the driver reports to the system as the adapter's own. For built-in
    /// graphics this is a share of the main memory, often more than is free; it becomes
    /// [`GraphicsDevice::memory`] only for a card of its own that a graphics interface
    /// reached.
    pub dedicated_memory: Memory,
    /// How the system listed it.
    pub found_by: Discovery,
    /// The PCI slot as the system gives it: `domain:bus:device.function`, or
    /// `bus:device.function` where the system does not give the domain (Windows).
    pub pci_slot: Option<String>,
}

impl GraphicsDevice {
    /// The route through `backend`, if the adapter was reached through it.
    pub fn route(&self, backend: Backend) -> Option<&Route> {
        self.routes.iter().find(|route| route.backend == backend)
    }
}

/// What kind of accelerator a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceleratorKind {
    /// A device the operating system files as a compute accelerator: Windows lists it in
    /// the device class `ComputeAccelerator` (shown as "Neural processors"), Linux in
    /// `/sys/class/accel`. NPUs are found this way.
    ComputeAccelerator,
}

/// How the operating system listed a device. The device is found by its class, never by
/// its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discovery {
    /// The Windows device class `ComputeAccelerator`,
    /// `{f01a9d53-3ff6-48d2-9f97-c8a7004be10c}`.
    WindowsDeviceClass,
    /// The Linux device class `accel` below `/sys/class/accel`.
    LinuxAccelClass,
    /// The Windows device class `Display`, `{4d36e968-e325-11ce-bfc1-08002be10318}`,
    /// devices on PCI only.
    WindowsDisplayClass,
    /// The PCI devices of the base class 3 (display controller) below
    /// `/sys/bus/pci/devices`, with or without a driver.
    LinuxPciDisplayClass,
}

/// A part of the computer that the system probe looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemPart {
    /// The size of the main memory.
    MainMemory,
    /// Name, maker and cores of the processor.
    Processor,
    /// Compute accelerators such as NPUs.
    Accelerators,
    /// The list of graphics adapters the system keeps, apart from the graphics interfaces.
    GraphicsListing,
}

/// A part of the computer that a probe could not look at: what it would have found is
/// unknown, not absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undetermined {
    /// The probe.
    pub probe: ProbeKind,
    /// The part.
    pub part: SystemPart,
}

impl Undetermined {
    /// The stable code of an undetermined part.
    pub fn code(&self) -> &'static str {
        "EL-DEVICES-213"
    }
}

/// The state the operating system reports for a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceStatus {
    /// The device is bound to a driver and reports no problem.
    Working,
    /// The device reports a problem.
    Problem {
        /// The problem code of the operating system (on Windows the Configuration Manager
        /// error code).
        code: u32,
    },
    /// The operating system did not say.
    Unknown,
}

/// A compute accelerator that is not a graphics adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accelerator {
    /// The id within this inventory, such as `acc0`.
    pub id: String,
    /// The kind of accelerator.
    pub kind: AcceleratorKind,
    /// The name the operating system reports.
    pub name: String,
    /// The maker, from the vendor id when there is one.
    pub vendor: Vendor,
    /// The PCI vendor id, if the device sits on PCI.
    pub vendor_id: Option<u32>,
    /// The PCI device id, if the device sits on PCI.
    pub device_id: Option<u32>,
    /// What the operating system reports about its state.
    pub status: DeviceStatus,
    /// How it was found.
    pub found_by: Discovery,
}

/// What a probe looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "probe", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeKind {
    /// The processor, through the standard library.
    Processor,
    /// What the operating system reports: memory, processor details, accelerators.
    System,
    /// The graphics adapters reachable through one interface.
    Graphics {
        /// The interface.
        backend: Backend,
    },
}

/// What one probe did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeReport {
    /// What the probe looks at.
    pub probe: ProbeKind,
    /// How it ended.
    pub outcome: ProbeOutcome,
    /// The time it took, in milliseconds; for a probe that ran out of time, the limit.
    pub elapsed_ms: u64,
}

/// How a probe ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeOutcome {
    /// It finished and reported what it found.
    Completed {
        /// How many devices it reported.
        found: u32,
    },
    /// It reported an error.
    Failed {
        /// The error.
        error: crate::ProbeError,
    },
    /// It did not finish in time and was abandoned.
    TimedOut {
        /// The time limit, in milliseconds.
        limit_ms: u64,
    },
    /// It stopped with a panic, for example inside a driver binding.
    Panicked,
}

impl ProbeOutcome {
    /// Whether the probe finished and reported what it found.
    pub fn is_completed(&self) -> bool {
        matches!(self, Self::Completed { .. })
    }
}
