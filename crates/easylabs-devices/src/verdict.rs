//! Whether EasyLabs can compute on each device, and the standard device: the values that
//! [`assess`](crate::assess) gives.
//!
//! Every reason is data with a stable code, so that an interface can show and translate
//! it.

use crate::model::{Backend, GraphicsKind, ProbeKind, ProbeOutcome, Undetermined, Vendor};
use crate::rules::{BlockReason, LimitReason, Preference, SoftwareRule};
use easylabs_components::Os;
use serde::{Deserialize, Serialize};

/// Whether EasyLabs can compute on a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Usability {
    /// No.
    No,
    /// Yes, with a restriction named in the reasons.
    Limited,
    /// Yes.
    Yes,
}

/// A device of an inventory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "device", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceRef {
    /// The processor.
    Processor,
    /// A graphics device, by its id in the inventory.
    Graphics {
        /// The id, such as `gpu0`.
        id: String,
    },
    /// An accelerator, by its id in the inventory.
    Accelerator {
        /// The id, such as `acc0`.
        id: String,
    },
}

impl std::fmt::Display for DeviceRef {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Processor => formatter.write_str("cpu"),
            Self::Graphics { id } | Self::Accelerator { id } => formatter.write_str(id),
        }
    }
}

/// Why a device or a route is not fully usable. Each reason has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reason {
    /// The rules block this interface on this system.
    RouteBlocked {
        /// The interface.
        backend: Backend,
        /// The system.
        os: Os,
        /// Why the rules block it.
        why: BlockReason,
    },
    /// The rules do not list this interface for this system: the engine does not use it.
    RouteNotListed {
        /// The interface.
        backend: Backend,
        /// The system.
        os: Os,
    },
    /// The rules allow this interface only with a restriction.
    RouteLimited {
        /// The interface.
        backend: Backend,
        /// The restriction.
        why: LimitReason,
    },
    /// The adapter is a software renderer and computes on the processor.
    SoftwareAdapter {
        /// How the rules treat software renderers.
        rule: SoftwareRule,
    },
    /// The adapter offers no compute shaders through this interface.
    NoComputeShaders {
        /// The interface.
        backend: Backend,
    },
    /// The adapter offers too few storage buffers per shader stage.
    TooFewStorageBuffers {
        /// The interface.
        backend: Backend,
        /// What it offers.
        found: u32,
        /// What the rules require.
        needed: u32,
    },
    /// The adapter offers too few invocations per compute workgroup.
    TooFewComputeInvocations {
        /// The interface.
        backend: Backend,
        /// What it offers.
        found: u32,
        /// What the rules require.
        needed: u32,
    },
    /// EasyLabs has no way to compute on this kind of device yet, for example an NPU. The
    /// engine computes on the processor and on graphics adapters only; a way to NPUs
    /// would be a component that is not available yet.
    NoComputePath,
    /// The operating system reports a problem with the device.
    DeviceProblem {
        /// The problem code of the operating system.
        code: u32,
    },
    /// The operating system is not one the rules know, so no interface can be judged.
    UnknownSystem,
    /// The operating system lists this graphics adapter, but none of the graphics
    /// interfaces reached it: its driver offers none of them, or it is missing or
    /// stopped, or the probe of an interface did not complete (see the problems of the
    /// assessment). EasyLabs cannot compute on it.
    NotReachedByInterface,
}

impl Reason {
    /// The stable code of this reason.
    pub fn code(&self) -> &'static str {
        match self {
            Self::RouteBlocked { .. } => "EL-DEVICES-201",
            Self::RouteNotListed { .. } => "EL-DEVICES-202",
            Self::RouteLimited { .. } => "EL-DEVICES-203",
            Self::SoftwareAdapter { .. } => "EL-DEVICES-204",
            Self::NoComputeShaders { .. } => "EL-DEVICES-205",
            Self::TooFewStorageBuffers { .. } => "EL-DEVICES-206",
            Self::TooFewComputeInvocations { .. } => "EL-DEVICES-207",
            Self::NoComputePath => "EL-DEVICES-208",
            Self::DeviceProblem { .. } => "EL-DEVICES-209",
            Self::UnknownSystem => "EL-DEVICES-210",
            Self::NotReachedByInterface => "EL-DEVICES-212",
        }
    }
}

/// Something worth knowing that does not change the verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "note", rename_all = "snake_case", deny_unknown_fields)]
pub enum Note {
    /// Nobody has seen this combination compute correctly on real hardware yet.
    NotVerifiedOnSuchHardware {
        /// The interface.
        backend: Backend,
        /// The maker.
        vendor: Vendor,
        /// The kind of adapter.
        kind: GraphicsKind,
    },
}

impl Note {
    /// The stable code of this note.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotVerifiedOnSuchHardware { .. } => "EL-DEVICES-250",
        }
    }
}

/// The verdict for one interface of a graphics device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteVerdict {
    /// The interface.
    pub backend: Backend,
    /// Whether the engine can compute through it.
    pub usability: Usability,
    /// Why not, or with which restriction.
    pub reasons: Vec<Reason>,
    /// What is worth knowing besides.
    pub notes: Vec<Note>,
}

/// The verdict for one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    /// The device.
    pub device: DeviceRef,
    /// The verdict of its best route.
    pub usability: Usability,
    /// The interface the engine should use, for a graphics device that has a usable one.
    pub best_backend: Option<Backend>,
    /// For a device that is not fully usable: the reasons of every route.
    pub reasons: Vec<Reason>,
    /// The verdict for each interface of a graphics device.
    pub routes: Vec<RouteVerdict>,
    /// Other devices of the inventory that may be the same adapter as this one
    /// ([`crate::GraphicsDevice::may_be_same_as`]): a list of devices may then name one
    /// adapter more than once, and its verdicts are those of one adapter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may_be_same_as: Vec<DeviceRef>,
}

/// A probe that did not complete. Devices behind it may be missing from the inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeProblem {
    /// The probe.
    pub probe: ProbeKind,
    /// How it ended.
    pub outcome: ProbeOutcome,
}

impl ProbeProblem {
    /// The stable code of a probe problem.
    pub fn code(&self) -> &'static str {
        "EL-DEVICES-211"
    }
}

/// Why a device is the standard device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "because", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecommendReason {
    /// It is the first fully usable device of the most preferred kind; among several of
    /// that kind, the one with the most known memory, then the first.
    Preferred {
        /// The kind it falls under.
        preference: Preference,
    },
    /// No device of a preferred kind is fully usable; the processor always is.
    ProcessorFallback,
}

/// The standard device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation {
    /// The device.
    pub device: DeviceRef,
    /// The interface, for a graphics device.
    pub backend: Option<Backend>,
    /// Why this one.
    pub because: RecommendReason,
}

/// The verdicts for all devices of an inventory and the standard device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    /// One verdict per device: the processor first, then graphics, then accelerators.
    pub verdicts: Vec<Verdict>,
    /// Probes that did not complete.
    pub problems: Vec<ProbeProblem>,
    /// Parts of the computer a probe could not look at ([`crate::Inventory::undetermined`]):
    /// devices there are unknown, not absent. Each has the code `EL-DEVICES-213`.
    #[serde(default)]
    pub undetermined: Vec<Undetermined>,
    /// The standard device.
    pub recommendation: Recommendation,
}

impl Assessment {
    /// The verdict for `device`.
    pub fn verdict(&self, device: &DeviceRef) -> Option<&Verdict> {
        self.verdicts
            .iter()
            .find(|verdict| &verdict.device == device)
    }
}
