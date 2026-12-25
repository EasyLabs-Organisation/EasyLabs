//! Tensors and tensor types by name, as blocks receive and return them.

use crate::{BlockError, TensorHandle};
use easylabs_ir::TensorType;
use std::collections::BTreeMap;

/// The type of every input or output of a layer, by port name.
pub type PortTypes = BTreeMap<String, TensorType>;

/// The type of the port called `name`, or the error a layer reports when it is missing.
pub fn port_type<'a>(types: &'a PortTypes, name: &str) -> Result<&'a TensorType, BlockError> {
    types.get(name).ok_or_else(|| BlockError::MissingTensor {
        name: name.to_owned(),
    })
}

/// Tensors by name: the inputs, the trainable tensors or the outputs of one call of a
/// layer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tensors {
    by_name: BTreeMap<String, TensorHandle>,
}

impl Tensors {
    /// No tensors.
    pub fn new() -> Self {
        Self::default()
    }

    /// A single tensor under `name`, the usual result of a layer.
    pub fn one(name: &str, tensor: TensorHandle) -> Self {
        let mut tensors = Self::new();
        tensors.insert(name, tensor);
        tensors
    }

    /// Puts `tensor` under `name`, in place of any tensor that was there.
    pub fn insert(&mut self, name: &str, tensor: TensorHandle) {
        self.by_name.insert(name.to_owned(), tensor);
    }

    /// The tensor called `name`, or the error a block reports when it is missing.
    pub fn get(&self, name: &str) -> Result<TensorHandle, BlockError> {
        self.find(name).ok_or_else(|| BlockError::MissingTensor {
            name: name.to_owned(),
        })
    }

    /// The tensor called `name`, if there is one.
    pub fn find(&self, name: &str) -> Option<TensorHandle> {
        self.by_name.get(name).copied()
    }

    /// Every tensor with its name, ordered by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, TensorHandle)> {
        self.by_name
            .iter()
            .map(|(name, tensor)| (name.as_str(), *tensor))
    }

    /// The number of tensors.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Whether there is no tensor.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

impl FromIterator<(String, TensorHandle)> for Tensors {
    fn from_iter<I: IntoIterator<Item = (String, TensorHandle)>>(tensors: I) -> Self {
        Self {
            by_name: tensors.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::DType;

    #[test]
    fn a_missing_tensor_is_reported_by_name() {
        let first = TensorHandle::from_raw(1);
        let mut tensors = Tensors::one("x", first);
        assert_eq!(tensors.get("x"), Ok(first));
        assert_eq!(tensors.find("y"), None);
        let error = tensors.get("y").unwrap_err();
        assert_eq!(error.code(), "EL-API-102");
        assert_eq!(error.to_string(), "the tensor \"y\" was not given");

        tensors.insert("a", TensorHandle::from_raw(2));
        let names: Vec<&str> = tensors.iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["a", "x"]);
        assert_eq!(tensors.len(), 2);
        assert!(!tensors.is_empty());
        assert!(Tensors::new().is_empty());
    }

    #[test]
    fn a_missing_port_type_is_reported_by_name() {
        let scalar = TensorType {
            dtype: DType::F32,
            shape: Vec::new(),
        };
        let types = PortTypes::from([("x".to_owned(), scalar.clone())]);
        assert_eq!(port_type(&types, "x"), Ok(&scalar));
        assert_eq!(port_type(&types, "y").unwrap_err().code(), "EL-API-102");
    }
}
