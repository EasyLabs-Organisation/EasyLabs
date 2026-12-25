//! Weights from outside EasyLabs: named tensors as the file of a published model holds
//! them, and the plan that says where each of them goes in a model.
//!
//! The interface knows no file format. A reader of a format implements [`WeightSource`];
//! a session takes the tensors through [`Session::load_weights`](crate::Session) and checks
//! every name, shape and type against its model before it changes anything.

use std::collections::BTreeMap;

/// How the numbers of a stored tensor are written. Every type is little-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WeightDType {
    /// 32-bit floating point numbers.
    F32,
    /// 16-bit floating point numbers (IEEE 754 half precision).
    F16,
    /// The upper 16 bits of a 32-bit floating point number ("brain float").
    BF16,
}

impl WeightDType {
    /// The bytes one number takes.
    pub fn bytes(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::F16 | Self::BF16 => 2,
        }
    }

    /// The name of the type, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F16 => "f16",
            Self::BF16 => "bf16",
        }
    }
}

/// What a source states about one tensor before any of its numbers is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightInfo {
    /// How the numbers are written.
    pub dtype: WeightDType,
    /// The length of every axis, outermost first, as the source stores the tensor.
    pub shape: Vec<usize>,
}

/// Named tensors from outside EasyLabs, for example the weights of a published model.
///
/// A source states names, types and shapes first; the numbers of a tensor are read only
/// when they are asked for, one tensor at a time, so a session can check everything it can
/// before it reads or reserves anything.
pub trait WeightSource {
    /// The name of every tensor the source holds, each once.
    fn names(&self) -> Vec<String>;

    /// The type and shape of the tensor `name`, or `None` if the source holds no tensor of
    /// that name.
    fn info(&self, name: &str) -> Option<WeightInfo>;

    /// Writes the numbers of the tensor `name` into `into`, as its [`WeightInfo`] states
    /// them: outermost axis first, each number little-endian. `into` has exactly the
    /// length those numbers take; the caller made it so before calling. A failure is
    /// described in words.
    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String>;
}

/// How a source holds a tensor, measured against the shape the model gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeightLayout {
    /// In the shape and order of the model.
    Model,
    /// A matrix the model holds as `[inputs, outputs]`, stored as `[outputs, inputs]`: the
    /// order of the linear layers of PyTorch and of most published models. It is
    /// transposed on the way in.
    Transposed,
}

/// Where one tensor of a source goes in a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightBinding {
    /// The name of the tensor in the source.
    pub source: String,
    /// The name of the trainable tensor in the model: `<node>/<name>`, as
    /// [`parameter_name`](crate::parameter_name) makes it.
    pub parameter: String,
    /// How the source holds the tensor.
    pub layout: WeightLayout,
}

impl WeightBinding {
    /// The tensor `source` goes, held as `layout`, into the trainable tensor `parameter`.
    pub fn new(source: &str, parameter: &str, layout: WeightLayout) -> Self {
        Self {
            source: source.to_owned(),
            parameter: parameter.to_owned(),
            layout,
        }
    }
}

/// Which tensor of a source goes into which trainable tensor of a model.
///
/// Nothing is left to chance: every trainable tensor of the model is either bound to a
/// tensor of the source or listed in [`WeightPlan::keep_initial`], and every tensor of the
/// source is bound to at least one trainable tensor. One tensor of the source may fill
/// several trainable tensors, for example the table of an embedding that a model without
/// tied weights also uses as its output head.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WeightPlan {
    /// Where each tensor of the source goes.
    pub bindings: Vec<WeightBinding>,
    /// The trainable tensors that keep their starting values on purpose, such as a new
    /// adapter next to loaded weights.
    pub keep_initial: Vec<String>,
}

/// Named tensors in main memory: a [`WeightSource`] for tests and for weights a program
/// made itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WeightMap {
    tensors: BTreeMap<String, (WeightInfo, Vec<u8>)>,
}

impl WeightMap {
    /// A map without tensors.
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts the tensor `name` with these bytes into the map, in place of any tensor of that
    /// name. The bytes have to be exactly what `info` states.
    pub fn insert(&mut self, name: &str, info: WeightInfo, bytes: Vec<u8>) -> Result<(), String> {
        let expected = crate::element_count(&info.shape)
            .and_then(|count| count.checked_mul(info.dtype.bytes()));
        if expected != Some(bytes.len()) {
            return Err(format!(
                "the tensor \"{name}\" of shape {:?} with {} numbers takes {} bytes, {} were \
                 given",
                info.shape,
                info.dtype.name(),
                expected.map_or_else(|| "more".to_owned(), |bytes| bytes.to_string()),
                bytes.len()
            ));
        }
        self.tensors.insert(name.to_owned(), (info, bytes));
        Ok(())
    }

    /// Puts the tensor `name` of shape `shape` with these values into the map, as `f32`.
    pub fn insert_f32(
        &mut self,
        name: &str,
        shape: &[usize],
        values: &[f32],
    ) -> Result<(), String> {
        let bytes = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let info = WeightInfo {
            dtype: WeightDType::F32,
            shape: shape.to_vec(),
        };
        self.insert(name, info, bytes)
    }

    /// Takes the tensor `name` out of the map.
    pub fn remove(&mut self, name: &str) -> Option<(WeightInfo, Vec<u8>)> {
        self.tensors.remove(name)
    }

    /// The number of tensors.
    pub fn len(&self) -> usize {
        self.tensors.len()
    }

    /// Whether the map holds no tensor.
    pub fn is_empty(&self) -> bool {
        self.tensors.is_empty()
    }
}

impl WeightSource for WeightMap {
    fn names(&self) -> Vec<String> {
        self.tensors.keys().cloned().collect()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        self.tensors.get(name).map(|(info, _)| info.clone())
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        let (_, bytes) = self
            .tensors
            .get(name)
            .ok_or_else(|| format!("there is no tensor \"{name}\""))?;
        if bytes.len() != into.len() {
            return Err(format!(
                "the tensor \"{name}\" takes {} bytes, {} were asked for",
                bytes.len(),
                into.len()
            ));
        }
        into.copy_from_slice(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_holds_exactly_the_bytes_its_tensors_take() {
        let mut map = WeightMap::new();
        map.insert_f32("a", &[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
            .unwrap();
        let info = map.info("a").unwrap();
        assert_eq!(info.dtype, WeightDType::F32);
        assert_eq!(info.shape, [2, 3]);
        let mut bytes = vec![0; 24];
        map.read("a", &mut bytes).unwrap();
        assert_eq!(bytes[4..8], 2.0f32.to_le_bytes());
        assert!(map.read("a", &mut [0; 23]).is_err());
        assert!(map.read("b", &mut [0; 4]).is_err());
        assert_eq!(map.info("b"), None);

        let half = WeightInfo {
            dtype: WeightDType::BF16,
            shape: vec![3],
        };
        assert!(map.insert("h", half.clone(), vec![0; 5]).is_err());
        map.insert("h", half, vec![0; 6]).unwrap();
        assert_eq!(map.names(), ["a", "h"]);
        assert_eq!(map.len(), 2);
        assert!(map.remove("h").is_some());
        assert!(!map.is_empty());
    }
}
