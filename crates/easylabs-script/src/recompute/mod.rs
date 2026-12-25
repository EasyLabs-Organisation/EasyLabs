//! The reference of a script: the same script computed once more, on tensors in `f64` with
//! a bound for how far the computation in `f32` may lie from them ([`tensors`]).
//!
//! It shows that the script computes in `f32` what it says, and that rounding does not
//! decide the result. It does not show that the script says what its author means: both
//! computations share the source. A script may state that on its own, with a function
//! `reference` on plain numbers ([`own`]); then the result has to agree with it as well.
//!
//! Plain numbers of a script cannot be computed with more digits than `f64`, and the bound
//! of a number that `item` reads out of a tensor does not cross into the script. So the
//! script is computed again a few times more: with every rounded plain number moved to a
//! neighbour ([`Numbers::Nudged`]), and with every number `item` read moved to an end of
//! its bounds. How far these results lie apart is added to the bound of the result.

mod own;
mod tensors;

pub(crate) use own::nested;

use crate::contract::Entry;
use crate::dispatch::Allowance;
use crate::error::{Fault, Report, ScriptError};
use crate::host::Host;
use crate::protocol::{Context, Numbers, Place, Spent};
use crate::value::Value;
use easylabs_api::bounded::{Bounded, LOST, MARGIN, UNDETERMINED, UNIT, at_most};
use easylabs_api::{Basis, Expected, HostTensor, TensorHandle};
use tensors::{Cause, Elements, Items, Tensors};

/// How many times a script is computed again with its plain numbers moved, and with the
/// numbers `item` read moved.
const MOVED_CALLS: u64 = 3;

/// The share of the largest rate of a run that roundings of `f64` may move a rate by,
/// whatever the size of the rate itself: 2^-40. A cosine that falls to 0 ends in a rate
/// that is all rounding, next to which the rates before it are huge.
const SETTLED: f64 = 9.094_947_017_729_282e-13;

/// The same share for a rate computed from numbers of `f32` read out of tensors: 2^-20.
const SETTLED_READING: f64 = 9.536_743_164_062_5e-7;

/// How many steps of a run are asked about for its largest rate.
const SCALE_STEPS: u64 = 8;

/// The smallest normal `f32`: a difference below it is none for a result in `f32`.
const SMALLEST: f64 = f32::MIN_POSITIVE as f64;

/// A function of the script to compute again.
pub(crate) struct Subject<'a> {
    pub host: &'a Host,
    pub entry: &'a Entry,
    pub context: Context,
}

/// What a function returned when it was computed again: tensors by name.
type Named = Vec<(String, TensorHandle)>;

/// One time the script was computed again.
struct Computed<T> {
    result: T,
    tensors: Tensors,
    spent: Spent,
}

impl Subject<'_> {
    /// Calls the function once on tensors of its own. `args` gives the values it is called
    /// with; `read` takes the result.
    fn compute<T>(
        &self,
        (items, numbers): (Items, Numbers),
        args: &dyn Fn(&mut Tensors) -> Vec<Value>,
        read: &dyn Fn(Value) -> Result<T, ScriptError>,
    ) -> Result<Computed<T>, ScriptError> {
        let mut tensors = Tensors::new(items);
        let mut allowance = Allowance::for_computing_again(self.host.limits());
        let args = args(&mut tensors);
        let context = Context {
            numbers,
            ..self.context.clone()
        };
        let answered = self.host.exchange(
            self.entry.name,
            args,
            (context, &mut allowance),
            &mut |request, place, allowance| tensors.answer(request, place, allowance),
        );
        let (value, spent) = answered.map_err(|mut error| {
            if let ScriptError::TensorBudget(report) = &mut error {
                report.hint.push_str(HINT_EIGHTH);
            }
            error
        })?;
        Ok(Computed {
            result: read(value)?,
            tensors,
            spent,
        })
    }

    /// The error of a result at a place of the source.
    fn refused(&self, place: Place, what: String, hint: &str) -> ScriptError {
        Fault::Undetermined.with(Report::new(what, hint).at(self.host.source(), place.0, place.1))
    }

    /// What the function should give for tensors, by the name of each output; `seed`
    /// chooses the directions numbers are moved in.
    pub(crate) fn expected(
        &self,
        args: &dyn Fn(&mut Giver<'_>) -> Vec<Value>,
        read: &dyn Fn(Value) -> Result<Named, ScriptError>,
        seed: u64,
    ) -> Result<Vec<(String, Expected)>, ScriptError> {
        let args = |tensors: &mut Tensors| args(&mut Giver(tensors));
        let once = |way| self.compute(way, &args, read);
        let first = once((Items::AsComputed, Numbers::Noted))?;
        let values = numbers_of(&first)?;
        let mut rounding = vec![0.0; values.len()];
        if first.spent.rounded {
            for call in 0..MOVED_CALLS {
                let way = (Items::AsComputed, Numbers::Nudged(mixed(seed, call)));
                widen(
                    &mut rounding,
                    &values,
                    once(way).and_then(|c| numbers_of(&c)),
                )?;
            }
        }
        let mut reading = vec![0.0; values.len()];
        if first.tensors.uncertain_item().is_some() {
            for call in 0..MOVED_CALLS {
                let way = (Items::Moved(mixed(seed, call)), Numbers::Plain);
                widen(
                    &mut reading,
                    &values,
                    once(way).and_then(|c| numbers_of(&c)),
                )?;
            }
        }
        let mut moved = rounding.into_iter().zip(reading);
        first
            .result
            .iter()
            .map(|(name, tensor)| {
                let elements = first.tensors.elements(*tensor).map_err(plain)?;
                let expected = self.judged(name, elements, &first.tensors, &mut moved)?;
                Ok((name.clone(), expected.on(Basis::Recomputed)))
            })
            .collect()
    }

    /// The elements of one output as what the script should give, or why the computation
    /// in `f32` does not determine them. `moved` gives, per element, how far it moved with
    /// the plain numbers and with the numbers `item` read.
    fn judged(
        &self,
        name: &str,
        elements: &Elements,
        tensors: &Tensors,
        moved: &mut dyn Iterator<Item = (f64, f64)>,
    ) -> Result<Expected, ScriptError> {
        let count = match elements {
            Elements::Numbers(list) => list.len(),
            Elements::Whole(list) => list.len(),
            Elements::Truth(list) => list.len(),
        };
        let mut values = Vec::with_capacity(count);
        let mut allowance = Vec::with_capacity(count);
        for index in 0..count {
            let (rounding, reading) = moved.next().unwrap_or_default();
            let (element, sure) = match elements {
                Elements::Numbers(list) => (list[index], true),
                Elements::Whole(list) => (Bounded::exact(list[index] as f64), true),
                Elements::Truth(list) => {
                    let truth = list[index];
                    (Bounded::exact(f64::from(u8::from(truth.holds))), truth.sure)
                }
            };
            let what = if count == 1 {
                "the result".to_owned()
            } else {
                format!("element {index} of `{name}`")
            };
            if !sure {
                return Err(self.refused(
                    (None, None),
                    format!("{what} is the outcome of a comparison that rounding may turn"),
                    HINT_DECISION,
                ));
            }
            let limit = UNDETERMINED * element.value.abs().max(tensors.scale());
            let error = element.error() + rounding + reading;
            let lost = element.range > LOST * element.value.abs();
            if !element.stays_finite() || lost || !at_most(error, limit) {
                let (place, what, hint) =
                    explained(&what, &element, (rounding, reading), limit, tensors);
                return Err(self.refused(place, what, hint));
            }
            values.push(element.value);
            allowance.push(MARGIN * error + SMALLEST);
        }
        Ok(Expected::new(values, allowance))
    }

    /// The learning rate the function gives when it is computed once more.
    pub(crate) fn rate(
        &self,
        args: &[Value],
        read: &dyn Fn(Value) -> Result<f64, ScriptError>,
    ) -> Result<f64, ScriptError> {
        let args = |_: &mut Tensors| args.to_vec();
        self.compute((Items::AsComputed, Numbers::Plain), &args, read)
            .map(|computed| computed.result)
    }

    /// The learning rate the function should give; `args` are its two counts and `scale`
    /// gives the largest rate of the run, which is asked for only where the rate itself is
    /// too small to judge its rounding by.
    pub(crate) fn expected_rate(
        &self,
        args: &[Value],
        read: &dyn Fn(Value) -> Result<f64, ScriptError>,
        scale: &dyn Fn() -> Result<f64, ScriptError>,
        seed: u64,
    ) -> Result<Expected, ScriptError> {
        let args = |_: &mut Tensors| args.to_vec();
        let once = |way| self.compute(way, &args, read);
        let first = once((Items::AsComputed, Numbers::Noted))?;
        let rate = first.result;
        let (mut rounding, mut reading) = (vec![0.0], vec![0.0]);
        if first.spent.rounded {
            for call in 0..MOVED_CALLS {
                let way = (Items::AsComputed, Numbers::Nudged(mixed(seed, call)));
                widen(&mut rounding, &[rate], once(way).map(|c| vec![c.result]))?;
            }
        }
        if first.tensors.uncertain_item().is_some() {
            for call in 0..MOVED_CALLS {
                let way = (Items::Moved(mixed(seed, call)), Numbers::Plain);
                widen(&mut reading, &[rate], once(way).map(|c| vec![c.result]))?;
            }
        }
        let (rounding, reading) = (rounding[0], reading[0]);
        let error = rounding + reading;
        if !at_most(error, LOST * rate.abs()) {
            let scale = scale()?.max(rate.abs());
            let settled = at_most(rounding, SETTLED * scale + SMALLEST)
                && at_most(reading, SETTLED_READING * scale + SMALLEST);
            if !settled {
                let (place, reason, hint) = if reading > rounding {
                    let place = first.tensors.uncertain_item().unwrap_or_default();
                    (
                        place,
                        "the bounds of a number `item` reads here",
                        HINT_READING,
                    )
                } else {
                    ((None, None), "rounding on the way", HINT_NUMBERS)
                };
                return Err(self.refused(
                    place,
                    format!(
                        "computed again, the learning rate is {rate:e}, but {reason} may move it \
                         by {error:e}: digits the rate needs are lost"
                    ),
                    hint,
                ));
            }
        }
        let single = f64::from(rate as f32);
        Ok(Expected::single(rate, (rate - single).abs() + MARGIN * error).on(Basis::Recomputed))
    }
}

/// Whether the single number of `expected` agrees with `own`, up to its allowance and `room`.
pub(crate) fn agrees(expected: &Expected, own: f64, room: f64) -> bool {
    let numbers = expected.values.first().zip(expected.allowance.first());
    numbers.is_some_and(|(value, allowance)| {
        let room = room + UNIT * value.abs();
        at_most((own - value).abs(), allowance + room)
    })
}

/// Holds what a script gives to the number its own `reference` gives: `expected` with that
/// number confirmed, or the number itself, which the block then does not give. `room` is
/// how far two right computations of it may lie apart beyond the allowance and the rounding
/// of the number to an `f32`.
pub(crate) fn confirmed(expected: Expected, own: f64, room: f64) -> Expected {
    if agrees(&expected, own, room) {
        return expected.on(Basis::Independent);
    }
    let allowance = expected.allowance.first().copied().unwrap_or_default();
    Expected::single(own, allowance + room + UNIT * own.abs())
}

/// How far two right computations of the rate `rate` in `f64` may lie apart, in a run whose
/// largest rate is `scale`.
pub(crate) fn room_of_a_rate(rate: f64, scale: f64) -> f64 {
    SETTLED * scale.max(rate.abs()) + SMALLEST
}

/// The steps of a run of `total_steps` steps that are asked about for its largest rate.
pub(crate) fn steps_for_scale(total_steps: u64) -> impl Iterator<Item = u64> {
    let last = total_steps.saturating_sub(1);
    (0..=SCALE_STEPS).map(move |part| {
        let share = u128::from(last) * u128::from(part) / u128::from(SCALE_STEPS);
        u64::try_from(share).unwrap_or(last)
    })
}

/// Hands tensors to a function that is computed again.
pub(crate) struct Giver<'a>(&'a mut Tensors);

impl Giver<'_> {
    /// The tensor as a value of the script.
    pub(crate) fn tensor(&mut self, tensor: &HostTensor) -> Value {
        Value::Tensor(self.0.give(tensor))
    }
}

const HINT_EIGHTH: &str = "; to check a script it is computed again with 64-bit numbers and their \
     bounds, which may make an eighth of the values of the limit: smaller sizes in the \
     example are enough";

const HINT_DECISION: &str = "a result must not hang on a rounding: let the decision change the \
     result smoothly, or choose the inputs of the example so that they lie away from it";

const HINT_RANGE: &str = "an f32 holds numbers from about 1.2e-38 to 3.4e38 in size: use a form \
     that stays inside, such as `log_softmax(x, axis)` instead of `log(softmax(x, axis))`, \
     or scale the values first";

const HINT_DIGITS: &str = "this happens where a small number is added to a large one and the \
     large one is taken away again, or where two nearly equal numbers are subtracted: \
     subtract first, or write the formula in a form without the large number";

const HINT_NUMBERS: &str = "a plain number of the script is computed from numbers of very \
     different size, such as `(1.0e16 + x) - 1.0e16`: combine numbers of the same size first, \
     or leave the large one out";

const HINT_READING: &str = "compute with the tensor itself instead of reading its number: \
     tensors keep what the result needs, a number read with `item` carries its rounding along";

/// Where and why the computation in `f32` does not determine `element`, and what to do.
fn explained(
    what: &str,
    element: &Bounded,
    (rounding, reading): (f64, f64),
    limit: f64,
    tensors: &Tensors,
) -> (Place, String, &'static str) {
    let value = element.value;
    let own = element.error();
    // Not `<=`, which a bound that is not a number would pass.
    let within = |bound: f64| at_most(bound, limit);
    if own.is_finite() && within(own) && element.range <= LOST * value.abs() {
        if within(reading) || rounding > reading {
            return (
                (None, None),
                format!(
                    "computed again with its plain numbers rounded the other way, {what} \
                     moves from {value:e} by {rounding:e}: digits it needs are lost"
                ),
                HINT_NUMBERS,
            );
        }
        return (
            tensors.uncertain_item().unwrap_or_default(),
            format!(
                "{what} is {value:e}, but the rounding of the number `item` reads here may move \
                 it by {reading:e}"
            ),
            HINT_READING,
        );
    }
    let (place, cause) = tensors
        .cause(element)
        .unwrap_or(((None, None), Cause::Cancelled));
    match cause {
        Cause::Beyond(reached) => (
            place,
            format!(
                "this gives {reached:e}, which is infinite, not a number or too close to the \
                 largest f32 (about 3.4e38), and {what} depends on it"
            ),
            HINT_RANGE,
        ),
        Cause::Below => (
            place,
            format!(
                "a value here falls below the smallest normal f32 (about 1.2e-38), where few of \
                 its digits are kept or none, and {what}, {value:e}, depends on it"
            ),
            HINT_RANGE,
        ),
        Cause::Undecided => (
            place,
            format!(
                "a comparison used here is so close that rounding may turn it, and {what}, \
                 {value:e}, may move by {own:e} with it"
            ),
            HINT_DECISION,
        ),
        Cause::Cancelled => (
            place,
            format!(
                "computed with 64-bit numbers {what} is {value:e}, but the rounding of 32-bit \
                 numbers may move it by {own:e}: digits it needs are lost on the way"
            ),
            HINT_DIGITS,
        ),
    }
}

/// The values of every output, one after the other.
fn numbers_of(computed: &Computed<Named>) -> Result<Vec<f64>, ScriptError> {
    let mut values = Vec::new();
    for (_, tensor) in &computed.result {
        match computed.tensors.elements(*tensor).map_err(plain)? {
            Elements::Numbers(list) => values.extend(list.iter().map(|x| x.value)),
            Elements::Whole(list) => values.extend(list.iter().map(|x| *x as f64)),
            Elements::Truth(list) => {
                values.extend(list.iter().map(|x| f64::from(u8::from(x.holds))));
            }
        }
    }
    Ok(values)
}

/// Widens `spread` to how far the values of another call lie from `values`. A call that
/// fails where the first one did not, or gives another number of values, lies infinitely
/// far; one the limits stopped says nothing about the script and ends the computation.
fn widen(
    spread: &mut [f64],
    values: &[f64],
    other: Result<Vec<f64>, ScriptError>,
) -> Result<(), ScriptError> {
    let other = match other {
        Ok(other) if other.len() == values.len() => other,
        Err(
            error @ (ScriptError::TimeLimit(_)
            | ScriptError::TooManyOperations(_)
            | ScriptError::TensorBudget(_)
            | ScriptError::TensorWork(_)
            | ScriptError::HostStopped(_)),
        ) => return Err(error),
        _ => {
            spread.fill(f64::INFINITY);
            return Ok(());
        }
    };
    for ((spread, value), other) in spread.iter_mut().zip(values).zip(other) {
        let same = value.to_bits() == other.to_bits();
        let distance = if same { 0.0 } else { (value - other).abs() };
        *spread = if distance.is_nan() {
            f64::INFINITY
        } else {
            spread.max(distance)
        };
    }
    Ok(())
}

/// A halt of the tensors without a place.
fn plain(halt: crate::protocol::Halt) -> ScriptError {
    halt.into_plain_error()
}

/// The seed of one of several calls.
fn mixed(seed: u64, call: u64) -> u64 {
    (seed ^ (call + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xD6E8_FEB8_6659_FD93)
}
