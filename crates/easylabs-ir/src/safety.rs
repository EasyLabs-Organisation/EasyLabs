//! Safety profiles: how much a project may use.
//!
//! No bound is built into the code that enforces it. Every bound is a field of [`Limits`],
//! and the values come from a [`SafetyProfile`] and the machine it runs on. Which profile
//! applies to a project folder is decided by [`EffectiveProfile`](crate::EffectiveProfile),
//! not by the folder.

use crate::GraphLimits;
use serde::{Deserialize, Serialize};

/// What is known about the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hardware {
    /// The main memory of the machine in MiB.
    pub memory_mib: u64,
}

/// The cap on the worker process. It bounds main memory and processor time, not graphics
/// memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerLimits {
    /// The share of the whole machine's processor time the worker may use, 1 to 100.
    pub cpu_percent: u8,
    /// The memory the worker may commit, in MiB, at least 1.
    pub memory_mib: u32,
}

/// How long and how large a training run may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingLimits {
    /// The largest number of training steps of one run.
    pub max_steps: u64,
    /// The largest batch size.
    pub max_batch: u32,
    /// The largest number of trainable numbers of a model.
    pub max_parameters: u64,
}

/// How large a formula may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormulaLimits {
    /// The largest length of the source text in bytes.
    pub max_source_bytes: usize,
    /// The largest number of nodes of the parsed expression.
    pub max_nodes: usize,
    /// The largest distance from zero of a number a formula states, as a literal or as a
    /// parameter value. A divisor has to be at least the reciprocal of this away from zero,
    /// so one bound keeps both very large products and very large quotients out.
    pub max_constant: u32,
}

/// How large the files of a project folder may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileLimits {
    /// The largest size in bytes of a file that is read as a whole.
    pub max_file_bytes: u64,
    /// The largest size in bytes of a file that is read piece by piece and checked against
    /// its checksum: a split of a dataset, a file of a model, a checkpoint.
    pub max_streamed_bytes: u64,
    /// The largest number of entries of a list in a file: models, files of a model, splits
    /// of a dataset, block sources of a run.
    pub max_entries: usize,
}

/// Every bound of a project, in one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// How large a graph may be.
    pub graph: GraphLimits,
    /// The cap on the worker process.
    pub worker: WorkerLimits,
    /// How long and how large a training run may be.
    pub training: TrainingLimits,
    /// How large a formula may be.
    pub formula: FormulaLimits,
    /// How large the files of the project folder may be.
    pub files: FileLimits,
}

/// How much a project may use.
///
/// A project asks for a profile in `easylabs.toml` ([`RequestedProfile`](crate::RequestedProfile));
/// which one applies is decided by [`EffectiveProfile::decide`](crate::EffectiveProfile::decide)
/// with the approval of the user. Do not take the limits of a profile read from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SafetyProfile {
    /// Small budgets that do not grow with the machine. The profile of a new project.
    #[default]
    Learning,
    /// Budgets that follow the machine and leave room for everything else running on it.
    Standard,
    /// No budget beyond the machine itself. A run needs an explicit confirmation, which its
    /// manifest records.
    Free,
}

impl Limits {
    /// These limits with no more of what follows the memory of the machine than `here` allows:
    /// the memory of the worker and the trainable numbers.
    ///
    /// A run that was started on a machine with more memory goes on with them on one with less.
    /// They bound what may be computed and change no number of it. Everything else stays as it
    /// is, so that a run of a freer profile is still over the limits of a stricter one.
    pub fn with_the_memory_of(mut self, here: &Self) -> Self {
        self.worker.memory_mib = self.worker.memory_mib.min(here.worker.memory_mib);
        self.training.max_parameters = self
            .training
            .max_parameters
            .min(here.training.max_parameters);
        self
    }
}

/// Bytes of worker memory the standard profile sets aside per trainable number: the number
/// itself, its gradient and two moments of an optimizer, each a 4-byte float.
const BYTES_PER_PARAMETER: u64 = 16;

const BYTES_PER_MIB: u64 = 1024 * 1024;

/// The budgets of the learning profile, apart from the worker's memory.
const LEARNING: Limits = Limits {
    graph: GraphLimits {
        max_nodes: 64,
        max_inputs_per_node: 8,
        max_params_per_node: 16,
        max_outputs: 8,
        max_identifier_bytes: 64,
        max_text_bytes: 8_192,
    },
    worker: WorkerLimits {
        cpu_percent: 50,
        memory_mib: 4_096,
    },
    training: TrainingLimits {
        max_steps: 2_000,
        max_batch: 64,
        max_parameters: 2_000_000,
    },
    formula: FormulaLimits {
        max_source_bytes: 2_000,
        max_nodes: 200,
        max_constant: 1_000_000,
    },
    files: FileLimits {
        max_file_bytes: BYTES_PER_MIB,
        max_streamed_bytes: 1_024 * BYTES_PER_MIB,
        max_entries: 64,
    },
};

/// The budgets of the standard profile, apart from those that follow the machine.
const STANDARD: Limits = Limits {
    graph: GraphLimits {
        max_nodes: 4_096,
        max_inputs_per_node: 64,
        max_params_per_node: 64,
        max_outputs: 64,
        max_identifier_bytes: 128,
        max_text_bytes: 65_536,
    },
    worker: WorkerLimits {
        cpu_percent: 75,
        memory_mib: LEARNING.worker.memory_mib,
    },
    training: TrainingLimits {
        max_steps: 10_000_000,
        max_batch: 4_096,
        max_parameters: LEARNING.training.max_parameters,
    },
    formula: FormulaLimits {
        max_source_bytes: 65_536,
        max_nodes: 10_000,
        max_constant: 1_000_000_000,
    },
    files: FileLimits {
        max_file_bytes: 64 * BYTES_PER_MIB,
        max_streamed_bytes: 64 * 1_024 * BYTES_PER_MIB,
        max_entries: 4_096,
    },
};

/// The free profile: every count is as large as its type allows.
const FREE: Limits = Limits {
    graph: GraphLimits {
        max_nodes: usize::MAX,
        max_inputs_per_node: usize::MAX,
        max_params_per_node: usize::MAX,
        max_outputs: usize::MAX,
        max_identifier_bytes: usize::MAX,
        max_text_bytes: usize::MAX,
    },
    worker: WorkerLimits {
        cpu_percent: 100,
        memory_mib: u32::MAX,
    },
    training: TrainingLimits {
        max_steps: u64::MAX,
        max_batch: u32::MAX,
        max_parameters: u64::MAX,
    },
    formula: FormulaLimits {
        max_source_bytes: usize::MAX,
        max_nodes: usize::MAX,
        max_constant: u32::MAX,
    },
    files: FileLimits {
        max_file_bytes: u64::MAX,
        max_streamed_bytes: u64::MAX,
        max_entries: usize::MAX,
    },
};

/// A memory size in MiB as a worker limit: at least 1, at most what the field holds.
fn worker_memory(memory_mib: u64) -> u32 {
    u32::try_from(memory_mib).unwrap_or(u32::MAX).max(1)
}

impl SafetyProfile {
    /// Whether a run in this profile needs an explicit confirmation by the user.
    pub fn requires_confirmation(&self) -> bool {
        matches!(self, Self::Free)
    }

    /// The bounds of this profile on a machine with `hardware`.
    ///
    /// The worker's memory is a quarter of the machine's in the learning profile (at most
    /// 4096 MiB), half in the standard profile and all of it in the free profile. The
    /// standard profile allows as many trainable numbers as fit the worker's memory at 16
    /// bytes each. A freer profile never allows less than a stricter one.
    pub fn limits(&self, hardware: &Hardware) -> Limits {
        let learning_memory =
            worker_memory((hardware.memory_mib / 4).min(u64::from(LEARNING.worker.memory_mib)));
        match self {
            Self::Learning => Limits {
                worker: WorkerLimits {
                    memory_mib: learning_memory,
                    ..LEARNING.worker
                },
                ..LEARNING
            },
            Self::Standard => {
                let memory_mib = worker_memory(hardware.memory_mib / 2).max(learning_memory);
                let fitting =
                    u64::from(memory_mib).saturating_mul(BYTES_PER_MIB / BYTES_PER_PARAMETER);
                Limits {
                    worker: WorkerLimits {
                        memory_mib,
                        ..STANDARD.worker
                    },
                    training: TrainingLimits {
                        max_parameters: fitting.max(STANDARD.training.max_parameters),
                        ..STANDARD.training
                    },
                    ..STANDARD
                }
            }
            Self::Free => Limits {
                worker: WorkerLimits {
                    memory_mib: worker_memory(hardware.memory_mib),
                    ..FREE.worker
                },
                ..FREE
            },
        }
    }
}
