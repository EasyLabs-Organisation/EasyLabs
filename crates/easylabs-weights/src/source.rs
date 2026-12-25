//! A weight file as the source a session takes its starting weights from.

use crate::{Dtype, WeightsError, WeightsReader, error::preview};
use easylabs_api::{WeightDType, WeightInfo, WeightSource};
use std::{
    collections::BTreeMap,
    io::{Read, Seek},
};

/// The tensors of a weight file, or some of them, as a [`WeightSource`].
///
/// Only the header has been read when the source is made; each tensor is read when the
/// session asks for it, a piece at a time, so the file is never held in memory as a whole.
#[derive(Debug)]
pub struct WeightFile<R> {
    reader: WeightsReader<R>,
    tensors: BTreeMap<String, WeightInfo>,
}

impl<R: Read + Seek> WeightFile<R> {
    /// The tensors of `reader` whose name `keep` accepts; the others are not part of the
    /// source and are never read.
    ///
    /// Every tensor that is kept has to be of dtype F32, F16 or BF16, the types a session
    /// takes; any other is [`WeightsError::UnsupportedDtype`], before a number is read.
    pub fn new(
        reader: WeightsReader<R>,
        keep: impl Fn(&str) -> bool,
    ) -> Result<Self, WeightsError> {
        let mut tensors = BTreeMap::new();
        for tensor in reader.header().tensors() {
            let name = tensor.name();
            if !keep(name) {
                continue;
            }
            let dtype = match tensor.dtype() {
                Dtype::F32 => WeightDType::F32,
                Dtype::F16 => WeightDType::F16,
                Dtype::Bf16 => WeightDType::BF16,
                other => {
                    return Err(WeightsError::UnsupportedDtype {
                        name: preview(name),
                        dtype: other.name(),
                        wanted: "f32",
                    });
                }
            };
            let shape = tensor
                .shape()
                .iter()
                .map(|length| usize::try_from(*length))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| WeightsError::OutOfMemory {
                    bytes: tensor.byte_len(),
                })?;
            tensors.insert(name.to_owned(), WeightInfo { dtype, shape });
        }
        Ok(Self { reader, tensors })
    }
}

impl<R: Read + Seek> WeightSource for WeightFile<R> {
    fn names(&self) -> Vec<String> {
        self.tensors.keys().cloned().collect()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        self.tensors.get(name).cloned()
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        if !self.tensors.contains_key(name) {
            return Err(format!("the source holds no tensor \"{}\"", preview(name)));
        }
        let asked = into.len();
        // A slice as a writer fills up from the front and refuses what does not fit.
        let mut rest = into;
        let copied = self
            .reader
            .copy_to(name, &mut rest)
            .map_err(|error| format!("{error} ({})", error.code()))?;
        if rest.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "the tensor \"{}\" takes {copied} bytes, {asked} were asked for",
                preview(name)
            ))
        }
    }
}
