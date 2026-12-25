//! Device detection for EasyLabs: what the computer holds, what of it EasyLabs can compute
//! on, and whether a planned run fits.
//!
//! - **Detect.** [`detect`] runs [`Probe`]s, each on a thread of its own with a time
//!   limit of the caller, and collects an [`Inventory`]: processor, main memory, every
//!   graphics adapter with each interface it was reached through (Vulkan, Direct3D 12,
//!   Metal, OpenGL) or listed by the operating system alone, and compute accelerators
//!   such as NPUs. What a probe could not look at is listed as undetermined, not as
//!   absent. A probe that fails, panics or hangs is recorded, never fatal.
//!   [`probes::default_probes`] lists the probes this crate ships;
//!   [`probes::isolated_probes`] keeps a graphics driver that crashes from ending the
//!   program.
//! - **Judge.** [`assess`] decides for each device whether EasyLabs can compute on it
//!   (yes, limited, no, with every reason as data) and recommends the standard device.
//!   The [`Rules`] behind it are data: they can be shown, stored and changed.
//! - **Choose.** [`select`] keeps the choice of the user, also against the
//!   recommendation, and attaches every concern as a [`SelectionWarning`]. A choice kept for
//!   later detections is a [`KeptChoice`], which finds its device again by what it is.
//! - **Fit.** [`estimate()`] gives a rough memory estimate of a [`RunPlan`] as a range,
//!   and [`check_fit`] holds it against a device: fits, tight, does not fit or unknown,
//!   with what could be changed.
//! - **Components.** [`hardware_profile`] fills the profile that
//!   `easylabs-components` checks catalog entries against.
//!
//! The programs do not use "Choose" and "Fit" yet: a run computes on the card the graphics
//! interface prefers, and nobody is told beforehand whether it fits.
//!
//! Honesty comes before completeness: a device EasyLabs cannot compute on (an NPU, or a
//! graphics adapter that no interface reaches) is reported as found and not usable, is
//! never offered as a way to run a model, and its memory never counts. Nothing is guessed
//! from product names. An amount nobody reported is [`Memory::Unknown`].
//!
//! Errors and reasons carry stable codes `EL-DEVICES-<NNN>` through their `code()`
//! method.
//!
//! ```
//! use easylabs_devices::{DetectOptions, Rules, assess, detect, probes::ProcessorProbe};
//! use std::time::Duration;
//!
//! let inventory = detect(
//!     vec![Box::new(ProcessorProbe)],
//!     &DetectOptions { probe_timeout: Duration::from_secs(5) },
//! );
//! let assessment = assess(&inventory, &Rules::engine_defaults());
//! assert_eq!(assessment.recommendation.device, easylabs_devices::DeviceRef::Processor);
//! ```

mod assess;
mod error;
pub mod estimate;
mod fit;
mod json;
mod merge;
mod model;
mod plausible;
mod probe;
pub mod probes;
mod profile;
mod rules;
mod selection;
mod verdict;
mod watch;

pub use assess::assess;
pub use error::{DevicesError, ProbeError};
pub use estimate::{
    DType, EstimateNature, MemoryEstimate, MissingInput, Mode, ModelShape, Optimizer, RunPlan,
    estimate,
};
pub use fit::{Capacity, FitHint, FitOutcome, FitPolicy, FitReport, check_fit};
pub use merge::{assemble, group_adapters};
pub use model::{
    Accelerator, AcceleratorKind, Backend, Capabilities, Cpu, DeviceStatus, Discovery,
    GraphicsDevice, GraphicsKind, INVENTORY_OLDEST_SCHEMA_VERSION, INVENTORY_SCHEMA_VERSION,
    InstructionSets, Inventory, Memory, Pairing, ProbeKind, ProbeOutcome, ProbeReport, Route,
    SystemListing, SystemMemory, SystemPart, Undetermined, Vendor,
};
pub use probe::{
    AcceleratorSighting, AdapterSighting, DetectOptions, Findings, ListedAdapter, Probe, detect,
    detect_until,
};
pub use profile::hardware_profile;
pub use rules::{
    BlockReason, LimitReason, Preference, RULES_SCHEMA_VERSION, RequiredCapabilities, RouteRule,
    RouteStatus, RuleChange, Rules, SoftwareRule, VerifiedRoute,
};
pub use selection::{
    Choice, DeviceIdentity, KeptChoice, SelectedBy, Selection, SelectionWarning, select,
    select_kept,
};
pub use verdict::{
    Assessment, DeviceRef, Note, ProbeProblem, Reason, RecommendReason, Recommendation,
    RouteVerdict, Usability, Verdict,
};
