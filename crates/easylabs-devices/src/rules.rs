//! The rules that decide which device EasyLabs may compute on, as data.
//!
//! [`Rules::engine_defaults`] states what the engine is known to do today. The rules are
//! plain data: they can be shown, written to a file, read back and changed by the user.
//! [`Rules::changes_from`] lists every change against the defaults, so that a changed
//! rule can be shown with a warning.

use crate::DevicesError;
use crate::model::{Backend, GraphicsKind, Vendor};
use easylabs_components::Os;
use serde::{Deserialize, Serialize};

/// The schema version of [`Rules`] that this crate writes and reads.
pub const RULES_SCHEMA_VERSION: u32 = 1;

/// The rules for judging devices and choosing the standard device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Always [`RULES_SCHEMA_VERSION`] when written by this crate.
    pub schema_version: u32,
    /// How each graphics interface is treated on each system. An interface that is not
    /// listed for a system is not used by the engine there.
    pub routes: Vec<RouteRule>,
    /// How software renderers are treated.
    pub software_adapters: SoftwareRule,
    /// What a graphics adapter must offer for the engine to compute on it.
    pub required: RequiredCapabilities,
    /// Which kind of device the standard device is taken from, best first. A kind that is
    /// not listed is never recommended, but the user may still choose it.
    pub preference: Vec<Preference>,
    /// Combinations that were seen computing correctly on real hardware. Others are judged
    /// by the same rules but carry a note that nobody has checked them yet.
    pub verified: Vec<VerifiedRoute>,
}

/// How one graphics interface is treated on one system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRule {
    /// The system.
    pub os: Os,
    /// The interface.
    pub backend: Backend,
    /// How it is treated.
    pub status: RouteStatus,
}

/// How a graphics interface is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum RouteStatus {
    /// The engine computes through it.
    Allowed,
    /// The engine can compute through it, with a restriction.
    Limited {
        /// The restriction.
        why: LimitReason,
    },
    /// The engine does not compute through it.
    Blocked {
        /// Why not.
        why: BlockReason,
    },
}

/// Why an interface is only of limited use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitReason {
    /// The engine takes it only when the preferred interface is missing; it is slower or
    /// offers less.
    Fallback,
}

/// Why an interface is blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    /// Training through it gave wrong results (losses that were not a number) on Intel
    /// built-in graphics.
    WrongResultsObserved,
    /// The engine does not use it on this system.
    NotUsedByEngine,
}

/// How software renderers (graphics adapters that compute on the processor) are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoftwareRule {
    /// Usable with a restriction: for tests only, never as the standard device.
    TestsOnly,
    /// Not usable.
    Refused,
}

/// What a graphics adapter must offer. The defaults are the checks of the engine runtime
/// (`cubecl-wgpu` 0.11.4, `runtime.rs`): compute support and at least two storage
/// buffers per shader stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredCapabilities {
    /// Compute shaders must be available.
    pub compute_shaders: bool,
    /// The least number of storage buffers per shader stage.
    pub min_storage_buffers_per_shader_stage: u32,
    /// The least number of invocations of one compute workgroup.
    pub min_compute_invocations_per_workgroup: u32,
}

/// A kind of device the standard device can be taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preference {
    /// A graphics card of its own.
    DiscreteGpu,
    /// Graphics built into the processor.
    IntegratedGpu,
    /// The graphics adapter of a virtual machine.
    VirtualGpu,
    /// The processor.
    Processor,
}

impl Preference {
    /// The preference a graphics adapter of `kind` falls under, if any.
    pub fn of_graphics(kind: GraphicsKind) -> Option<Self> {
        match kind {
            GraphicsKind::Discrete => Some(Self::DiscreteGpu),
            GraphicsKind::Integrated => Some(Self::IntegratedGpu),
            GraphicsKind::Virtual => Some(Self::VirtualGpu),
            GraphicsKind::Software | GraphicsKind::Other => None,
        }
    }
}

/// A combination of system, interface, maker and kind that was seen computing correctly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedRoute {
    /// The system.
    pub os: Os,
    /// The interface.
    pub backend: Backend,
    /// The maker.
    pub vendor: Vendor,
    /// The kind of adapter.
    pub kind: GraphicsKind,
}

/// One difference between two sets of rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleChange {
    /// An interface is treated differently on a system; `None` means not listed.
    Route {
        /// The system.
        os: Os,
        /// The interface.
        backend: Backend,
        /// The status in the defaults.
        default: Option<RouteStatus>,
        /// The status now.
        now: Option<RouteStatus>,
    },
    /// Software renderers are treated differently.
    SoftwareAdapters {
        /// The rule in the defaults.
        default: SoftwareRule,
        /// The rule now.
        now: SoftwareRule,
    },
    /// The required capabilities differ.
    Required {
        /// The requirements in the defaults.
        default: RequiredCapabilities,
        /// The requirements now.
        now: RequiredCapabilities,
    },
    /// The order of preference differs.
    Preference {
        /// The order in the defaults.
        default: Vec<Preference>,
        /// The order now.
        now: Vec<Preference>,
    },
    /// The list of verified combinations differs.
    Verified,
}

impl Rules {
    /// The rules for the engine as it is today.
    ///
    /// - Windows: Vulkan only. Direct3D 12 is blocked because training through it gave
    ///   wrong results on Intel built-in graphics; the engine opens graphics cards on
    ///   Windows through Vulkan only.
    /// - Linux: Vulkan, and OpenGL as a fallback. Not checked on real hardware.
    /// - macOS: Metal. Not checked on real hardware.
    /// - Software renderers: for tests only.
    /// - Standard device: a graphics card of its own, then built-in graphics, then the
    ///   processor. For very small models the processor was faster in a measurement;
    ///   a user who trains such models can put the processor first.
    /// - Verified: Windows, Vulkan, Intel built-in graphics (Intel Arc 140T).
    pub fn engine_defaults() -> Self {
        let rule = |os, backend, status| RouteRule {
            os,
            backend,
            status,
        };
        Self {
            schema_version: RULES_SCHEMA_VERSION,
            routes: vec![
                rule(Os::Windows, Backend::Vulkan, RouteStatus::Allowed),
                rule(
                    Os::Windows,
                    Backend::Dx12,
                    RouteStatus::Blocked {
                        why: BlockReason::WrongResultsObserved,
                    },
                ),
                rule(Os::Linux, Backend::Vulkan, RouteStatus::Allowed),
                rule(
                    Os::Linux,
                    Backend::Gl,
                    RouteStatus::Limited {
                        why: LimitReason::Fallback,
                    },
                ),
                rule(Os::Macos, Backend::Metal, RouteStatus::Allowed),
            ],
            software_adapters: SoftwareRule::TestsOnly,
            required: RequiredCapabilities {
                compute_shaders: true,
                min_storage_buffers_per_shader_stage: 2,
                min_compute_invocations_per_workgroup: 1,
            },
            preference: vec![
                Preference::DiscreteGpu,
                Preference::IntegratedGpu,
                Preference::Processor,
            ],
            verified: vec![VerifiedRoute {
                os: Os::Windows,
                backend: Backend::Vulkan,
                vendor: Vendor::Intel,
                kind: GraphicsKind::Integrated,
            }],
        }
    }

    /// The status of `backend` on `os`: the first matching rule, or `None` if not listed.
    pub fn route_status(&self, os: Os, backend: Backend) -> Option<RouteStatus> {
        self.routes
            .iter()
            .find(|rule| rule.os == os && rule.backend == backend)
            .map(|rule| rule.status)
    }

    /// Where `backend` stands among the listed interfaces of `os`; earlier is better.
    pub(crate) fn route_rank(&self, os: Os, backend: Backend) -> usize {
        self.routes
            .iter()
            .filter(|rule| rule.os == os)
            .position(|rule| rule.backend == backend)
            .unwrap_or(usize::MAX)
    }

    /// Every difference of these rules from `defaults`.
    pub fn changes_from(&self, defaults: &Rules) -> Vec<RuleChange> {
        let mut changes = Vec::new();
        let mut keys: Vec<(Os, Backend)> = defaults
            .routes
            .iter()
            .chain(&self.routes)
            .map(|rule| (rule.os, rule.backend))
            .collect();
        keys.sort();
        keys.dedup();
        for (os, backend) in keys {
            let default = defaults.route_status(os, backend);
            let now = self.route_status(os, backend);
            if default != now {
                changes.push(RuleChange::Route {
                    os,
                    backend,
                    default,
                    now,
                });
            }
        }
        if self.software_adapters != defaults.software_adapters {
            changes.push(RuleChange::SoftwareAdapters {
                default: defaults.software_adapters,
                now: self.software_adapters,
            });
        }
        if self.required != defaults.required {
            changes.push(RuleChange::Required {
                default: defaults.required,
                now: self.required,
            });
        }
        if self.preference != defaults.preference {
            changes.push(RuleChange::Preference {
                default: defaults.preference.clone(),
                now: self.preference.clone(),
            });
        }
        if self.verified != defaults.verified {
            changes.push(RuleChange::Verified);
        }
        changes
    }

    /// Reads rules from JSON. Unknown fields are refused, and so are rules that name one
    /// interface twice for a system: only the first would count, and the second would be
    /// ignored without a word.
    ///
    /// # Errors
    ///
    /// [`DevicesError::UnsupportedSchemaVersion`] for another schema version and
    /// [`DevicesError::Json`] for anything that is not a set of rules.
    pub fn from_json(text: &str) -> Result<Self, DevicesError> {
        let rules: Self =
            crate::json::read(text, "rules", RULES_SCHEMA_VERSION..=RULES_SCHEMA_VERSION)?;
        for (position, rule) in rules.routes.iter().enumerate() {
            let twice = rules.routes[..position]
                .iter()
                .any(|earlier| earlier.os == rule.os && earlier.backend == rule.backend);
            if twice {
                return Err(DevicesError::Json {
                    what: "rules",
                    detail: format!(
                        "the rule for {:?} on {:?} is given twice",
                        rule.backend, rule.os
                    ),
                });
            }
        }
        Ok(rules)
    }

    /// Writes the rules as indented JSON.
    ///
    /// # Errors
    ///
    /// [`DevicesError::NotWritable`] if the value cannot be written.
    pub fn to_json(&self) -> Result<String, DevicesError> {
        crate::json::write(self)
    }
}
