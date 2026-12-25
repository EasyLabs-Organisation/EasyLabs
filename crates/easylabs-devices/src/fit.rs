//! Whether a planned run fits a device, and what could be changed so that it does.
//!
//! The estimate of [`crate::estimate()`] is held against the memory of the device:
//!
//! - **fits**: the upper bound is at most `comfortable_percent` of the memory, the memory
//!   is known and the rules judge the device usable;
//! - **does not fit**: even the lower bound is more than the memory, or more than a sure
//!   upper bound of it;
//! - **tight**: in between, on a usable device;
//! - **unknown**: everything else: the memory of the device is unknown, the estimate has no
//!   upper bound, or the rules judge the device unusable.
//!
//! The memory of a device is its own memory where it is known. For the processor it is
//! the free main memory. Where that is unknown (for the processor, and for built-in
//! graphics and software renderers, which take their memory from main memory), the total
//! main memory is only a sure upper bound: a run whose lower bound exceeds it does not
//! fit; otherwise the outcome stays unknown. The total never counts as free.

use crate::DevicesError;
use crate::estimate::{DType, MemoryEstimate, Mode, Optimizer, RunPlan, estimate};
use crate::model::{GraphicsKind, Inventory, Memory};
use crate::verdict::{Assessment, DeviceRef, Usability, Verdict};
use serde::{Deserialize, Serialize};

/// How much of the memory a run may take and still count as fitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitPolicy {
    /// The share of the memory, from 1 to 100 percent. There is no built-in value: the
    /// caller takes it from the safety profile.
    pub comfortable_percent: u8,
}

/// What the memory of a device is compared against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "basis", rename_all = "snake_case", deny_unknown_fields)]
pub enum Capacity {
    /// The own memory of the device.
    DeviceMemory {
        /// Where the amount comes from.
        memory: Memory,
    },
    /// The free main memory, for the processor.
    AvailableMainMemory {
        /// Where the amount comes from.
        memory: Memory,
    },
    /// Unknown, but at most the total main memory: built-in graphics or a software
    /// renderer, and the processor when the free main memory is unknown.
    ///
    /// Reports written when this basis was called `total_main_memory` (for the processor
    /// only, and wrongly counted as free) are read as this basis.
    #[serde(alias = "total_main_memory")]
    AtMostMainMemory {
        /// The total main memory.
        memory: Memory,
    },
    /// Unknown.
    Unknown,
}

impl Capacity {
    /// The memory of `device` in `inventory`.
    ///
    /// # Errors
    ///
    /// [`DevicesError::UnknownDevice`] if the inventory does not hold it.
    pub fn of(inventory: &Inventory, device: &DeviceRef) -> Result<Self, DevicesError> {
        let main = inventory.memory;
        let unknown = || DevicesError::UnknownDevice {
            device: device.to_string(),
        };
        Ok(match device {
            DeviceRef::Processor => match (main.available, main.total) {
                (Memory::Unknown, Memory::Unknown) => Self::Unknown,
                (Memory::Unknown, total) => Self::AtMostMainMemory { memory: total },
                (available, _) => Self::AvailableMainMemory { memory: available },
            },
            DeviceRef::Graphics { id } => {
                let found = inventory.graphics_device(id).ok_or_else(unknown)?;
                let shares_main = matches!(
                    found.kind,
                    GraphicsKind::Integrated | GraphicsKind::Software
                );
                match found.memory {
                    Memory::Unknown if shares_main && main.total != Memory::Unknown => {
                        Self::AtMostMainMemory { memory: main.total }
                    }
                    Memory::Unknown => Self::Unknown,
                    memory => Self::DeviceMemory { memory },
                }
            }
            DeviceRef::Accelerator { id } => {
                inventory.accelerator(id).ok_or_else(unknown)?;
                Self::Unknown
            }
        })
    }

    /// The bytes known to be available, if any.
    pub fn known_bytes(&self) -> Option<u64> {
        match self {
            Self::DeviceMemory { memory } | Self::AvailableMainMemory { memory } => memory.bytes(),
            Self::AtMostMainMemory { .. } | Self::Unknown => None,
        }
    }

    /// A sure upper bound of the bytes, if any.
    pub fn upper_bound(&self) -> Option<u64> {
        match self {
            Self::AtMostMainMemory { memory } => memory.bytes(),
            _ => self.known_bytes(),
        }
    }
}

/// Whether a run fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitOutcome {
    /// It fits with room to spare.
    Fits,
    /// It may or may not fit.
    Tight,
    /// It does not fit.
    DoesNotFit,
    /// It cannot be said; see the hints.
    Unknown,
}

/// A change that would make the run fit, or a note on what is missing. Each hint has a
/// stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "hint", rename_all = "snake_case", deny_unknown_fields)]
pub enum FitHint {
    /// The largest batch with which the run fits.
    SmallerBatch {
        /// The batch.
        batch: u32,
    },
    /// The longest context with which the run fits.
    ShorterContext {
        /// The context length.
        context: u32,
    },
    /// A 16-bit data type that the device reports it computes in and with which the run
    /// fits: `f16` on a graphics device with 16-bit shaders. Not given for the processor or
    /// an accelerator: nothing reports how they compute in 16 bits.
    LowerPrecision {
        /// The data type.
        dtype: DType,
    },
    /// An optimizer with less state with which the run fits.
    LighterOptimizer {
        /// The optimizer.
        optimizer: Optimizer,
    },
    /// Another device, fully usable by the rules, on which the run fits.
    OtherDevice {
        /// The device.
        device: DeviceRef,
    },
    /// No single change of batch, context, precision, optimizer or device is enough.
    NoSingleChangeSuffices,
    /// The model shape is missing, so the estimate has no upper bound.
    GiveModelShape,
    /// The memory of the device is unknown.
    DeviceMemoryUnknown,
    /// The rules judge the device unusable: whether the run would fit its memory says
    /// nothing about whether it can run there.
    DeviceNotUsable,
    /// The rules judge the device usable only with a restriction (a fallback interface, or a
    /// software renderer for tests): the outcome says whether the run fits its memory, not
    /// that the device is fit for the run.
    DeviceLimited,
}

impl FitHint {
    /// The stable code of this hint.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SmallerBatch { .. } => "EL-DEVICES-401",
            Self::ShorterContext { .. } => "EL-DEVICES-402",
            Self::LowerPrecision { .. } => "EL-DEVICES-403",
            Self::LighterOptimizer { .. } => "EL-DEVICES-404",
            Self::OtherDevice { .. } => "EL-DEVICES-405",
            Self::NoSingleChangeSuffices => "EL-DEVICES-406",
            Self::GiveModelShape => "EL-DEVICES-407",
            Self::DeviceMemoryUnknown => "EL-DEVICES-408",
            Self::DeviceNotUsable => "EL-DEVICES-409",
            Self::DeviceLimited => "EL-DEVICES-410",
        }
    }
}

/// Whether a run fits a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitReport {
    /// The device.
    pub device: DeviceRef,
    /// What the estimate was held against.
    pub capacity: Capacity,
    /// The estimate. It is a rough estimate, not a measurement.
    pub estimate: MemoryEstimate,
    /// The outcome.
    pub outcome: FitOutcome,
    /// What could be changed, or what is missing.
    pub hints: Vec<FitHint>,
}

/// Holds the estimate of `plan` against the memory of `device`.
///
/// The run fits only where the memory is known and `assessment` judges the device usable.
/// Hints are given for a tight or failing fit and for an unusable device, each naming one
/// change that alone makes the run fit; other devices are taken from those `assessment`
/// judges fully usable. [`FitHint::NoSingleChangeSuffices`] is given only where every change
/// could be judged: with a known memory and a model shape.
///
/// # Errors
///
/// [`DevicesError::InvalidInput`] for a policy outside 1 to 100 percent or an invalid
/// plan, [`DevicesError::UnknownDevice`] if the inventory or the assessment does not hold
/// `device`, and [`DevicesError::EstimateOverflow`].
pub fn check_fit(
    inventory: &Inventory,
    assessment: &Assessment,
    plan: &RunPlan,
    device: &DeviceRef,
    policy: FitPolicy,
) -> Result<FitReport, DevicesError> {
    if !(1..=100).contains(&policy.comfortable_percent) {
        return Err(DevicesError::InvalidInput {
            field: "comfortable_percent",
            reason: "must be from 1 to 100",
        });
    }
    let capacity = Capacity::of(inventory, device)?;
    let verdict = assessment
        .verdict(device)
        .ok_or_else(|| DevicesError::UnknownDevice {
            device: device.to_string(),
        })?;
    let usable = verdict.usability != Usability::No;
    let estimate = estimate(plan)?;
    let by_memory = judge(&estimate, &capacity, policy);
    let outcome = match by_memory {
        FitOutcome::DoesNotFit => FitOutcome::DoesNotFit,
        _ if !usable => FitOutcome::Unknown,
        other => other,
    };
    let mut hints = Vec::new();
    if estimate.high_bytes.is_none() {
        hints.push(FitHint::GiveModelShape);
    }
    if capacity.known_bytes().is_none() {
        hints.push(FitHint::DeviceMemoryUnknown);
    }
    if !usable {
        hints.push(FitHint::DeviceNotUsable);
    }
    if verdict.usability == Usability::Limited {
        hints.push(FitHint::DeviceLimited);
    }
    let short = matches!(by_memory, FitOutcome::Tight | FitOutcome::DoesNotFit);
    if short || !usable {
        // Changes of the plan are judged only where the plan and the memory allow it.
        let mut every_change_judged = false;
        if let Some(bytes) = capacity.known_bytes()
            && usable
            && short
            && plan.shape.is_some()
        {
            let lower = sixteen_bits(inventory, verdict);
            hints.extend(changes(plan, bytes, policy, lower)?);
            every_change_judged = true;
        }
        for verdict in &assessment.verdicts {
            // A device usable only with a restriction is no way out to offer.
            if &verdict.device == device || verdict.usability != Usability::Yes {
                continue;
            }
            let other = Capacity::of(inventory, &verdict.device)?;
            if judge(&estimate, &other, policy) == FitOutcome::Fits {
                hints.push(FitHint::OtherDevice {
                    device: verdict.device.clone(),
                });
            }
        }
        let changed = hints.iter().any(|hint| {
            !matches!(
                hint,
                FitHint::GiveModelShape
                    | FitHint::DeviceMemoryUnknown
                    | FitHint::DeviceNotUsable
                    | FitHint::DeviceLimited
            )
        });
        if every_change_judged && !changed {
            hints.push(FitHint::NoSingleChangeSuffices);
        }
    }
    Ok(FitReport {
        device: device.clone(),
        capacity,
        estimate,
        outcome,
        hints,
    })
}

/// The outcome of `estimate` against `capacity`.
fn judge(estimate: &MemoryEstimate, capacity: &Capacity, policy: FitPolicy) -> FitOutcome {
    if let Some(bound) = capacity.upper_bound()
        && estimate.low_bytes > bound
    {
        return FitOutcome::DoesNotFit;
    }
    match (capacity.known_bytes(), estimate.high_bytes) {
        (Some(bytes), Some(high)) if fits(high, bytes, policy) => FitOutcome::Fits,
        (Some(_), Some(_)) => FitOutcome::Tight,
        _ => FitOutcome::Unknown,
    }
}

/// Whether `high` bytes stay within the comfortable share of `bytes`.
fn fits(high: u64, bytes: u64, policy: FitPolicy) -> bool {
    u128::from(high) * 100 <= u128::from(bytes) * u128::from(policy.comfortable_percent)
}

/// Whether `plan` fits `bytes` comfortably by its upper bound.
fn plan_fits(plan: &RunPlan, bytes: u64, policy: FitPolicy) -> Result<bool, DevicesError> {
    Ok(estimate(plan)?
        .high_bytes
        .is_some_and(|high| fits(high, bytes, policy)))
}

/// The largest value in `1..current` for which `with` makes the plan fit, if any. The
/// estimate grows with batch and context, so a binary search finds it.
fn largest_fitting(
    current: u32,
    bytes: u64,
    policy: FitPolicy,
    with: impl Fn(u32) -> RunPlan,
) -> Result<Option<u32>, DevicesError> {
    if current <= 1 || !plan_fits(&with(1), bytes, policy)? {
        return Ok(None);
    }
    let (mut good, mut bad) = (1_u32, current);
    while bad - good > 1 {
        let middle = good + (bad - good) / 2;
        if plan_fits(&with(middle), bytes, policy)? {
            good = middle;
        } else {
            bad = middle;
        }
    }
    Ok(Some(good))
}

/// The 16-bit data type the device of `verdict` computes in, if it reports one: `f16` for a
/// graphics device whose route for the engine offers 16-bit shaders. WebGPU has no `bf16`,
/// and nothing reports how the processor or an accelerator computes in 16 bits.
fn sixteen_bits(inventory: &Inventory, verdict: &Verdict) -> Option<DType> {
    let DeviceRef::Graphics { id } = &verdict.device else {
        return None;
    };
    let route = inventory
        .graphics_device(id)?
        .route(verdict.best_backend?)?;
    route.capabilities.shader_f16.then_some(DType::F16)
}

/// Single changes of the plan with which it fits `bytes`; `lower` is the 16-bit data type
/// the device offers, if any.
fn changes(
    plan: &RunPlan,
    bytes: u64,
    policy: FitPolicy,
    lower: Option<DType>,
) -> Result<Vec<FitHint>, DevicesError> {
    let mut hints = Vec::new();
    if plan.shape.is_none() {
        return Ok(hints);
    }
    if let Some(batch) = largest_fitting(plan.batch, bytes, policy, |batch| RunPlan {
        batch,
        ..*plan
    })? {
        hints.push(FitHint::SmallerBatch { batch });
    }
    if let Some(context) = largest_fitting(plan.context, bytes, policy, |context| RunPlan {
        context,
        ..*plan
    })? {
        hints.push(FitHint::ShorterContext { context });
    }
    if let Some(dtype) = lower.filter(|_| plan.dtype == DType::F32) {
        let lower = RunPlan { dtype, ..*plan };
        if plan_fits(&lower, bytes, policy)? {
            hints.push(FitHint::LowerPrecision { dtype });
        }
    }
    if let Mode::Training { optimizer } = plan.mode {
        for lighter in [Optimizer::SgdMomentum, Optimizer::Sgd] {
            if lighter.state_values() >= optimizer.state_values() {
                continue;
            }
            let plan = RunPlan {
                mode: Mode::Training { optimizer: lighter },
                ..*plan
            };
            if plan_fits(&plan, bytes, policy)? {
                hints.push(FitHint::LighterOptimizer { optimizer: lighter });
                break;
            }
        }
    }
    Ok(hints)
}
