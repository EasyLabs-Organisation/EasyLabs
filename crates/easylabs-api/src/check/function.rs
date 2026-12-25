//! The check of a block seen as a function from tensors to tensors: shape, finiteness,
//! determinism, unchanged inputs, the reference and, where the tensor operations can
//! derive, the gradient.

use super::{
    CheckError, Coverage, GradientCheck, ValueCheck,
    gradient::{Slope, check_gradient, derive as derive_gradients, random_fold},
    observed::ObservedOps,
    point::{Point, upload},
    probe::{
        Concrete, Place, Probe, Read, not_deterministic, not_finite, ops_failed, same_bits,
        wrong_shape,
    },
};
use crate::{Block, BlockKind, Expected, HostTensor, HostValues, Ops, ParamDecl, Tensors};
use easylabs_ir::DType;
use std::{cell::Cell, collections::BTreeMap, rc::Rc};

/// One built instance of the block under test, ready to be called.
pub(super) trait Instance {
    /// Calls the instance with input tensors and trainable tensors, for training or for
    /// evaluation; kinds that know no difference ignore `training`.
    fn call(
        &mut self,
        ops: &mut dyn Ops,
        inputs: &Tensors,
        params: &Tensors,
        training: bool,
    ) -> Result<Tensors, CheckError>;
}

/// Builds the block anew, taken through whatever its kind does before the first call.
pub(super) type Build<'r> = dyn Fn() -> Result<Box<dyn Instance + 'r>, CheckError> + 'r;

/// What the kind of a block requires of the outputs of every run beyond their types and
/// shapes, such as token ids within the vocabulary.
pub(super) type Accept<'r> = dyn Fn(&BTreeMap<String, Read>) -> Result<(), CheckError> + 'r;

/// What the reference of the block gives at a point, by output; `None` if the block states
/// no reference.
pub(super) type Reference<'r> =
    dyn Fn(&Point) -> Result<Option<BTreeMap<String, Expected>>, CheckError> + 'r;

/// A block as a function from tensors to tensors.
pub(super) struct Subject<'r> {
    /// The input tensors of the example.
    pub inputs: Vec<Concrete>,
    /// The trainable tensors the block declared.
    pub params: Vec<ParamDecl>,
    /// The type and shape of every output the block announced, by name.
    pub announced: BTreeMap<String, (DType, Vec<usize>)>,
    /// Whether gradients are derived from this block.
    pub differentiable: bool,
    /// Whether the block is called for training rather than evaluation.
    pub training: bool,
    /// Builds the block.
    pub build: Box<Build<'r>>,
    /// Holds the outputs of every run to the rules of the kind of the block.
    pub accept: Box<Accept<'r>>,
    /// The reference the outputs are compared with, and whether one is required.
    pub reference: Option<(Box<Reference<'r>>, bool)>,
    /// How the block is run, for messages: empty, or a phrase such as " when it is
    /// evaluated" that follows the name of an output.
    pub during: &'static str,
}

impl Subject<'_> {
    /// Requires nothing of the outputs beyond their types and shapes.
    pub fn accept_all() -> Box<Accept<'static>> {
        Box::new(|_| Ok(()))
    }
}

/// How many probe points the check may draw for every point the settings ask for. A point
/// at which no slope can be measured is replaced by a further one; this bounds the
/// replacing.
const DRAWS_PER_POINT: usize = 4;

/// The places probed beyond the random points: near the edges of the ranges and near 0.
/// Every rule holds there as well. A place at which no slope can be measured is probed
/// again at further points of the same kind, up to [`TRIES_PER_PLACE`] in all; if none is
/// measurable, the report says so ([`Coverage::unmeasured_places`]). A wrong entry there
/// refuses the block as anywhere else.
const SPECIAL_PLACES: [Place; 2] = [Place::Edges, Place::NearZero];

/// How many points of each special place may be drawn.
const TRIES_PER_PLACE: usize = 4;

/// The gradients of one fixed random fold of the outputs at a point, as a fresh instance
/// derives them; an instance called before has to derive the same bits.
pub(super) struct Fingerprint {
    weights: BTreeMap<String, Vec<f32>>,
    gradients: Vec<Vec<f32>>,
}

/// How many points at which an entry looked wrong at one length of the step refuse the
/// block: as many as the lengths of the step that refuse it at one point.
const SUSPECTS: usize = 2;

/// Notes an entry that looked wrong at one length of the step at a point that stayed
/// open; at [`SUSPECTS`] such points the first one refuses the block.
fn suspected(
    suspects: &mut Vec<CheckError>,
    suspect: Option<CheckError>,
) -> Result<(), CheckError> {
    suspects.extend(suspect);
    if suspects.len() >= SUSPECTS {
        return Err(suspects.swap_remove(0));
    }
    Ok(())
}

/// One run of the check at a probe point: the point, its seed and what a fresh instance
/// gave there.
pub(super) struct Probed {
    pub point: Point,
    pub seed: u64,
    pub outputs: BTreeMap<String, Read>,
    /// Whether the run drew random numbers or read or kept a state.
    pub stochastic: bool,
    /// The derived gradients of the point, if the gradient was checked there.
    pub fingerprint: Option<Fingerprint>,
}

/// What [`check_function`] found.
pub(super) struct Checked {
    pub gradient: GradientCheck,
    pub probed: Vec<Probed>,
    pub coverage: Coverage,
    /// What the values were held to at every probe point.
    pub values: ValueCheck,
}

/// Checks `subject` at every probe point of the settings and at the special places.
///
/// Shape, finiteness, determinism, unchanged inputs and the reference are checked at every
/// point that is drawn. The gradient is checked until it agreed at as many random points
/// as the settings ask for, and at one point of every special place. Returns what became
/// of the gradient, every run for the check of an instance called again, and how much was
/// covered.
pub(super) fn check_function(
    probe: &mut Probe<'_, '_>,
    subject: &mut Subject<'_>,
) -> Result<Checked, CheckError> {
    let block = probe.block;
    let wanted = probe.settings.points;
    let draws = wanted.saturating_mul(DRAWS_PER_POINT);
    let mut coverage = Coverage::default();
    let mut passed = 0;
    let mut unchecked = None;
    let mut bends = None;
    let mut drawn = 0;
    let mut probed = Vec::new();
    let mut values = ValueCheck::Reference;
    let mut suspects = Vec::new();
    for index in 0..draws {
        let derive = subject.differentiable && unchecked.is_none() && passed < wanted;
        if drawn >= wanted && !derive {
            break;
        }
        drawn += 1;
        let seed = probe.settings.seed.wrapping_add(index as u64);
        let (slope, run) = probe_at(probe, subject, seed, Place::Random, derive, &mut coverage)?;
        values = values.weaker(run.1);
        probed.push(run.0);
        match slope {
            Some(Slope::Agrees) => passed += 1,
            Some(Slope::Bends { variable, suspect }) => {
                coverage.replaced_points += 1;
                bends = Some(variable);
                suspected(&mut suspects, suspect)?;
            }
            Some(Slope::Unchecked(reason)) => unchecked = Some(reason),
            None => {}
        }
    }
    if subject.differentiable && unchecked.is_none() && passed < wanted {
        return Err(CheckError::Unmeasurable {
            block: block.spec.id.clone(),
            variable: bends.unwrap_or_default(),
            points: drawn,
            difference: probe.settings.difference,
        });
    }
    for (number, place) in SPECIAL_PLACES.into_iter().enumerate() {
        let mut open = None;
        for attempt in 0..TRIES_PER_PLACE {
            let derive = subject.differentiable && unchecked.is_none();
            if attempt > 0 && !derive {
                break;
            }
            let index = draws + number + SPECIAL_PLACES.len() * attempt;
            let seed = probe.settings.seed.wrapping_add(index as u64);
            let (slope, run) = probe_at(probe, subject, seed, place, derive, &mut coverage)?;
            values = values.weaker(run.1);
            probed.push(run.0);
            match slope {
                Some(Slope::Bends { variable, suspect }) => {
                    coverage.replaced_points += 1;
                    open = Some(variable);
                    suspected(&mut suspects, suspect)?;
                }
                Some(Slope::Unchecked(reason)) => {
                    unchecked = Some(reason);
                    open = None;
                    break;
                }
                Some(Slope::Agrees) | None => {
                    open = None;
                    break;
                }
            }
        }
        if open.is_some() {
            coverage.unmeasured_places += 1;
        }
    }
    let gradient = match unchecked {
        Some(unchecked) => unchecked,
        None if !subject.differentiable => GradientCheck::NotApplicable,
        None => GradientCheck::Passed { points: passed },
    };
    Ok(Checked {
        gradient,
        probed,
        coverage,
        values,
    })
}

/// Checks `subject` at the point of `seed` at `place`: every rule, and the gradient if
/// `derive`. Returns what the gradient part found, if it ran, the run, and what the outputs
/// were held to.
fn probe_at(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    seed: u64,
    place: Place,
    derive: bool,
    coverage: &mut Coverage,
) -> Result<(Option<Slope>, (Probed, ValueCheck)), CheckError> {
    let block = probe.block;
    let point = Point::sample(&subject.inputs, &subject.params, seed, place)
        .map_err(|source| ops_failed(block, source))?;
    let (outputs, stochastic) = run_observed(probe, subject, &point, seed, None)?;
    if let Some((name, _)) = outputs.iter().find(|(_, output)| !output.is_finite()) {
        let what = format!("the output \"{name}\"{}", subject.during);
        return Err(not_finite(block, what));
    }
    let again = run(probe, subject, &point, seed)?;
    for (name, output) in &outputs {
        if !again.get(name).is_some_and(|other| output.same_bits(other)) {
            let what = format!("the output \"{name}\"{}", subject.during);
            return Err(not_deterministic(block, what));
        }
    }
    let values = compare_with_reference(block, subject, &point, &outputs)?;
    let mut slope = None;
    let mut fingerprint = None;
    if derive {
        let (found, covered) = check_gradient(probe, subject, &point, &outputs, seed)?;
        if matches!(found, Slope::Agrees) {
            coverage.gradient_points += 1;
            coverage.components_measured += covered.components;
            coverage.components_total += covered.of;
            coverage.outputs_folded |= !covered.every_output;
        }
        if !matches!(found, Slope::Unchecked(_)) {
            let weights = random_fold(&outputs, seed, "fingerprint");
            let variables = point.variables();
            if let Ok(gradients) = derive_gradients(
                probe, subject, &point, &outputs, &variables, seed, &weights, None,
            )? {
                fingerprint = Some(Fingerprint { weights, gradients });
            }
        }
        slope = Some(found);
    }
    let run = Probed {
        point,
        seed,
        outputs,
        stochastic,
        fingerprint,
    };
    Ok((slope, (run, values)))
}

/// Calls one instance at every point of `probed` in turn and holds it to what a fresh
/// instance gave there: the outputs, and where the gradient was checked, the derived
/// gradients. An instance must not depend on how often, or with what, it was called
/// before. Returns how often the instance was called.
pub(super) fn check_again(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    instance: &mut dyn Instance,
    probed: &[Probed],
) -> Result<usize, CheckError> {
    let block = probe.block;
    let during = if subject.training {
        "when an instance that ran before is trained again"
    } else {
        "when an instance that ran before is evaluated"
    };
    let mut calls = 0;
    for run_before in probed {
        let (outputs, _) = run_observed(
            probe,
            subject,
            &run_before.point,
            run_before.seed,
            Some(&mut *instance),
        )?;
        calls += 1;
        if let Some((name, _)) = outputs.iter().find(|(_, output)| !output.is_finite()) {
            return Err(not_finite(block, format!("the output \"{name}\" {during}")));
        }
        for (name, output) in &run_before.outputs {
            if !outputs
                .get(name)
                .is_some_and(|other| output.same_bits(other))
            {
                let what = format!(
                    "the output \"{name}\" {during}, against a fresh instance at the same point"
                );
                return Err(not_deterministic(block, what));
            }
        }
        let Some(fingerprint) = &run_before.fingerprint else {
            continue;
        };
        let variables = run_before.point.variables();
        let derived = derive_gradients(
            probe,
            subject,
            &run_before.point,
            &run_before.outputs,
            &variables,
            run_before.seed,
            &fingerprint.weights,
            Some(&mut *instance),
        )?;
        calls += 1;
        if let Ok(gradients) = derived {
            let same = gradients.len() == fingerprint.gradients.len()
                && gradients
                    .iter()
                    .zip(&fingerprint.gradients)
                    .all(|(one, other)| same_bits(one, other));
            if !same {
                let what =
                    format!("the gradient {during}, against a fresh instance at the same point");
                return Err(not_deterministic(block, what));
            }
        }
    }
    Ok(calls)
}

/// Runs a fresh instance of the block once at `point`, with fresh tensor operations, and
/// reads its outputs.
pub(super) fn run(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    point: &Point,
    seed: u64,
) -> Result<BTreeMap<String, Read>, CheckError> {
    Ok(run_observed(probe, subject, point, seed, None)?.0)
}

/// Runs `instance`, or a fresh instance, once at `point`, with fresh tensor operations,
/// and reads its outputs; also says whether the run drew random numbers or read or kept a
/// state.
///
/// Every run, wherever the check takes it, has to return what the block announced: the
/// same outputs, of the same types and shapes, which the kind of the block accepts. A
/// sampler is held to its vocabulary at every probe point, not only at the first. A run
/// next to a probe point that left an output out, or returned another shape, would
/// otherwise be folded into a difference as if it measured the same function. Every input
/// and trainable tensor has to read the values it was given once the run is over.
fn run_observed(
    probe: &mut Probe<'_, '_>,
    subject: &Subject<'_>,
    point: &Point,
    seed: u64,
    instance: Option<&mut dyn Instance>,
) -> Result<(BTreeMap<String, Read>, bool), CheckError> {
    let block = probe.block;
    let refused = |source| ops_failed(block, source);
    let stochastic = Rc::new(Cell::new(false));
    let mut ops = ObservedOps::new(probe.fresh_ops(seed)?, Rc::clone(&stochastic));
    let inputs = upload(&mut ops, &point.inputs).map_err(refused)?;
    let params = upload(&mut ops, &point.params).map_err(refused)?;
    let results = match instance {
        Some(instance) => instance.call(&mut ops, &inputs, &params, subject.training)?,
        None => {
            let mut fresh = (subject.build)()?;
            fresh.call(&mut ops, &inputs, &params, subject.training)?
        }
    };
    check_unchanged(block, &mut ops, &inputs, &point.inputs, "the input")?;
    check_unchanged(
        block,
        &mut ops,
        &params,
        &point.params,
        "the trainable tensor",
    )?;
    check_announced(block, subject, &ops, &results)?;
    let outputs = results
        .iter()
        .map(|(name, tensor)| {
            Ok((
                name.to_owned(),
                Read::of(&mut ops, tensor).map_err(refused)?,
            ))
        })
        .collect::<Result<_, CheckError>>()?;
    (subject.accept)(&outputs)?;
    Ok((outputs, stochastic.get()))
}

/// Holds the tensors a block was given to the values they were made from.
pub(super) fn check_unchanged(
    block: &Block,
    ops: &mut dyn Ops,
    given: &Tensors,
    values: &BTreeMap<String, HostTensor>,
    what: &str,
) -> Result<(), CheckError> {
    let refused = |source| ops_failed(block, source);
    for (name, tensor) in given.iter() {
        let Some(host) = values.get(name) else {
            continue;
        };
        let same = match host.values() {
            HostValues::F32(values) => same_bits(&ops.read(tensor).map_err(refused)?, values),
            HostValues::I64(values) => ops.read_i64(tensor).map_err(refused)? == *values,
        };
        if !same {
            return Err(CheckError::InputChanged {
                block: block.spec.id.clone(),
                what: format!("{what} \"{name}\""),
            });
        }
    }
    Ok(())
}

/// Holds the outputs of a run to what the block announced: the same names, and for each
/// the type and the shape. Checked on the handles, before anything is read or computed
/// from them.
pub(super) fn check_announced(
    block: &Block,
    subject: &Subject<'_>,
    ops: &dyn Ops,
    outputs: &Tensors,
) -> Result<(), CheckError> {
    let announced: Vec<&str> = subject.announced.keys().map(String::as_str).collect();
    let returned: Vec<&str> = outputs.iter().map(|(name, _)| name).collect();
    if announced != returned {
        let reason = format!("it announced the outputs {announced:?}, but returned {returned:?}");
        return Err(wrong_shape(block, reason));
    }
    let refused = |source| ops_failed(block, source);
    for ((name, (dtype, shape)), (_, output)) in subject.announced.iter().zip(outputs.iter()) {
        let (found_dtype, found_shape) = (
            ops.dtype(output).map_err(refused)?,
            ops.shape(output).map_err(refused)?,
        );
        if *dtype != found_dtype || *shape != found_shape {
            let reason = format!(
                "the output \"{name}\" was announced as {dtype} values of shape {shape:?}, but \
                 holds {found_dtype} values of shape {found_shape:?}"
            );
            return Err(wrong_shape(block, reason));
        }
    }
    Ok(())
}

/// Holds the outputs at `point` to the reference of the block, if the subject has one.
/// Returns what held them.
fn compare_with_reference(
    block: &Block,
    subject: &Subject<'_>,
    point: &Point,
    outputs: &BTreeMap<String, Read>,
) -> Result<ValueCheck, CheckError> {
    let Some((reference, required)) = &subject.reference else {
        return Ok(ValueCheck::ConsistentOnly);
    };
    let Some(expected) = reference(point)? else {
        if *required {
            return Err(CheckError::NoReference {
                block: block.spec.id.clone(),
                kind: block.spec.kind,
            });
        }
        return Ok(ValueCheck::ConsistentOnly);
    };
    let disagrees = |reason: String| CheckError::Reference {
        block: block.spec.id.clone(),
        reason,
    };
    let mut values = ValueCheck::Reference;
    for (name, expected) in &expected {
        values = values.weaker(ValueCheck::of(expected.basis));
        let Some(output) = outputs.get(name) else {
            return Err(disagrees(format!(
                "the reference names the output \"{name}\", which the block does not give"
            )));
        };
        agrees(name, output, expected).map_err(disagrees)?;
    }
    for name in outputs.keys() {
        if !expected.contains_key(name) {
            return Err(disagrees(format!(
                "the reference gives nothing for the output \"{name}\""
            )));
        }
    }
    Ok(values)
}

/// Whether the output `found` agrees with `expected` element by element, or where it
/// does not. Whole numbers and truth values are compared as the exact numbers they are,
/// never through `f32`.
pub(super) fn agrees(name: &str, found: &Read, expected: &Expected) -> Result<(), String> {
    let values: Vec<f64> = if found.dtype == DType::F32 {
        found.values.iter().map(|value| f64::from(*value)).collect()
    } else {
        found.whole.iter().map(|value| *value as f64).collect()
    };
    if found.dtype != DType::F32 {
        // An i64 beyond 2^53 has no exact f64; it cannot be compared this way.
        if let Some(value) = found
            .whole
            .iter()
            .find(|value| value.unsigned_abs() > 1 << 53)
        {
            return Err(format!(
                "for \"{name}\" the block gives the whole number {value}, which the reference \
                 cannot hold exactly"
            ));
        }
    }
    agrees_values(name, &values, expected)
}

/// Whether `found` agrees with `expected` element by element, or where it does not.
pub(super) fn agrees_values(name: &str, found: &[f64], expected: &Expected) -> Result<(), String> {
    if expected.values.len() != found.len() || expected.allowance.len() != found.len() {
        return Err(format!(
            "for \"{name}\" the reference gives {} values and {} allowances, the block {} values",
            expected.values.len(),
            expected.allowance.len(),
            found.len()
        ));
    }
    for (place, ((found, value), allowance)) in found
        .iter()
        .zip(&expected.values)
        .zip(&expected.allowance)
        .enumerate()
    {
        if !(value.is_finite() && allowance.is_finite() && *allowance >= 0.0) {
            return Err(format!(
                "for \"{name}\", element {place}, the reference gives {value} with an allowance \
                 of {allowance}; it has to give finite numbers and an allowance of at least 0"
            ));
        }
        let difference = (found - value).abs();
        if difference.is_nan() || difference > *allowance {
            return Err(format!(
                "\"{name}\", element {place}, is {found}, the reference gives {value} (allowed \
                 difference {allowance:e}, found {difference:e})"
            ));
        }
    }
    Ok(())
}

/// Holds a layer that neither draws random numbers nor keeps a state to computing in
/// training what it computes in evaluation: same points, same bits. `trained` and
/// `evaluated` are the runs of the two subjects; points are matched by their seed.
pub(super) fn same_in_both_modes(
    block: &Block,
    trained: &[Probed],
    evaluated: &[Probed],
) -> Result<(), CheckError> {
    for run in trained.iter().filter(|run| !run.stochastic) {
        let Some(other) = evaluated.iter().find(|other| other.seed == run.seed) else {
            continue;
        };
        for (name, output) in &run.outputs {
            if !other
                .outputs
                .get(name)
                .is_some_and(|evaluated| output.same_bits(evaluated))
            {
                return Err(CheckError::Behaviour {
                    block: block.spec.id.clone(),
                    kind: block.spec.kind,
                    reason: format!(
                        "the output \"{name}\" differs between training and evaluation at the \
                         same point, although the layer draws no random numbers and keeps no \
                         state; what it is trained as would not be what is evaluated"
                    ),
                });
            }
        }
    }
    Ok(())
}

/// The reference of a loss or metric at a point: one number, compared with the single
/// output `result`.
pub(super) fn single_result(
    result: &str,
    expected: Option<Result<Expected, crate::BlockError>>,
    block: &Block,
) -> Result<Option<BTreeMap<String, Expected>>, CheckError> {
    match expected {
        None => Ok(None),
        Some(Ok(expected)) => Ok(Some(BTreeMap::from([(result.to_owned(), expected)]))),
        Some(Err(error)) => Err(CheckError::Reference {
            block: block.spec.id.clone(),
            reason: format!("its reference refused the probe: {error}"),
        }),
    }
}

/// The kind a reference is required of: a loss, a metric or a schedule.
pub(super) fn requires_reference(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Loss | BlockKind::Metric | BlockKind::Schedule
    )
}
