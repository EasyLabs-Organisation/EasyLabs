//! Weights from outside EasyLabs, put into the trainable tensors of a session.
//!
//! Everything that needs no number is checked first: every name, every shape in the layout
//! its binding states, every type, and that the plan covers every trainable tensor and uses
//! every tensor of the source. Then each tensor is read, decoded, checked for numbers that
//! are not finite, brought into the order of the model and moved to the device. The
//! trainable tensors are replaced only when all of them are there: a refusal at any point
//! leaves the session as it was.

use super::BurnSession;
use crate::{
    error::ParameterError,
    ops::{guarded, transfer},
    tensor::Stored,
};
use easylabs_api::{WeightDType, WeightInfo, WeightLayout, WeightPlan, WeightSource};
use easylabs_ir::DType;
use std::collections::BTreeSet;

/// One trainable tensor and the tensor of the source it is filled from, checked as far as
/// that is possible without reading a number.
struct Fill<'a> {
    /// The place of the trainable tensor in the session.
    position: usize,
    /// The name in the source.
    source: &'a str,
    /// What the source states about the tensor.
    info: WeightInfo,
    /// How the source holds it.
    layout: WeightLayout,
}

impl BurnSession {
    /// Fills the trainable tensors from `source` as `plan` says, before the first step.
    pub(super) fn import(
        &mut self,
        source: &mut dyn WeightSource,
        plan: &WeightPlan,
    ) -> Result<(), ParameterError> {
        if self.steps_done > 0 {
            return Err(ParameterError::Started {
                action: "loading weights",
                steps_done: self.steps_done,
            });
        }
        let fills = self.check_plan(source, plan)?;
        let device = self.ops.device();
        let mut values: Vec<(usize, Stored)> = Vec::with_capacity(fills.len());
        for fill in &fills {
            let parameter = &self.parameters[fill.position];
            let numbers = read_numbers(source, fill.source, &fill.info)?;
            let numbers = match (fill.layout, fill.info.shape.as_slice()) {
                (WeightLayout::Transposed, [rows, columns]) => {
                    transposed(&numbers, *rows, *columns).map_err(|reason| {
                        ParameterError::NoMemory {
                            source_name: fill.source.to_owned(),
                            bytes: numbers.len().saturating_mul(size_of::<f32>()),
                            reason,
                        }
                    })?
                }
                _ => numbers,
            };
            let shape = &parameter.value.shape;
            let value = guarded("load weights", || {
                transfer::float_tensor(device, shape, &numbers)
            })
            .map_err(|error| ParameterError::Device {
                parameter: parameter.name.clone(),
                reason: error.to_string(),
            })?;
            values.push((fill.position, value));
        }
        for (position, value) in values {
            self.parameters[position].value = value;
        }
        Ok(())
    }

    /// Checks the plan against the model and the source without reading a number: what
    /// goes where, in which order.
    fn check_plan<'a>(
        &self,
        source: &dyn WeightSource,
        plan: &'a WeightPlan,
    ) -> Result<Vec<Fill<'a>>, ParameterError> {
        let position_of = |name: &str| {
            self.parameters
                .iter()
                .position(|parameter| parameter.name == name)
                .ok_or_else(|| ParameterError::UnknownParameter {
                    name: name.to_owned(),
                })
        };
        let mut named = BTreeSet::new();
        let mut fills = Vec::with_capacity(plan.bindings.len());
        for binding in &plan.bindings {
            let position = position_of(&binding.parameter)?;
            if !named.insert(position) {
                return Err(ParameterError::NamedTwice {
                    parameter: binding.parameter.clone(),
                });
            }
            let info =
                source
                    .info(&binding.source)
                    .ok_or_else(|| ParameterError::UnknownSource {
                        source_name: binding.source.clone(),
                    })?;
            let needed = &self.parameters[position].value.shape;
            let expected = stored_shape(&binding.parameter, needed, binding.layout)?;
            if info.shape != expected {
                return Err(ParameterError::Shape {
                    source_name: binding.source.clone(),
                    parameter: binding.parameter.clone(),
                    found: info.shape,
                    expected,
                    layout: match binding.layout {
                        WeightLayout::Model => "as the model holds it",
                        WeightLayout::Transposed => "stored transposed, as [outputs, inputs]",
                    },
                });
            }
            readable(&binding.source, info.dtype)?;
            // The numbers are read into a tensor of this shape; it has to fit the limit of
            // a single tensor before anything is read or reserved.
            self.ops
                .budget()
                .check("load weights", needed, DType::F32)
                .map_err(|error| ParameterError::NoMemory {
                    source_name: binding.source.clone(),
                    bytes: needed
                        .iter()
                        .try_fold(size_of::<f32>(), |bytes, axis| bytes.checked_mul(*axis))
                        .unwrap_or(usize::MAX),
                    reason: error.to_string(),
                })?;
            fills.push(Fill {
                position,
                source: &binding.source,
                info,
                layout: binding.layout,
            });
        }
        for name in &plan.keep_initial {
            if !named.insert(position_of(name)?) {
                return Err(ParameterError::NamedTwice {
                    parameter: name.clone(),
                });
            }
        }
        let uncovered = (0..self.parameters.len()).find(|position| !named.contains(position));
        if let Some(position) = uncovered {
            return Err(ParameterError::NotCovered {
                parameter: self.parameters[position].name.clone(),
            });
        }
        let used: BTreeSet<&str> = plan
            .bindings
            .iter()
            .map(|binding| binding.source.as_str())
            .collect();
        // The source lists each of its tensors once, and every one it answers for.
        let mut names = source.names();
        names.sort();
        if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(ParameterError::ListedTwice {
                source_name: pair[0].clone(),
            });
        }
        if let Some(name) = used.iter().find(|name| {
            names
                .binary_search_by(|listed| listed.as_str().cmp(**name))
                .is_err()
        }) {
            return Err(ParameterError::NotListed {
                source_name: (*name).to_owned(),
            });
        }
        if let Some(name) = names.into_iter().find(|name| !used.contains(name.as_str())) {
            return Err(ParameterError::Unused { source_name: name });
        }
        Ok(fills)
    }
}

/// The shape a source has to store the trainable tensor `parameter` of shape `needed` in,
/// held as `layout`.
fn stored_shape(
    parameter: &str,
    needed: &[usize],
    layout: WeightLayout,
) -> Result<Vec<usize>, ParameterError> {
    match (layout, needed) {
        (WeightLayout::Model, _) => Ok(needed.to_vec()),
        (WeightLayout::Transposed, [rows, columns]) => Ok(vec![*columns, *rows]),
        (WeightLayout::Transposed, _) => Err(ParameterError::NotAMatrix {
            parameter: parameter.to_owned(),
            shape: needed.to_vec(),
        }),
    }
}

/// Refuses a type this engine cannot decode.
fn readable(source_name: &str, dtype: WeightDType) -> Result<(), ParameterError> {
    match dtype {
        WeightDType::F32 | WeightDType::F16 | WeightDType::BF16 => Ok(()),
        other => Err(ParameterError::Type {
            source_name: source_name.to_owned(),
            dtype: format!("{other:?}"),
        }),
    }
}

/// The numbers of the tensor `name`, read from the source and decoded, in the order the
/// source stores them. Each has to be finite. The memory is reserved before it is used: a
/// tensor there is no memory for is refused, not a reason to stop the program.
pub(super) fn read_numbers(
    source: &mut dyn WeightSource,
    name: &str,
    info: &WeightInfo,
) -> Result<Vec<f32>, ParameterError> {
    let count = easylabs_api::element_count(&info.shape);
    let length = count.and_then(|count| count.checked_mul(info.dtype.bytes()));
    let (Some(count), Some(length)) = (count, length) else {
        return Err(ParameterError::NoMemory {
            source_name: name.to_owned(),
            bytes: usize::MAX,
            reason: "the size does not fit into the address space".to_owned(),
        });
    };
    let no_memory = |bytes: usize| {
        move |error: std::collections::TryReserveError| ParameterError::NoMemory {
            source_name: name.to_owned(),
            bytes,
            reason: error.to_string(),
        }
    };
    let mut bytes: Vec<u8> = Vec::new();
    bytes.try_reserve_exact(length).map_err(no_memory(length))?;
    bytes.resize(length, 0);
    source
        .read(name, &mut bytes)
        .map_err(|reason| ParameterError::Read {
            source_name: name.to_owned(),
            reason,
        })?;
    let mut numbers: Vec<f32> = Vec::new();
    let decoded_bytes = count.saturating_mul(size_of::<f32>());
    numbers
        .try_reserve_exact(count)
        .map_err(no_memory(decoded_bytes))?;
    decode(&bytes, info.dtype, &mut numbers).ok_or_else(|| ParameterError::Type {
        source_name: name.to_owned(),
        dtype: format!("{:?}", info.dtype),
    })?;
    drop(bytes);
    if let Some(position) = numbers.iter().position(|number| !number.is_finite()) {
        return Err(ParameterError::NotFinite {
            source_name: name.to_owned(),
            position,
        });
    }
    Ok(numbers)
}

/// Appends the little-endian numbers of `bytes`, written as `dtype`, to `into`; `None` for
/// a type this engine cannot decode.
fn decode(bytes: &[u8], dtype: WeightDType, into: &mut Vec<f32>) -> Option<()> {
    match dtype {
        WeightDType::F32 => into.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| f32::from_le_bytes(*chunk)),
        ),
        WeightDType::BF16 => into.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| brain_to_f32(u16::from_le_bytes(*chunk))),
        ),
        WeightDType::F16 => into.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| half_to_f32(u16::from_le_bytes(*chunk))),
        ),
        _ => return None,
    }
    Some(())
}

/// A "brain float": the upper 16 bits of an `f32`. Every such number is an `f32` exactly.
fn brain_to_f32(bits: u16) -> f32 {
    f32::from_bits(u32::from(bits) << 16)
}

/// A number of IEEE 754 half precision. Every such number is an `f32` exactly, the
/// subnormal ones included.
fn half_to_f32(bits: u16) -> f32 {
    /// 2 to the power of -24: the value of the lowest bit of a subnormal half.
    const LOWEST: f32 = 5.960_464_5e-8;
    let sign = u32::from(bits >> 15) << 31;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let fraction = u32::from(bits & 0x3ff);
    match exponent {
        0 => {
            let magnitude = f32::from(bits & 0x3ff) * LOWEST;
            if sign == 0 { magnitude } else { -magnitude }
        }
        0x1f => f32::from_bits(sign | 0x7f80_0000 | (fraction << 13)),
        _ => f32::from_bits(sign | ((exponent + 127 - 15) << 23) | (fraction << 13)),
    }
}

/// The matrix `values` of `rows` rows and `columns` columns, outermost axis first,
/// transposed: `columns` rows of `rows` numbers each. The one place where a matrix stored
/// as `[outputs, inputs]` comes into the order `[inputs, outputs]` of the model.
fn transposed(values: &[f32], rows: usize, columns: usize) -> Result<Vec<f32>, String> {
    let mut out: Vec<f32> = Vec::new();
    out.try_reserve_exact(values.len())
        .map_err(|error| error.to_string())?;
    for column in 0..columns {
        out.extend((0..rows).map(|row| values[row * columns + column]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{brain_to_f32, decode, half_to_f32, stored_shape, transposed};
    use easylabs_api::{WeightDType, WeightLayout};

    #[test]
    fn a_matrix_comes_out_transposed() {
        // [[1, 2], [3, 4]] becomes [[1, 3], [2, 4]].
        assert_eq!(
            transposed(&[1.0, 2.0, 3.0, 4.0], 2, 2),
            Ok(vec![1.0, 3.0, 2.0, 4.0])
        );
        // [[1, 2, 3], [4, 5, 6]] becomes [[1, 4], [2, 5], [3, 6]].
        assert_eq!(
            transposed(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 2, 3),
            Ok(vec![1.0, 4.0, 2.0, 5.0, 3.0, 6.0])
        );
        assert_eq!(transposed(&[], 0, 3), Ok(vec![]));
    }

    #[test]
    fn a_transposed_tensor_is_stored_as_outputs_by_inputs() {
        assert_eq!(
            stored_shape("a/w", &[2, 3], WeightLayout::Transposed),
            Ok(vec![3, 2])
        );
        assert_eq!(
            stored_shape("a/w", &[2, 3], WeightLayout::Model),
            Ok(vec![2, 3])
        );
        assert_eq!(stored_shape("a/b", &[3], WeightLayout::Model), Ok(vec![3]));
        assert!(stored_shape("a/b", &[3], WeightLayout::Transposed).is_err());
    }

    #[test]
    fn brain_floats_are_the_upper_half_of_an_f32() {
        assert_eq!(brain_to_f32(0x3f80), 1.0);
        assert_eq!(brain_to_f32(0xbf80), -1.0);
        assert_eq!(brain_to_f32(0x4000), 2.0);
        assert_eq!(brain_to_f32(0x0000), 0.0);
        assert_eq!(brain_to_f32(0x4049), 3.140_625);
        assert!(brain_to_f32(0x7fc0).is_nan());
        assert_eq!(brain_to_f32(0xff80), f32::NEG_INFINITY);
    }

    #[test]
    fn half_precision_numbers_are_decoded_exactly() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x3555), 0.333_251_95);
        // The largest finite half, the smallest normal one and the smallest subnormal one.
        assert_eq!(half_to_f32(0x7bff), 65_504.0);
        assert_eq!(half_to_f32(0x0400), 2.0_f32.powi(-14));
        assert_eq!(half_to_f32(0x0001), 2.0_f32.powi(-24));
        assert_eq!(half_to_f32(0x03ff), 1023.0 * 2.0_f32.powi(-24));
        assert_eq!(half_to_f32(0x8001), -(2.0_f32.powi(-24)));
        assert_eq!(half_to_f32(0x7c00), f32::INFINITY);
        assert_eq!(half_to_f32(0xfc00), f32::NEG_INFINITY);
        assert!(half_to_f32(0x7e00).is_nan());
        assert_eq!(half_to_f32(0x8000).to_bits(), (-0.0_f32).to_bits());
    }

    #[test]
    fn bytes_are_read_little_endian() {
        let mut numbers = Vec::new();
        decode(&1.5_f32.to_le_bytes(), WeightDType::F32, &mut numbers);
        decode(&[0x80, 0x3f], WeightDType::BF16, &mut numbers);
        decode(&[0x00, 0xc0], WeightDType::F16, &mut numbers);
        assert_eq!(numbers, vec![1.5, 1.0, -2.0]);
    }
}
