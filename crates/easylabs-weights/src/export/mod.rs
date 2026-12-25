//! Exporting a trained model to a folder that other programs read and EasyLabs reads back.
//!
//! An export folder holds:
//!
//! | File | Content |
//! |---|---|
//! | `model.safetensors` | every trainable tensor, F32, sorted by name, with `__metadata__` `{"format": "pt"}` |
//! | `adapter.safetensors` | only for a model trained through a low-rank adapter, on request: the adapter file of the run, unchanged |
//! | `graph.json` | the graph of the model, in the format of EasyLabs |
//! | `config.json` | only for a model built like Llama: its configuration for the transformers library |
//! | `README.md` | what the folder holds, in English, with an adapter also in German |
//! | `easylabs-export.json` | the [`ExportDescription`]: tensors, graph, training, and size and SHA-256 of every other file |
//!
//! The tensors carry the names of the trainable tensors in EasyLabs (`<node>/<name>`), in the
//! shapes the model holds them. A model whose graph is exactly the one the engine builds for
//! a model like Llama is written the way such published models are: under the names of the
//! transformers library, every matrix of a linear layer as `[outputs, inputs]`, with
//! `config.json`; EasyLabs reads it back through the same plan as any published model. A
//! table the output head shares with the embedding is one trainable tensor in EasyLabs and is
//! stored once.
//!
//! A run that trained an adapter is exported as the whole adapted model: `model.safetensors`
//! holds the weights with the adapter merged in, and `adapter` in the description says which
//! adapter that was. The checkpoint of such a run holds the model from before and the adapter
//! apart, so it is never exported without the merged weights.
//!
//! [`export_model`] writes a folder from a checkpoint, [`export_merged_model`] one from a
//! checkpoint with an adapter and its merged weights; [`ExportedModel::open`] reads one
//! back. Nothing in the folder names the machine or the person, and the one time it may hold
//! is the time of the export, which the caller can leave out.

mod adapter;
mod description;
mod error;
mod folder;
mod import;
mod llama;
mod write;

#[cfg(test)]
mod tests;

pub use adapter::{AdaptedMatrix, AdapterFacts, MergedModel};
pub use description::{
    EXPORT_FORMAT, EXPORT_SCHEMA_VERSION, ExportDescription, ExportedFile, ExportedTensor, Layout,
    ModelFacts, Naming, TrainingFacts, WeightsFacts,
};
pub use error::ExportError;
pub use folder::ExportPlaces;
pub use import::ExportedModel;
pub use llama::{LlamaFacts, recognise as recognise_llama};
pub use write::{ExportReport, ExportRequest, export_merged_model, export_model};

/// The weight file of an export.
pub const WEIGHTS_FILE: &str = "model.safetensors";
/// The adapter file of an export of a model that was trained through an adapter.
pub const ADAPTER_FILE: &str = "adapter.safetensors";
/// The graph file of an export.
pub const GRAPH_FILE: &str = "graph.json";
/// The configuration file of an export of a model built like Llama.
pub const CONFIG_FILE: &str = "config.json";
/// The README of an export.
pub const README_FILE: &str = "README.md";
/// The description of an export.
pub const DESCRIPTION_FILE: &str = "easylabs-export.json";
