//! Model weights in the safetensors format: reading them without trusting the file, and
//! writing them so that other programs read them.
//!
//! A safetensors file is an 8-byte little-endian length, a JSON header of that length that
//! maps each tensor name to its dtype, shape and byte range, and then the bytes of all
//! tensors, row-major and little-endian, without a hole. This crate follows the format as
//! huggingface/safetensors describes it and does not depend on that library.
//!
//! - [`Header::read`] reads and checks only the header: every bound of the caller's
//!   [`WeightLimits`] and every rule of the format is checked before anything is reserved
//!   for what the file claims. A weight file is input from outside.
//! - [`WeightsReader`] reads single tensors as bytes, as a stream ([`WeightsReader::copy_to`])
//!   or as typed [`Values`], from any `Read + Seek`, a piece at a time.
//! - [`WeightFile`] hands the tensors of a file to a session as its starting weights.
//! - [`WeightsBuilder`] writes a file: the same tensors give the same bytes, the file is
//!   written in one step and replaced only when that is allowed.
//! - [`WeightsReader::checksums`] gives the SHA-256 of the file and of every tensor for the
//!   manifest of a run; [`summarize`] gives an overview for the user interface.
//! - [`export_model`] writes the model of a checkpoint to a folder other programs read,
//!   [`export_merged_model`] one that was trained through an adapter, and
//!   [`ExportedModel`] reads such a folder back; see the module documentation of the export.
//!
//! No bound is built in: they are the fields of a [`WeightLimits`] that the caller passes.
//! Every error has a stable code `EL-WEIGHTS-<NNN>`, see [`WeightsError::code`].

#![deny(missing_docs)]

mod architecture;
mod checksum;
mod dtype;
mod error;
mod export;
mod header;
mod header_text;
mod limits;
mod names;
mod reader;
mod source;
mod summary;
mod values;
mod writer;

pub use architecture::Architecture;
pub use checksum::{TensorChecksum, WeightsChecksums};
pub use dtype::Dtype;
pub use error::{PREVIEW_CHARACTERS, WeightsError};
pub use export::{
    ADAPTER_FILE, AdaptedMatrix, AdapterFacts, CONFIG_FILE, DESCRIPTION_FILE, EXPORT_FORMAT,
    EXPORT_SCHEMA_VERSION, ExportDescription, ExportError, ExportPlaces, ExportReport,
    ExportRequest, ExportedFile, ExportedModel, ExportedTensor, GRAPH_FILE, Layout, LlamaFacts,
    MergedModel, ModelFacts, Naming, README_FILE, TrainingFacts, WEIGHTS_FILE, WeightsFacts,
    export_merged_model, export_model, recognise_llama,
};
pub use header::{Header, LENGTH_PREFIX_BYTES, TensorInfo};
pub use limits::WeightLimits;
pub use reader::WeightsReader;
pub use source::WeightFile;
pub use summary::{DtypeUsage, LayerSummary, WeightsSummary, summarize};
pub use values::{Values, bf16_to_f32, f16_to_f32};
pub use writer::WeightsBuilder;
