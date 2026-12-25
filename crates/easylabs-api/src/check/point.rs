//! A probe point of the acceptance check: the values of every tensor a block is called
//! with.

use super::probe::{Concrete, Lane, Place};
use crate::{Generator, HostTensor, HostValues, Ops, OpsError, ParamDecl, Tensors};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// How far the trainable tensors of a probe point are moved away from their initial
/// values, so that a tensor that starts as zeros or ones is probed at a general point.
const PARAMETER_NOISE: f32 = 0.1;

/// A tensor of a probe point that the function is derived with respect to.
pub(super) struct Variable {
    pub name: String,
    pub trainable: bool,
    /// The share of the probe distance of the settings a difference moves it by.
    pub step_scale: f32,
}

impl Variable {
    pub fn label(&self) -> String {
        if self.trainable {
            format!("the trainable tensor \"{}\"", self.name)
        } else {
            format!("the input \"{}\"", self.name)
        }
    }
}

/// The values of every tensor at one probe point.
#[derive(Clone)]
pub(super) struct Point {
    pub inputs: BTreeMap<String, HostTensor>,
    pub params: BTreeMap<String, HostTensor>,
    /// The share of the probe distance of the settings for each input, by name.
    step_scales: BTreeMap<String, f32>,
}

impl Point {
    /// The probe point of `seed`: inputs from their ranges at `place`, trainable tensors
    /// near their initial values.
    pub fn sample(
        tensors: &[Concrete],
        trainable: &[ParamDecl],
        seed: u64,
        place: Place,
    ) -> Result<Self, OpsError> {
        let mut inputs = BTreeMap::new();
        let mut step_scales = BTreeMap::new();
        for (index, input) in tensors.iter().enumerate() {
            let mut generator = Generator::for_name(seed, &format!("input/{}", input.name));
            let lane = Lane {
                index,
                count: tensors.len(),
            };
            inputs.insert(
                input.name.clone(),
                input.sample_at(&mut generator, place, lane)?,
            );
            let share = place.step_share(tensors.len());
            step_scales.insert(input.name.clone(), input.step_scale() * share);
        }
        let mut params = BTreeMap::new();
        for param in trainable {
            let refused = |reason: String| OpsError::Shape {
                operation: "tensor",
                reason,
            };
            let mut values = param
                .initial_values(seed, &format!("check/{}", param.name))
                .map_err(|error| refused(error.to_string()))?;
            let mut noise = Generator::for_name(seed, &format!("noise/{}", param.name));
            for value in &mut values {
                *value += noise.uniform(-PARAMETER_NOISE, PARAMETER_NOISE);
            }
            let tensor = HostTensor::f32(param.shape.clone(), values)?;
            params.insert(param.name.clone(), tensor);
        }
        Ok(Self {
            inputs,
            params,
            step_scales,
        })
    }

    /// Every floating point tensor of the point.
    pub fn variables(&self) -> Vec<Variable> {
        let of = |tensors: &BTreeMap<String, HostTensor>, trainable: bool| {
            tensors
                .iter()
                .filter(|(_, tensor)| tensor.dtype() == DType::F32)
                .map(|(name, _)| Variable {
                    name: name.clone(),
                    trainable,
                    step_scale: if trainable {
                        1.0
                    } else {
                        self.step_scales.get(name).copied().unwrap_or(1.0)
                    },
                })
                .collect::<Vec<_>>()
        };
        let mut variables = of(&self.inputs, false);
        variables.extend(of(&self.params, true));
        variables
    }

    fn tensors(&self, variable: &Variable) -> &BTreeMap<String, HostTensor> {
        if variable.trainable {
            &self.params
        } else {
            &self.inputs
        }
    }

    /// The tensor of a variable.
    fn tensor(&self, variable: &Variable) -> Result<&HostTensor, OpsError> {
        self.tensors(variable)
            .get(&variable.name)
            .ok_or_else(|| OpsError::Argument {
                operation: "gradients",
                reason: format!("the point holds no value for {}", variable.label()),
            })
    }

    /// The values of a variable.
    pub fn values(&self, variable: &Variable) -> Result<&[f32], OpsError> {
        match self.tensor(variable)?.values() {
            HostValues::F32(values) => Ok(values),
            _ => Err(OpsError::Argument {
                operation: "gradients",
                reason: format!("{} holds no f32 values", variable.label()),
            }),
        }
    }

    /// The shape of a variable.
    pub fn shape(&self, variable: &Variable) -> Result<Vec<usize>, OpsError> {
        Ok(self.tensor(variable)?.shape().to_vec())
    }

    /// The point moved by `amount` along `direction` in one variable.
    pub fn shifted(
        &self,
        variable: &Variable,
        direction: &[f32],
        amount: f32,
    ) -> Result<Self, OpsError> {
        let mut moved = self.clone();
        let tensors = if variable.trainable {
            &mut moved.params
        } else {
            &mut moved.inputs
        };
        if let Some(tensor) = tensors.get_mut(&variable.name)
            && let HostValues::F32(values) = tensor.values()
        {
            let values = values
                .iter()
                .zip(direction)
                .map(|(value, step)| value + amount * step)
                .collect();
            *tensor = HostTensor::f32(tensor.shape().to_vec(), values)?;
        }
        Ok(moved)
    }
}

/// Puts the tensors of a probe point into `ops`.
pub(super) fn upload(
    ops: &mut dyn Ops,
    tensors: &BTreeMap<String, HostTensor>,
) -> Result<Tensors, OpsError> {
    tensors
        .iter()
        .map(|(name, tensor)| Ok((name.clone(), ops.tensor(tensor)?)))
        .collect()
}
