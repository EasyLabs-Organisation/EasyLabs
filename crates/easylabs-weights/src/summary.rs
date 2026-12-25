//! An overview of a weight file, as data for the user interface.

use crate::{Architecture, Dtype, Header, architecture::recognise};
use serde::Serialize;
use std::{cmp::Ordering, collections::BTreeMap};

/// What a weight file holds, in numbers a person can take in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WeightsSummary {
    /// The number of tensors.
    pub tensor_count: usize,
    /// The number of values in all tensors together. It saturates at `u64::MAX`, which no
    /// real file comes near.
    pub parameter_count: u64,
    /// The bytes of tensor data.
    pub data_bytes: u64,
    /// The tensors, values and bytes of each dtype the file uses, in the order of
    /// [`Dtype`].
    pub by_dtype: Vec<DtypeUsage>,
    /// The tensors grouped into layers, in natural order (`layers.2` before `layers.10`).
    /// See [`summarize`] for how a tensor is assigned to a layer.
    pub layers: Vec<LayerSummary>,
    /// The architecture, if the names leave no doubt about it.
    pub architecture: Architecture,
}

/// How much of a file one dtype takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DtypeUsage {
    /// The dtype.
    pub dtype: Dtype,
    /// The number of tensors of this dtype.
    pub tensors: usize,
    /// The number of their values.
    pub parameters: u64,
    /// The number of their bytes.
    pub bytes: u64,
}

/// One group of tensors that belong together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayerSummary {
    /// The common start of the names, such as `model.layers.3` or `model.embed_tokens`.
    pub name: String,
    /// The number of tensors in the group.
    pub tensors: usize,
    /// The number of their values.
    pub parameters: u64,
    /// The number of their bytes.
    pub bytes: u64,
}

/// The overview of the file whose header is `header`. Nothing but the header is needed.
///
/// A tensor belongs to the layer named by the start of its name up to and including the
/// first part that is a number: `model.layers.3.mlp.up_proj.weight` belongs to
/// `model.layers.3`, `2.n.bias` to `2`. A name without such a part belongs to the layer
/// named by all but its last part: `model.embed_tokens.weight` belongs to
/// `model.embed_tokens`, and a name of one part to itself.
pub fn summarize(header: &Header) -> WeightsSummary {
    let mut by_dtype: BTreeMap<Dtype, DtypeUsage> = BTreeMap::new();
    let mut layers: BTreeMap<&str, LayerSummary> = BTreeMap::new();
    let mut parameter_count = 0u64;
    for tensor in header.tensors() {
        let (values, bytes) = (tensor.element_count(), tensor.byte_len());
        parameter_count = parameter_count.saturating_add(values);
        let usage = by_dtype.entry(tensor.dtype()).or_insert(DtypeUsage {
            dtype: tensor.dtype(),
            tensors: 0,
            parameters: 0,
            bytes: 0,
        });
        usage.tensors += 1;
        usage.parameters = usage.parameters.saturating_add(values);
        usage.bytes = usage.bytes.saturating_add(bytes);
        let key = layer_of(tensor.name());
        let layer = layers.entry(key).or_insert_with(|| LayerSummary {
            name: key.to_owned(),
            tensors: 0,
            parameters: 0,
            bytes: 0,
        });
        layer.tensors += 1;
        layer.parameters = layer.parameters.saturating_add(values);
        layer.bytes = layer.bytes.saturating_add(bytes);
    }
    let mut layers: Vec<LayerSummary> = layers.into_values().collect();
    layers.sort_by(|a, b| natural(&a.name, &b.name));
    WeightsSummary {
        tensor_count: header.tensors().len(),
        parameter_count,
        data_bytes: header.data_bytes(),
        by_dtype: by_dtype.into_values().collect(),
        layers,
        architecture: recognise(header),
    }
}

/// The layer a tensor name belongs to; see [`summarize`].
fn layer_of(name: &str) -> &str {
    let mut end = 0;
    for part in name.split('.') {
        end += part.len();
        if is_number(part) {
            return &name[..end];
        }
        end += 1;
    }
    name.rsplit_once('.').map_or(name, |(layer, _)| layer)
}

fn is_number(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
}

/// Orders names part by part; parts that are numbers by their value and before text.
fn natural(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        let order = match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => match (is_number(x), is_number(y)) {
                (true, true) => {
                    let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
                }
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => x.cmp(y),
            },
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{layer_of, natural};
    use std::cmp::Ordering;

    #[test]
    fn names_fall_into_layers() {
        assert_eq!(
            layer_of("model.layers.3.mlp.up_proj.weight"),
            "model.layers.3"
        );
        assert_eq!(layer_of("2.n.bias"), "2");
        assert_eq!(layer_of("model.embed_tokens.weight"), "model.embed_tokens");
        assert_eq!(layer_of("head"), "head");
        assert_eq!(layer_of("a..b"), "a.");
    }

    #[test]
    fn numbers_sort_by_value() {
        assert_eq!(natural("layers.2", "layers.10"), Ordering::Less);
        assert_eq!(natural("layers.10", "layers.010"), Ordering::Equal);
        assert_eq!(natural("9", "head"), Ordering::Less);
        assert_eq!(natural("a", "a.b"), Ordering::Less);
        assert_eq!(natural("99999999999999999999999", "1"), Ordering::Greater);
    }
}
