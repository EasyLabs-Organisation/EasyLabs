//! What a script should give, for the acceptance check: the script computed again on
//! numbers with bounds, and the function `reference` of its author where it has one.

use super::{ScriptInstance, rules, with_tensors};
use crate::contract::{Entry, FORWARD, LEARNING_RATE, REFERENCE, REFERENCE_RATE};
use crate::error::{Fault, Report, ScriptError};
use crate::protocol::Context;
use crate::recompute::{
    Giver, Subject, agrees, confirmed, nested, room_of_a_rate, steps_for_scale,
};
use crate::types::{self, wrong_result};
use crate::value::Value;
use easylabs_api::{BlockError, BlockKind, Expected, HostTensor, HostValues, SchedulePoint};
use std::collections::BTreeMap;

/// What the check gives a layer: tensors by name.
type Given = BTreeMap<String, HostTensor>;

impl ScriptInstance {
    fn subject<'a>(&'a self, entry: &'a Entry, context: Context) -> Subject<'a> {
        Subject {
            host: &self.host,
            entry,
            context,
        }
    }

    /// What a loss or metric should give; `None` for a script of another kind.
    pub(super) fn compared_again(
        &self,
        kind: BlockKind,
        entry: &Entry,
        given: [&HostTensor; 2],
    ) -> Option<Result<Expected, BlockError>> {
        if self.kind != kind {
            return None;
        }
        let expected = self.compare_again(entry, given);
        Some(expected.map_err(|error| self.fail(error)))
    }

    fn compare_again(
        &self,
        entry: &Entry,
        given: [&HostTensor; 2],
    ) -> Result<Expected, ScriptError> {
        let args = |tensors: &mut Giver<'_>| given.map(|tensor| tensors.tensor(tensor)).to_vec();
        let read = |value| {
            types::tensor_from(value, entry.name, entry.returns)
                .map(|tensor| vec![(entry.name.to_owned(), tensor)])
        };
        let mut named =
            self.subject(entry, with_tensors())
                .expected(&args, &read, seed_of(given))?;
        let expected = named
            .pop()
            .map(|(_, expected)| expected)
            .unwrap_or_else(|| Expected::new(Vec::new(), Vec::new()));
        if !self.defined.reference {
            return Ok(expected);
        }
        let most = self.host.limits().max_array_length;
        let lists = given
            .iter()
            .map(|tensor| nested(tensor, most).ok_or_else(|| lists_too_large(tensor, most)))
            .collect::<Result<Vec<_>, _>>()?;
        let own = self.own_number(&REFERENCE, lists)?;
        Ok(confirmed(expected, own, 0.0))
    }

    /// What a schedule should give; `None` for a script of another kind.
    pub(super) fn rate_again(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        if self.kind != BlockKind::Schedule {
            return None;
        }
        let expected = self.expected_rate(at);
        Some(expected.map_err(|error| self.fail(error)))
    }

    fn expected_rate(&self, at: &SchedulePoint) -> Result<Expected, ScriptError> {
        let args = rules::counts(at)?;
        let subject = self.subject(&LEARNING_RATE, with_tensors());
        let read = |value| number_from(value, &LEARNING_RATE);
        let scale = || self.largest_rate(&subject, at.total_steps);
        let seed = mix(mix(0, at.step), at.total_steps);
        let expected = subject.expected_rate(&args, &read, &scale, seed)?;
        if !self.defined.reference {
            return Ok(expected);
        }
        let own = self.own_number(&REFERENCE_RATE, args.to_vec())?;
        if agrees(&expected, own, 0.0) {
            return Ok(confirmed(expected, own, 0.0));
        }
        // Next to the largest rate of the run, a rate that is all rounding is 0.
        let room = room_of_a_rate(own, scale()?);
        Ok(confirmed(expected, own, room))
    }

    /// The largest rate of a run of `total_steps` steps, as far as a few of its steps
    /// tell; kept, because the check asks for many steps of one run.
    fn largest_rate(&self, subject: &Subject<'_>, total_steps: u64) -> Result<f64, ScriptError> {
        if let Some((_, scale)) = self
            .largest_rate
            .get()
            .filter(|(known, _)| *known == total_steps)
        {
            return Ok(scale);
        }
        let mut scale = 0.0_f64;
        for step in steps_for_scale(total_steps) {
            let args = rules::counts(&SchedulePoint { step, total_steps })?;
            let rate = subject.rate(&args, &|value| number_from(value, &LEARNING_RATE))?;
            scale = scale.max(rate.abs());
        }
        self.largest_rate.set(Some((total_steps, scale)));
        Ok(scale)
    }

    /// The number the function `reference` of the script gives.
    fn own_number(&self, entry: &Entry, args: Vec<Value>) -> Result<f64, ScriptError> {
        let context = Context {
            reference: true,
            ..Context::default()
        };
        let mut allowance = self.host.allowance();
        let value = self
            .host
            .call(None, None, entry.name, args, (context, &mut allowance))?;
        number_from(value, entry)
    }

    /// What a layer should give when it is evaluated; `None` for a script of another kind
    /// and for a layer that draws random numbers, which has no single right result.
    pub(super) fn forward_again(
        &self,
        inputs: &Given,
        params: &Given,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        if self.kind != BlockKind::Layer {
            return None;
        }
        let args = |tensors: &mut Giver<'_>| {
            [inputs, params]
                .map(|given| {
                    Value::Map(
                        given
                            .iter()
                            .map(|(name, tensor)| (name.clone(), tensors.tensor(tensor)))
                            .collect(),
                    )
                })
                .to_vec()
        };
        let read = |value| {
            let tensors = types::tensors_from(value, FORWARD.name)?;
            Ok(tensors
                .iter()
                .map(|(name, tensor)| (name.to_owned(), tensor))
                .collect())
        };
        let context = Context {
            training: Some(false),
            ..with_tensors()
        };
        let seed = seed_of(inputs.values().chain(params.values()));
        match self.subject(&FORWARD, context).expected(&args, &read, seed) {
            Ok(named) => Some(Ok(named.into_iter().collect())),
            Err(ScriptError::Unrepeatable(_)) => None,
            Err(error) => Some(Err(self.fail(error))),
        }
    }
}

/// The finite number a function returned.
fn number_from(value: Value, entry: &Entry) -> Result<f64, ScriptError> {
    match value {
        Value::Float(number) if number.is_finite() => Ok(number),
        Value::Float(number) => Err(rules::not_finite(entry.name, number)),
        Value::Int(number) => Ok(number as f64),
        other => Err(wrong_result(entry.name, other.describe(), entry.returns)),
    }
}

/// The error for a tensor too large to be given to `reference` as lists.
fn lists_too_large(tensor: &HostTensor, most: usize) -> ScriptError {
    Fault::TooLarge.with(Report::new(
        format!(
            "`{}` gets its inputs as lists of numbers, and a tensor of the shape {:?} makes \
             lists of more than {most} elements",
            REFERENCE.name,
            tensor.shape()
        ),
        "make the sizes of the example smaller: the reference is compared there, not in \
         training; the limit `max_array_length` comes from the safety profile of the project",
    ))
}

/// A seed that depends on every number of `tensors`.
fn seed_of<'a>(tensors: impl IntoIterator<Item = &'a HostTensor>) -> u64 {
    tensors
        .into_iter()
        .fold(0, |seed, tensor| match tensor.values() {
            HostValues::F32(values) => values
                .iter()
                .fold(seed, |seed, value| mix(seed, u64::from(value.to_bits()))),
            HostValues::I64(values) => values
                .iter()
                .fold(seed, |seed, value| mix(seed, value.cast_unsigned())),
        })
}

fn mix(seed: u64, value: u64) -> u64 {
    let mixed = (seed.rotate_left(23) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^ (mixed >> 32)
}
