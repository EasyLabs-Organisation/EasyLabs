//! The compute engine of EasyLabs.
//!
//! This crate is the one place where EasyLabs meets a library that computes: it
//! implements the interfaces of `easylabs-api` with [Burn](https://burn.dev). No other
//! crate names Burn, so the library can be replaced without touching anything else.
//!
//! # The parts
//!
//! - [`BurnEngine`] implements [`Engine`](easylabs_api::Engine): it checks a graph against
//!   a registry, prepares a [`Session`](easylabs_api::Session) on the processor or a
//!   graphics card, and that session trains, evaluates, saves and loads.
//! - [`BurnEngine::ops`] hands out the engine's tensor operations on their own, for the
//!   acceptance check of a block.
//! - [`register_standard_blocks`] adds the blocks every installation has. They are written
//!   against [`Ops`](easylabs_api::Ops) alone, like the blocks a user writes.
//! - [`LlamaShape`] builds the graph of a model built like Llama, such as SmolLM2, from
//!   the standard blocks, and the plan that puts its published weights into it.
//!
//! # Devices
//!
//! The processor is always there, and runs on it repeat bit for bit. A graphics card is
//! reached through Vulkan on Windows; DirectX 12 is not offered, because on the card it was
//! tried on (an Intel Arc 140T) some runs ended with losses that were not a number. A run
//! that asks for a card the machine does not have gets an error that says so and that the
//! processor can be used instead.
//!
//! # What repeats
//!
//! Starting values and random numbers come from generators that are named after the node
//! or block that uses them and seeded from the seed of the run. A run therefore does not
//! depend on the order of the nodes in the graph file, and a session that is saved and
//! loaded continues exactly where it stopped.
//!
//! # Checkpoints
//!
//! A checkpoint is a safetensors file with the weights, what every block keeps (the state
//! of the optimizer among it), the position of every stream of random numbers, the number
//! of steps done and the number of steps the run was planned for. It continues only a
//! session for the same graph, recipe, batch types, seed and number of steps, and for the
//! same blocks: the same parameters and defaults and the same text of every formula or
//! script; the device may differ. What it holds besides the weights is checked against
//! what the blocks of the session keep, and the bytes a session reads are hashed once more
//! against the checksum the file was checked with. Its size is held to its own limit
//! ([`BurnEngine::with_checkpoint_limit`]), which a session checks before it starts and
//! after every step, so that every checkpoint it writes can be loaded again. A checkpoint
//! that an earlier revision of the standard blocks wrote is refused as such; whoever takes
//! only its weights learns the revision from [`checkpoint_origin`].
//!
//! # Errors
//!
//! Every error is an [`EngineError`](easylabs_api::EngineError) with its stable code
//! `EL-API-<NNN>`. Where the engine knows more, the message ends with the code of a
//! [`CheckpointError`], a [`DeviceError`], a [`RunError`], a [`ParameterError`], an
//! [`AdapterError`] or a [`PreferenceError`] in parentheses, `EL-ENGINE-<NNN>`.
//!
//! # Weights from outside and frozen tensors
//!
//! Before its first step, a session takes the weights of a published model through
//! [`Session::load_weights`](easylabs_api::Session::load_weights): every name, shape and
//! type is checked and the plan has to cover every trainable tensor and use every tensor
//! of the source before a single number is read, a matrix stored as `[outputs, inputs]` is
//! transposed on the way in, and the trainable tensors change only when all of them have
//! arrived. Also before its first step, [`Session::freeze`](easylabs_api::Session::freeze)
//! freezes trainable tensors: no step changes them, the optimizer neither sees them nor
//! keeps state for them, and a checkpoint continues only a session with the same tensors
//! frozen.
//!
//! # Low-rank adapters
//!
//! [`Session::adapt`](easylabs_api::Session::adapt) attaches a low-rank adapter (LoRA)
//! before the first step: every trainable tensor the model has so far is frozen, and every
//! chosen matrix `W` is computed as `W + (alpha / rank) * A * B`, of which only `A` and `B`
//! train. The adapter wraps the trainable tensors, so it fits every block that takes a
//! matrix. `B` starts as zeros and the sum is formed so that the model then computes with
//! exactly its own matrices, bit for bit. The adapter is saved and loaded on its own and is
//! refused on another model; the merged matrices give a model without an adapter that
//! computes exactly as the adapted one.
//!
//! # Preference pairs
//!
//! [`Session::prefer`](easylabs_api::Session::prefer) turns a session into a run of Direct
//! Preference Optimization (DPO) before its first step: it learns from pairs of a prompt, a
//! chosen and a rejected answer, measured against the model as it was then, the reference.
//! The reference depends on the pairs and that model only, so its log-probabilities are
//! computed once before the first step and handed to every step, bound to the model and to
//! each pair by checksums: no second copy of the model is kept. Only the positions of the
//! answers count; prompt and filling do not. The loss stays finite for any `beta` and
//! margin, the first step starts at exactly `ln 2`, and with an adapter only the adapter
//! learns. A run on preference pairs continues from a checkpoint only as the same run:
//! the same `beta` and the same model to start from.
//!
//! # Steps
//!
//! A run is planned for a number of steps, at least one and at most what the safety
//! profile allows. Once it has taken them all it is complete: it can still be evaluated
//! and saved, but takes no further step.
//!
//! # Limits of this engine
//!
//! A tensor has at most six axes and at least one element, and whole numbers are kept
//! with 32 bits. An operation beyond that is refused with an error, like any other misuse.
//!
//! # Example
//!
//! ```
//! use easylabs_api::Engine;
//! use easylabs_engine::{BurnEngine, standard_registry};
//! use easylabs_ir::DeviceChoice;
//!
//! let registry = standard_registry()?;
//! assert!(registry.get(&"std.linear".into()).is_some());
//!
//! let devices = BurnEngine::new().devices();
//! assert_eq!(devices[0].kind, DeviceChoice::Cpu);
//! # Ok::<(), easylabs_api::RegistryError>(())
//! ```

mod blocks;
mod checkpoint;
mod device;
mod engine;
mod error;
mod fingerprint;
mod llama;
mod model;
mod ops;
mod session;
mod tensor;

pub use blocks::{register_standard_blocks, standard_registry};
pub use checkpoint::reference::reference_start;
pub use device::GpuPreference;
pub use engine::BurnEngine;
pub use error::{
    AdapterError, CheckpointError, DeviceError, ParameterError, PreferenceError, RunError,
};
pub use fingerprint::{
    CheckpointOrigin, RunKind, STANDARD_BLOCKS_REVISION, checkpoint_identity, checkpoint_origin,
};
pub use llama::{LlamaConfigError, LlamaShape};
