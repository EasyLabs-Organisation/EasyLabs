//! Weights carried over as named tensors, and the safetensors files of the earlier
//! application.

use crate::{
    ImportReport, LegacyError, LegacyLimits, NamedTensor, Summary, SummaryEntry, read_safetensors,
    summary::Collector,
};
use serde::Serialize;
use serde_json::Value;

/// The name this crate gives safetensors files, which carry no `schema`.
pub const SAFETENSORS_FORMAT: &str = "safetensors-weights";

/// Whether weights can move into the checkpoint format of the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Convertibility {
    /// Whether the tensors can become a checkpoint the engine resumes from. Every import
    /// of this crate answers no today, and [`Convertibility::reason`] says why.
    pub as_engine_checkpoint: bool,
    /// Why, in one sentence.
    pub reason: String,
}

/// Weights carried over from one old file.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightsImport {
    /// The weights as named tensors with their shapes; the values are exactly the old
    /// ones. [`write_safetensors`](crate::write_safetensors) writes them as a plain file of
    /// weights.
    pub tensors: Vec<NamedTensor>,
    /// Every other value of the file, for a reader.
    pub summary: Summary,
    /// Whether the weights can become a checkpoint of the engine.
    pub convertibility: Convertibility,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// Reads a safetensors file the earlier application wrote: the weights of the
/// architecture lab, of the graph training and of LoRA factors.
///
/// The file may hold at most [`LegacyLimits::max_weight_bytes`] bytes. Every tensor of the
/// element types `F32`, `F64` and `I64` is carried with its shape; any other type is
/// refused rather than converted. The architecture lab named its tensors after the
/// position of their layer (`2.qkv.weight`); these become `layer_03/qkv.weight`, the node
/// the graph import makes of that layer, following the engine's `<node>/<name>`. Other
/// names are kept. The texts under `__metadata__` are reported as lost.
pub fn import_safetensors(
    bytes: &[u8],
    limits: &LegacyLimits,
) -> Result<WeightsImport, LegacyError> {
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if size > limits.max_weight_bytes {
        return Err(LegacyError::TooLarge {
            path: crate::error::Place::described("(weights)"),
            limit: limits.max_weight_bytes,
        });
    }
    let (header, mut tensors) = read_safetensors(bytes, limits)?;
    let mut report = ImportReport::new(SAFETENSORS_FORMAT);
    let mut renamed = Vec::new();
    for tensor in &mut tensors {
        if let Some(name) = layer_name(&tensor.name) {
            renamed.push(format!("{} -> {name}", tensor.name));
            tensor.name = name;
        }
    }
    let mut names: Vec<&str> = tensors.iter().map(|tensor| tensor.name.as_str()).collect();
    names.sort_unstable();
    if names.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(LegacyError::Tensor {
            tensor: "header".into(),
            detail: "two tensors get the same name".into(),
        });
    }
    if !renamed.is_empty() {
        report.assume(
            "(tensor names)",
            &Value::from(renamed.join(", ")),
            "the architecture lab named tensors after the position of their layer; the graph import names that layer layer_NN",
        );
    }
    for (position, (key, text)) in header.metadata.iter().enumerate() {
        report.lose(
            crate::path::key("__metadata__", key, position),
            &Value::from(text.as_str()),
            "a file of tensors written by EasyLabs keeps no texts of the old one",
        );
    }
    let mut summary = Collector::new(SAFETENSORS_FORMAT, limits.max_summary_bytes);
    for (position, info) in header.tensors.iter().enumerate() {
        summary.push(SummaryEntry {
            field: crate::path::key("", &info.name, position),
            value: format!("{} {:?}", info.dtype, info.shape),
        });
    }
    Ok(WeightsImport {
        tensors,
        summary: summary.finish(),
        convertibility: Convertibility {
            as_engine_checkpoint: false,
            reason: "an engine checkpoint records the prepared run it belongs to (its checksum, step count and random streams), which an old file of weights cannot state; whether the blocks of EasyLabs name their weights as the old program did is not checked".into(),
        },
        report,
    })
}

/// `layer_NN/<rest>` for a name `<i>.<rest>` of the architecture lab, where `NN` is
/// `i + 1` with at least two digits.
fn layer_name(name: &str) -> Option<String> {
    let (position, rest) = name.split_once('.')?;
    if position.is_empty() || !position.bytes().all(|byte| byte.is_ascii_digit()) || rest.is_empty()
    {
        return None;
    }
    let number = position.parse::<u64>().ok()?.checked_add(1)?;
    Some(format!("layer_{number:02}/{rest}"))
}

#[cfg(test)]
mod tests {
    use super::layer_name;

    #[test]
    fn layer_names_follow_the_graph_import() {
        assert_eq!(layer_name("0.weight").as_deref(), Some("layer_01/weight"));
        assert_eq!(
            layer_name("11.f.0.bias").as_deref(),
            Some("layer_12/f.0.bias")
        );
        assert_eq!(layer_name("model/head.weight"), None);
        assert_eq!(layer_name("x.0"), None);
        assert_eq!(layer_name("3."), None);
    }
}
