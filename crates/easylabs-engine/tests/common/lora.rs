//! Helpers for the tests of low-rank adapters.

use easylabs_api::{EngineError, WeightBinding, WeightLayout, WeightMap, WeightPlan};
use easylabs_ir::{LoraSpec, LoraTarget};
use safetensors::{Dtype, SafeTensors, tensor::TensorView};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

/// Tensors by name, with their shapes and values, as [`super::parameters_of`] reads them.
pub type Tensors = BTreeMap<String, (Vec<usize>, Vec<f32>)>;

/// An adapter of rank `rank` and scale `alpha` for the tensors `tensors`.
pub fn spec(rank: u32, alpha: f64, tensors: &[&str]) -> LoraSpec {
    LoraSpec {
        rank,
        alpha,
        targets: tensors
            .iter()
            .map(|tensor| LoraTarget {
                tensor: (*tensor).to_owned(),
                block: None,
            })
            .collect(),
    }
}

/// Whether `name` is the name of a tensor of an adapter.
pub fn is_adapter(name: &str) -> bool {
    name.starts_with("lora:")
}

/// The tensors of the model, without those of an adapter.
pub fn model_part(tensors: &Tensors) -> Tensors {
    tensors
        .iter()
        .filter(|(name, _)| !is_adapter(name))
        .map(|(name, tensor)| (name.clone(), tensor.clone()))
        .collect()
}

/// The tensors as a source of weights, under their own names.
pub fn source(tensors: &Tensors) -> WeightMap {
    let mut map = WeightMap::new();
    for (name, (shape, values)) in tensors {
        map.insert_f32(name, shape, values).unwrap();
    }
    map
}

/// The plan that puts every tensor of a source into the trainable tensor of the same name.
pub fn same_names<'a>(names: impl IntoIterator<Item = &'a String>) -> WeightPlan {
    WeightPlan {
        bindings: names
            .into_iter()
            .map(|name| WeightBinding::new(name, name, WeightLayout::Model))
            .collect(),
        keep_initial: Vec::new(),
    }
}

/// Requires `error` to be of the kind `api` of the interface, with the code `engine` of the
/// engine at the end of its message.
pub fn refused_with(error: &EngineError, api: &str, engine: &str) {
    assert_eq!(error.code(), api, "{error}");
    assert!(
        error.to_string().ends_with(&format!("({engine})")),
        "{error}"
    );
}

/// The bytes of the checkpoint at `path` with the values of the tensor `tensor` changed by
/// `change`; everything else stays as it is.
pub fn with_changed_tensor(path: &Path, tensor: &str, change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let bytes = super::read(path);
    let (_, metadata) = SafeTensors::read_metadata(&bytes).unwrap();
    let entries: HashMap<String, String> = metadata.metadata().clone().unwrap();
    let file = SafeTensors::deserialize(&bytes).unwrap();
    let mut tensors: Vec<(String, Dtype, Vec<usize>, Vec<u8>)> = file
        .tensors()
        .into_iter()
        .map(|(name, view)| {
            (
                name,
                view.dtype(),
                view.shape().to_vec(),
                view.data().to_vec(),
            )
        })
        .collect();
    let found = tensors
        .iter_mut()
        .find(|(name, ..)| name == tensor)
        .unwrap();
    change(&mut found.3);
    let views: Vec<(String, TensorView<'_>)> = tensors
        .iter()
        .map(|(name, dtype, shape, data)| {
            (
                name.clone(),
                TensorView::new(*dtype, shape.clone(), data).unwrap(),
            )
        })
        .collect();
    safetensors::serialize(views, Some(entries)).unwrap()
}
