//! The acceptance check of each kind of block.

use super::{
    CheckError, CheckSettings, Coverage, GradientCheck, ValueCheck,
    function::{
        Checked, Instance, Probed, Subject, agrees_values, check_again, check_function,
        requires_reference, same_in_both_modes, single_result,
    },
    observed::{KeptStates, ObservedOps},
    point::Point,
    probe::{
        Concrete, Probe, Read, block_failed, example, not_deterministic, not_finite, ops_failed,
        same_bits, wrong_shape,
    },
};
use crate::{
    Block, BlockError, BlockFactory, Evaluation, Expected, Forward, Generator, HostTensor, LOGITS,
    Layer, Loss, Metric, Ops, OpsError, PARAMETER, PREDICTION, ParamGroup, ParamStep, PortTypes,
    Schedule, SchedulePoint, StepInfo, TARGET, TensorHandle, Tensors, shape,
};
use easylabs_ir::{DType, TensorType};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Not,
    rc::Rc,
};

/// The name under which the single result of a loss, metric or sampler is checked.
const RESULT: &str = "result";

/// How often one instance is called at every probe point in turn (rule 3).
const ROUNDS: usize = 3;

/// What the check of a kind found.
pub(super) struct Found {
    pub gradient: GradientCheck,
    pub values: ValueCheck,
    pub coverage: Coverage,
}

impl Found {
    fn without_gradient(values: ValueCheck) -> Self {
        Self {
            gradient: GradientCheck::NotApplicable,
            values,
            coverage: Coverage::default(),
        }
    }
}

/// Runs the check that fits the kind of the block.
pub(super) fn check(probe: &mut Probe<'_, '_>) -> Result<Found, CheckError> {
    match &probe.block.factory {
        BlockFactory::Layer(_) => at_all_sizes(probe, layer_subjects),
        BlockFactory::Loss(_) => at_all_sizes(probe, loss_subjects),
        BlockFactory::Metric(_) => at_all_sizes(probe, metric_subjects),
        BlockFactory::Optimizer(_) => {
            optimizer(probe)?;
            Ok(Found::without_gradient(ValueCheck::ConsistentOnly))
        }
        BlockFactory::Schedule(_) => {
            let values = schedule(probe)?;
            Ok(Found::without_gradient(values))
        }
        BlockFactory::Sampler(_) => {
            let mut found = at_all_sizes(probe, sampler_subjects)?;
            found.gradient = GradientCheck::NotApplicable;
            Ok(found)
        }
    }
}

/// The further lengths every named length is probed at, one name at a time: 1, one more
/// than its value, and a length drawn from the seed between two more and twice its value
/// plus two.
fn further_sizes(sizes: &BTreeMap<String, usize>, seed: u64) -> Vec<BTreeMap<String, usize>> {
    let mut further = Vec::new();
    for (name, size) in sizes {
        let mut generator = Generator::for_name(seed, &format!("size/{name}"));
        let drawn = size
            .saturating_add(2)
            .saturating_add((generator.next_u64() % (*size as u64 + 1)) as usize);
        let mut lengths = vec![1, size.saturating_add(1), drawn];
        lengths.sort_unstable();
        lengths.dedup();
        for length in lengths.into_iter().filter(|length| length != size) {
            let mut other = sizes.clone();
            other.insert(name.clone(), length);
            further.push(other);
        }
    }
    further
}

/// Checks the subjects of a block at the named lengths of its example and at further
/// lengths (see [`further_sizes`]), each with one random point and the special places;
/// holds a layer to computing the same in training and evaluation; then calls one
/// instance at every point of every length in turn, [`ROUNDS`] times over, a loss or a
/// metric with what its earlier calls kept.
///
/// A block that is right only for the lengths of its example is found at the further
/// lengths: its shape check accepts other lengths, as they are named, so it has to compute
/// them too. A block that refuses a length with an error of its own, as one whose
/// parameters fix that length, is not held to it.
fn at_all_sizes<'a>(
    probe: &mut Probe<'a, '_>,
    subjects_at: impl Fn(&'a Block, &BTreeMap<String, usize>) -> Result<Vec<Subject<'a>>, CheckError>,
) -> Result<Found, CheckError> {
    let block = probe.block;
    let sizes = &block.example.sizes;
    let mut coverage = Coverage::default();
    let mut gradient = None;
    let mut values = None;
    let mut runs: Vec<(Subject<'a>, Vec<Probed>)> = Vec::new();
    for mut subject in subjects_at(block, sizes)? {
        let checked = check_function(probe, &mut subject)?;
        gradient.get_or_insert(checked.gradient.clone());
        note(&subject, &checked, &mut coverage, &mut values);
        runs.push((subject, checked.probed));
    }
    same_in_both_modes_of(block, &runs)?;
    let settings = CheckSettings {
        points: 1,
        ..*probe.settings
    };
    for other_sizes in further_sizes(sizes, probe.settings.seed) {
        let mut other = Probe {
            block,
            make_ops: &mut *probe.make_ops,
            settings: &settings,
        };
        let mut found = Vec::new();
        let mut refused = false;
        for mut subject in subjects_at(block, &other_sizes)? {
            match check_function(&mut other, &mut subject) {
                Ok(checked) => {
                    note(&subject, &checked, &mut coverage, &mut values);
                    found.push((subject, checked.probed));
                }
                Err(CheckError::Block { .. }) => {
                    refused = true;
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        if refused {
            continue;
        }
        same_in_both_modes_of(block, &found)?;
        runs.extend(found);
    }
    if let Some((first, _)) = runs.first() {
        let mut instance = (first.build)()?;
        // The number of a loss or a metric depends on its two tensors alone. In a run, what
        // it keeps at one call is there at the next one, so it is here as well. The state of
        // a layer or a sampler is part of what it computes: those start without one.
        let carries = matches!(
            block.factory,
            BlockFactory::Loss(_) | BlockFactory::Metric(_)
        );
        let kept = KeptStates::default();
        let fresh_ops = &mut *probe.make_ops;
        let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
            let ops = fresh_ops(seed)?;
            if !carries {
                return Ok(ops);
            }
            Ok(Box::new(ObservedOps::carrying(ops, Rc::clone(&kept))?))
        };
        let mut again = Probe {
            block,
            make_ops: &mut make_ops,
            settings: probe.settings,
        };
        for _ in 0..ROUNDS {
            for (subject, probed) in &runs {
                coverage.calls_of_one_instance +=
                    check_again(&mut again, subject, instance.as_mut(), probed)?;
            }
        }
    }
    Ok(Found {
        gradient: gradient.unwrap_or(GradientCheck::NotApplicable),
        values: values.unwrap_or(ValueCheck::ConsistentOnly),
        coverage,
    })
}

/// Adds what the check of one subject covered, and what held its values.
fn note(
    subject: &Subject<'_>,
    checked: &Checked,
    coverage: &mut Coverage,
    values: &mut Option<ValueCheck>,
) {
    coverage.add(&checked.coverage);
    if subject.reference.is_some() {
        let found = checked.values;
        *values = Some(values.map_or(found, |before| before.weaker(found)));
    }
}

/// Holds the trained and the evaluated subject of a layer, at the same lengths, to the
/// same bits (rule 10).
fn same_in_both_modes_of(
    block: &Block,
    runs: &[(Subject<'_>, Vec<Probed>)],
) -> Result<(), CheckError> {
    let trained = runs
        .iter()
        .find(|(subject, _)| subject.training && subject.differentiable);
    let evaluated = runs.iter().find(|(subject, _)| !subject.training);
    if let (Some((_, trained)), Some((_, evaluated))) = (trained, evaluated)
        && matches!(block.factory, BlockFactory::Layer(_))
    {
        same_in_both_modes(block, trained, evaluated)?;
    }
    Ok(())
}
/// Requires the example to state exactly the tensors called `names`.
fn tensors_of_example(
    block: &Block,
    names: &[&str],
    sizes: &BTreeMap<String, usize>,
) -> Result<Vec<Concrete>, CheckError> {
    let needed: BTreeSet<&str> = names.iter().copied().collect();
    let stated: BTreeSet<&str> = block.example.inputs.keys().map(String::as_str).collect();
    if needed != stated {
        let reason = format!("it has to state the tensors {needed:?}, but states {stated:?}");
        return Err(example(block, reason));
    }
    names
        .iter()
        .map(|name| Concrete::of(block, name, sizes))
        .collect()
}

/// The type the example states for the tensor called `name`.
fn stated_type<'a>(block: &'a Block, name: &str) -> Result<&'a TensorType, CheckError> {
    block
        .example
        .inputs
        .get(name)
        .map(|input| &input.tensor_type)
        .ok_or_else(|| example(block, format!("it does not state the tensor \"{name}\"")))
}

/// The error for a reference that refused a probe.
fn reference_refused(block: &Block, error: &BlockError) -> CheckError {
    CheckError::Reference {
        block: block.spec.id.clone(),
        reason: format!("its reference refused the probe: {error}"),
    }
}

/// A layer, built and prepared, as an instance of the check.
struct LayerInstance<'b> {
    block: &'b Block,
    layer: Box<dyn Layer>,
}

impl Instance for LayerInstance<'_> {
    fn call(
        &mut self,
        ops: &mut dyn Ops,
        inputs: &Tensors,
        params: &Tensors,
        training: bool,
    ) -> Result<Tensors, CheckError> {
        let call = Forward {
            inputs,
            params,
            training,
        };
        self.layer
            .forward(ops, &call)
            .map_err(|source| block_failed(self.block, source))
    }
}

fn layer_subjects<'b>(
    block: &'b Block,
    sizes: &BTreeMap<String, usize>,
) -> Result<Vec<Subject<'b>>, CheckError> {
    let case = &block.example;
    let failed = |source: BlockError| block_failed(block, source);
    let names: Vec<&str> = block
        .spec
        .inputs
        .iter()
        .map(|input| input.name.as_str())
        .collect();
    let inputs = tensors_of_example(block, &names, sizes)?;
    let types: PortTypes = case
        .inputs
        .iter()
        .map(|(name, input)| (name.clone(), input.tensor_type.clone()))
        .collect();

    let layer = block.build_layer(&case.params)?;
    let inferred = layer.infer(&types).map_err(failed)?;
    let listed: BTreeSet<&str> = block
        .spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    let returned: BTreeSet<&str> = inferred.keys().map(String::as_str).collect();
    if listed != returned {
        let reason = format!(
            "its description lists the outputs {listed:?}, but its shape check returns {returned:?}"
        );
        return Err(wrong_shape(block, reason));
    }
    let mut announced = BTreeMap::new();
    for (name, tensor_type) in &inferred {
        let shape = shape::resolve(&tensor_type.shape, sizes)
            .map_err(|fault| example(block, format!("the output \"{name}\": {fault}")))?;
        announced.insert(name.clone(), (tensor_type.dtype, shape));
    }
    let params = layer.declare_params(&types).map_err(failed)?;
    let names: Vec<&str> = params.iter().map(|param| param.name.as_str()).collect();
    if let Some(name) = names
        .iter()
        .enumerate()
        .find_map(|(place, name)| names[..place].contains(name).then_some(*name))
    {
        return Err(failed(BlockError::Invalid {
            reason: format!("it declares the trainable tensor \"{name}\" twice"),
        }));
    }

    // Every instance is built anew and taken through the course of a plan: shape check and
    // declaration on the same instance, then the computation.
    let build = move |types: PortTypes| {
        move || -> Result<Box<dyn Instance + 'b>, CheckError> {
            Ok(Box::new(LayerInstance {
                block,
                layer: prepared_layer(block, &types)?,
            }))
        }
    };
    let reference_types = types.clone();
    let reference = move |point: &Point| -> Result<Option<BTreeMap<String, Expected>>, CheckError> {
        let layer = prepared_layer(block, &reference_types)?;
        match layer.reference(&point.inputs, &point.params) {
            None => Ok(None),
            Some(Ok(expected)) => Ok(Some(expected)),
            Some(Err(error)) => Err(reference_refused(block, &error)),
        }
    };
    let trained = Subject {
        inputs: inputs.clone(),
        params: params.clone(),
        announced: announced.clone(),
        differentiable: true,
        training: true,
        build: Box::new(build(types.clone())),
        accept: Subject::accept_all(),
        reference: None,
        during: "",
    };
    let evaluated = Subject {
        inputs,
        params,
        announced,
        differentiable: false,
        training: false,
        build: Box::new(build(types)),
        accept: Subject::accept_all(),
        reference: Some((Box::new(reference), false)),
        during: " when the layer is evaluated rather than trained",
    };
    Ok(vec![trained, evaluated])
}

/// The layer of the example, built and taken through its shape check and the declaration
/// of its trainable tensors, as a plan does before it computes with it.
fn prepared_layer(block: &Block, types: &PortTypes) -> Result<Box<dyn Layer>, CheckError> {
    let failed = |source: BlockError| block_failed(block, source);
    let layer = block.build_layer(&block.example.params)?;
    layer.infer(types).map_err(failed)?;
    layer.declare_params(types).map_err(failed)?;
    Ok(layer)
}

/// A loss or a metric, built, as an instance of the check.
enum Comparing {
    Loss(Box<dyn Loss>),
    Metric(Box<dyn Metric>),
}

struct ComparisonInstance<'b> {
    block: &'b Block,
    comparing: Comparing,
}

impl Instance for ComparisonInstance<'_> {
    fn call(
        &mut self,
        ops: &mut dyn Ops,
        inputs: &Tensors,
        _params: &Tensors,
        _training: bool,
    ) -> Result<Tensors, CheckError> {
        let failed = |source: BlockError| block_failed(self.block, source);
        let prediction = inputs.get(PREDICTION).map_err(failed)?;
        let target = inputs.get(TARGET).map_err(failed)?;
        let result = match &mut self.comparing {
            Comparing::Loss(loss) => loss.loss(ops, prediction, target),
            Comparing::Metric(metric) => metric.measure(ops, prediction, target),
        }
        .map_err(failed)?;
        Ok(Tensors::one(RESULT, result))
    }
}

/// Builds the loss (`differentiable`) or metric of the example.
fn comparing(block: &Block, differentiable: bool) -> Result<Comparing, CheckError> {
    let params = &block.example.params;
    Ok(if differentiable {
        Comparing::Loss(block.build_loss(params)?)
    } else {
        Comparing::Metric(block.build_metric(params)?)
    })
}

fn loss_subjects<'b>(
    block: &'b Block,
    sizes: &BTreeMap<String, usize>,
) -> Result<Vec<Subject<'b>>, CheckError> {
    comparison_subjects(block, sizes, true)
}

fn metric_subjects<'b>(
    block: &'b Block,
    sizes: &BTreeMap<String, usize>,
) -> Result<Vec<Subject<'b>>, CheckError> {
    comparison_subjects(block, sizes, false)
}

/// The subject of a loss (`differentiable`) or a metric: both turn a prediction and a
/// target into one number, and both are held to their reference.
fn comparison_subjects<'b>(
    block: &'b Block,
    sizes: &BTreeMap<String, usize>,
    differentiable: bool,
) -> Result<Vec<Subject<'b>>, CheckError> {
    let failed = |source: BlockError| block_failed(block, source);
    let inputs = tensors_of_example(block, &[PREDICTION, TARGET], sizes)?;
    let (prediction, target) = (stated_type(block, PREDICTION)?, stated_type(block, TARGET)?);
    match comparing(block, differentiable)? {
        Comparing::Loss(loss) => loss.accepts(prediction, target).map_err(failed)?,
        Comparing::Metric(metric) => metric.accepts(prediction, target).map_err(failed)?,
    }
    let reference = move |point: &Point| -> Result<Option<BTreeMap<String, Expected>>, CheckError> {
        let tensor = |name: &str| {
            point.inputs.get(name).ok_or_else(|| {
                example(block, format!("the probe point holds no tensor \"{name}\""))
            })
        };
        let (prediction, target) = (tensor(PREDICTION)?, tensor(TARGET)?);
        let expected = match comparing(block, differentiable)? {
            Comparing::Loss(loss) => loss.reference(prediction, target),
            Comparing::Metric(metric) => metric.reference(prediction, target),
        };
        single_result(RESULT, expected, block)
    };
    Ok(vec![Subject {
        inputs,
        params: Vec::new(),
        announced: BTreeMap::from([(RESULT.to_owned(), (DType::F32, Vec::new()))]),
        differentiable,
        training: differentiable,
        build: Box::new(move || -> Result<Box<dyn Instance + 'b>, CheckError> {
            Ok(Box::new(ComparisonInstance {
                block,
                comparing: comparing(block, differentiable)?,
            }))
        }),
        accept: Subject::accept_all(),
        reference: Some((Box::new(reference), requires_reference(block.spec.kind))),
        during: "",
    }])
}

/// A sampler, built, as an instance of the check.
struct SamplerInstance<'b> {
    block: &'b Block,
    sampler: Box<dyn crate::Sampler>,
}

impl Instance for SamplerInstance<'_> {
    fn call(
        &mut self,
        ops: &mut dyn Ops,
        inputs: &Tensors,
        _params: &Tensors,
        _training: bool,
    ) -> Result<Tensors, CheckError> {
        let failed = |source: BlockError| block_failed(self.block, source);
        let logits = inputs.get(LOGITS).map_err(failed)?;
        let tokens = self.sampler.sample(ops, logits).map_err(failed)?;
        Ok(Tensors::one(RESULT, tokens))
    }
}

fn sampler_subjects<'b>(
    block: &'b Block,
    sizes: &BTreeMap<String, usize>,
) -> Result<Vec<Subject<'b>>, CheckError> {
    let case = &block.example;
    let inputs = tensors_of_example(block, &[LOGITS], sizes)?;
    let logits = inputs
        .first()
        .filter(|logits| logits.dtype == DType::F32)
        .ok_or_else(|| example(block, "the scores have to be floating point numbers"))?;
    let Some((vocabulary, positions)) = logits.shape.split_last() else {
        return Err(example(
            block,
            "the scores need the vocabulary as their last axis",
        ));
    };
    let vocabulary = *vocabulary;
    Ok(vec![Subject {
        announced: BTreeMap::from([(RESULT.to_owned(), (DType::I64, positions.to_vec()))]),
        inputs,
        params: Vec::new(),
        differentiable: false,
        training: false,
        build: Box::new(move || -> Result<Box<dyn Instance + 'b>, CheckError> {
            Ok(Box::new(SamplerInstance {
                block,
                sampler: block.build_sampler(&case.params)?,
            }))
        }),
        // Every run, at every probe point, chooses tokens of the vocabulary.
        accept: Box::new(move |outputs: &BTreeMap<String, Read>| {
            let chosen = outputs.get(RESULT).map(|tokens| tokens.whole.as_slice());
            let outside = |token: &&i64| {
                usize::try_from(**token)
                    .is_ok_and(|token| token < vocabulary)
                    .not()
            };
            if let Some(token) = chosen.unwrap_or_default().iter().find(outside) {
                let reason =
                    format!("it chose the token {token}, the vocabulary has {vocabulary} entries");
                return Err(wrong_shape(block, reason));
            }
            Ok(())
        }),
        reference: None,
        during: "",
    }])
}

/// Every run of up to this many steps is asked about at every step.
const SHORT_RUNS: u64 = 64;

/// The runs of the example and its longer variants are asked about at every step up to
/// this length.
const FULL_RUN: u64 = 4096;

/// Long runs asked about: 2^20, 2^40 and 2^53 steps, the most a count in `f64` holds
/// exactly.
const LONG_RUNS: [u64; 3] = [1 << 20, 1 << 40, 1 << 53];

/// How many steps drawn from the seed a run longer than [`FULL_RUN`] is asked about,
/// beyond its first three, its middle and its last three.
const DRAWN_STEPS: u64 = 64;

/// The runs a schedule is probed with, with the steps asked about in each: every run of 1
/// to [`SHORT_RUNS`] steps, the example, one step longer, twice as long and one more, and
/// the [`LONG_RUNS`].
fn schedule_runs(steps: u64, seed: u64) -> Vec<(u64, Vec<u64>)> {
    // The example and its longer variants first: a fault there is reported for them.
    let mut lengths: Vec<u64> = vec![
        steps,
        steps.saturating_add(1),
        steps.saturating_mul(2).saturating_add(1),
    ];
    for length in (1..=SHORT_RUNS).chain(LONG_RUNS) {
        if !lengths.contains(&length) {
            lengths.push(length);
        }
    }
    lengths.dedup();
    lengths
        .into_iter()
        .map(|length| {
            let asked: Vec<u64> = if length <= FULL_RUN {
                (0..length).collect()
            } else {
                let mut generator = Generator::for_name(seed, &format!("schedule/{length}"));
                let mut asked = vec![0, 1, 2, length / 2, length - 3, length - 2, length - 1];
                asked.extend((0..DRAWN_STEPS).map(|_| generator.next_u64() % length));
                asked.sort_unstable();
                asked.dedup();
                asked
            };
            (length, asked)
        })
        .collect()
}

/// Holds a schedule to the rules of its kind and to its reference; returns what held it.
fn schedule(probe: &mut Probe<'_, '_>) -> Result<ValueCheck, CheckError> {
    let block = probe.block;
    let case = &block.example;
    tensors_of_example(block, &[], &case.sizes)?;
    if case.steps == 0 {
        return Err(example(block, "it states 0 steps, at least 1 is needed"));
    }
    let mut runs = schedule_runs(case.steps, probe.settings.seed);
    // A schedule may refuse a length of run with an error of its own, as one whose warm-up
    // is longer than the run: at the first step already. The example and its longer
    // variants it has to serve; a run it begins it has to serve to the end.
    let required = [
        case.steps,
        case.steps.saturating_add(1),
        case.steps.saturating_mul(2).saturating_add(1),
    ];
    let mut kept = Vec::with_capacity(runs.len());
    for (length, asked) in runs {
        if !required.contains(&length) {
            let mut schedule = block.build_schedule(&case.params)?;
            let mut ops = probe.fresh_ops(probe.settings.seed)?;
            let first = SchedulePoint {
                step: 0,
                total_steps: length,
            };
            if schedule.learning_rate(ops.as_mut(), &first).is_err() {
                continue;
            }
        }
        kept.push((length, asked));
    }
    runs = kept;
    // A fresh instance per run, twice; then one instance for all runs in turn.
    let mut fresh = Vec::with_capacity(runs.len());
    for (length, asked) in &runs {
        let mut schedule = block.build_schedule(&case.params)?;
        let first = ask_schedule(probe, schedule.as_mut(), *length, asked)?;
        let mut schedule = block.build_schedule(&case.params)?;
        if !same_bits(
            &first,
            &ask_schedule(probe, schedule.as_mut(), *length, asked)?,
        ) {
            return Err(not_deterministic(
                block,
                format!("the learning rate in a run of {length} steps"),
            ));
        }
        fresh.push(first);
    }
    let mut reused = block.build_schedule(&case.params)?;
    for ((length, asked), first) in runs.iter().zip(&fresh) {
        if !same_bits(
            first,
            &ask_schedule(probe, reused.as_mut(), *length, asked)?,
        ) {
            return Err(not_deterministic(
                block,
                format!(
                    "the learning rate in a run of {length} steps, asked of an instance that was \
                     asked about other runs before"
                ),
            ));
        }
    }
    let schedule = block.build_schedule(&case.params)?;
    let mut values = ValueCheck::Reference;
    for ((length, asked), rates) in runs.iter().zip(&fresh) {
        for (step, rate) in asked.iter().zip(rates) {
            let at = SchedulePoint {
                step: *step,
                total_steps: *length,
            };
            let disagrees = |reason: String| CheckError::Reference {
                block: block.spec.id.clone(),
                reason: format!("at step {step} of a run of {length} steps: {reason}"),
            };
            match schedule.reference(&at) {
                None => {
                    return Err(CheckError::NoReference {
                        block: block.spec.id.clone(),
                        kind: block.spec.kind,
                    });
                }
                Some(Err(error)) => return Err(reference_refused(block, &error)),
                Some(Ok(expected)) => {
                    values = values.weaker(ValueCheck::of(expected.basis));
                    agrees_values("learning rate", &[f64::from(*rate)], &expected)
                        .map_err(disagrees)?;
                }
            }
        }
    }
    Ok(values)
}

/// Asks `schedule` about the steps `asked` of a run of `length` steps, in order, with
/// fresh tensor operations, and holds every rate to being finite and at least 0.
fn ask_schedule(
    probe: &mut Probe<'_, '_>,
    schedule: &mut dyn Schedule,
    length: u64,
    asked: &[u64],
) -> Result<Vec<f32>, CheckError> {
    let block = probe.block;
    let mut ops = probe.fresh_ops(probe.settings.seed)?;
    let mut rates = Vec::with_capacity(asked.len());
    for step in asked {
        let at = SchedulePoint {
            step: *step,
            total_steps: length,
        };
        let rate = schedule
            .learning_rate(ops.as_mut(), &at)
            .map_err(|source| block_failed(block, source))?;
        let place = format!("step {step} of a run of {length} steps");
        if !rate.is_finite() {
            return Err(not_finite(block, format!("the learning rate at {place}")));
        }
        if rate < 0.0 {
            return Err(CheckError::Behaviour {
                block: block.spec.id.clone(),
                kind: block.spec.kind,
                reason: format!("its learning rate at {place} is {rate}, below 0"),
            });
        }
        rates.push(rate);
    }
    Ok(rates)
}

/// The names of the tensors an optimizer is probed with: one instance is given a single
/// tensor, another two at once. Both go through [`Optimizer::step_all`], the only form a
/// session calls, each with tensor operations of its own.
const SINGLE: &str = "check/single";
const ALL: [&str; 2] = ["check/first", "check/second"];

fn optimizer(probe: &mut Probe<'_, '_>) -> Result<(), CheckError> {
    let block = probe.block;
    let case = &block.example;
    let inputs = tensors_of_example(block, &[PARAMETER], &case.sizes)?;
    let parameter = inputs
        .first()
        .filter(|parameter| parameter.dtype == DType::F32)
        .ok_or_else(|| {
            example(
                block,
                "the trainable tensor has to hold floating point numbers",
            )
        })?;
    if case.steps == 0 {
        return Err(example(block, "it states 0 steps, at least 1 is needed"));
    }
    if !(case.learning_rate.is_finite() && case.learning_rate > 0.0) {
        return Err(example(
            block,
            "its learning rate has to be a finite number above 0, so that a step moves",
        ));
    }
    let first = optimizer_run(probe, parameter)?;
    let second = optimizer_run(probe, parameter)?;
    for (step, (one, other)) in first.iter().zip(&second).enumerate() {
        if !same_bits(one, other) {
            return Err(not_deterministic(
                block,
                format!("the result of step {step}"),
            ));
        }
    }
    Ok(())
}

/// Runs the optimizer of the example for its number of steps from random values, once on
/// a single tensor and once, as another instance with tensor operations of its own, on two
/// tensors at once. The loss is [`half_squared_norm`]: the gradients handed over at a step
/// are those of the loss at the current values, the same that evaluating it again there
/// gives. Returns, per step, the new values of all probed tensors in one list.
fn optimizer_run(
    probe: &mut Probe<'_, '_>,
    parameter: &Concrete,
) -> Result<Vec<Vec<f32>>, CheckError> {
    let block = probe.block;
    let seed = probe.settings.seed;
    let refused = |source| ops_failed(block, source);
    let mut generator = Generator::for_name(seed, "optimizer");
    let mut starts = Vec::with_capacity(3);
    for _ in 0..3 {
        starts.push(parameter.sample(&mut generator).map_err(refused)?);
    }
    let groups: [(&[&str], &[HostTensor]); 2] = [(&[SINGLE], &starts[..1]), (&ALL, &starts[1..])];
    let mut trace: Vec<Vec<f32>> = Vec::new();
    for (names, starts) in groups {
        let steps = optimizer_group(probe, parameter, names, starts)?;
        if trace.is_empty() {
            trace = steps;
        } else {
            for (step, values) in trace.iter_mut().zip(steps) {
                step.extend(values);
            }
        }
    }
    Ok(trace)
}

/// Runs one instance of the optimizer on the tensors `names`, starting at `starts`, with
/// tensor operations of its own, and holds every step to the rules of an optimizer.
fn optimizer_group(
    probe: &mut Probe<'_, '_>,
    parameter: &Concrete,
    names: &[&str],
    starts: &[HostTensor],
) -> Result<Vec<Vec<f32>>, CheckError> {
    let block = probe.block;
    let case = &block.example;
    let refused = |source| ops_failed(block, source);
    let failed = |source: BlockError| block_failed(block, source);
    let behaves = |reason: String| CheckError::Behaviour {
        block: block.spec.id.clone(),
        kind: block.spec.kind,
        reason,
    };
    let mut ops = probe.fresh_ops(probe.settings.seed)?;
    let ops = ops.as_mut();
    let mut optimizer = block.build_optimizer(&case.params)?;
    let mut values = Vec::with_capacity(names.len());
    for start in starts {
        values.push(ops.tensor(start).map_err(refused)?);
    }
    let mut trace = Vec::new();
    for step in 0..case.steps {
        let info = StepInfo {
            step,
            learning_rate: case.learning_rate,
        };
        let evaluation = half_squared_norm(ops, &values).map_err(failed)?;
        let mut before = Vec::with_capacity(names.len());
        for (value, gradient) in values.iter().zip(&evaluation.gradients) {
            before.push((
                ops.read(*value).map_err(refused)?,
                ops.read(*gradient).map_err(refused)?,
            ));
        }
        let steps: Vec<ParamStep<'_>> = names
            .iter()
            .zip(values.iter().zip(&evaluation.gradients))
            .map(|(name, (value, gradient))| ParamStep {
                name,
                group: ParamGroup::Weight,
                value: *value,
                gradient: *gradient,
            })
            .collect();
        let renewed = optimizer
            .step_all(ops, &steps, &info, &mut half_squared_norm)
            .map_err(failed)?;
        if renewed.len() != steps.len() {
            let reason = format!(
                "it was given {} trainable tensors at once and returned {}",
                steps.len(),
                renewed.len()
            );
            return Err(wrong_shape(block, reason));
        }

        let mut read = Vec::new();
        for ((name, tensor), (old, gradient)) in names.iter().zip(&renewed).zip(&before) {
            let result = Read::of(ops, *tensor).map_err(refused)?;
            if result.dtype != DType::F32 || result.shape != parameter.shape {
                let reason = format!(
                    "the tensor \"{name}\" holds {} values of shape {:?}, but the optimizer \
                     returned {} values of shape {:?}",
                    DType::F32,
                    parameter.shape,
                    result.dtype,
                    result.shape
                );
                return Err(wrong_shape(block, reason));
            }
            if !result.is_finite() {
                let what = format!("the new values of the tensor \"{name}\" after step {step}");
                return Err(not_finite(block, what));
            }
            let moved = result
                .values
                .iter()
                .zip(old)
                .any(|(new, old)| new.to_bits() != old.to_bits());
            if !moved && gradient.iter().any(|slope| *slope != 0.0) {
                return Err(behaves(format!(
                    "it left the tensor \"{name}\" unchanged at step {step}, although its \
                     gradient is not 0 and the learning rate is {}",
                    case.learning_rate
                )));
            }
            if step == 0 && gradient.iter().any(|slope| *slope != 0.0) {
                // The change of the loss the step makes, to first order.
                let slope: f64 = result
                    .values
                    .iter()
                    .zip(old)
                    .zip(gradient)
                    .map(|((new, old), slope)| {
                        (f64::from(*new) - f64::from(*old)) * f64::from(*slope)
                    })
                    .sum();
                if slope.is_nan() || slope >= 0.0 {
                    return Err(behaves(format!(
                        "its first step moves the tensor \"{name}\" along its gradient, uphill, \
                         rather than against it (change times gradient is {slope:e})"
                    )));
                }
            }
            read.extend(result.values);
        }
        trace.push(read);
        values = renewed;
    }
    Ok(trace)
}

/// The loss an optimizer can evaluate again during the check: half the sum of the squares
/// of all tensors. Its gradient with respect to each tensor is the tensor itself.
fn half_squared_norm(ops: &mut dyn Ops, at: &[TensorHandle]) -> Result<Evaluation, BlockError> {
    let mut loss = ops.scalar(0.0)?;
    for tensor in at {
        let squares = ops.square(*tensor)?;
        let total = ops.sum(squares)?;
        let half = ops.mul_scalar(total, 0.5)?;
        loss = ops.add(loss, half)?;
    }
    Ok(Evaluation {
        loss,
        gradients: at.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schedule_is_asked_about_runs_of_several_lengths() {
        let runs = schedule_runs(4, 0);
        let lengths: Vec<u64> = runs.iter().map(|(length, _)| *length).collect();
        // Every short run, the example and its longer variants, and the long runs.
        for length in (1..=SHORT_RUNS).chain([4, 5, 9]).chain(LONG_RUNS) {
            assert!(lengths.contains(&length), "{length}");
        }
        let five = runs.iter().find(|(length, _)| *length == 5).unwrap();
        assert_eq!(five.1, [0, 1, 2, 3, 4]);
        for long in LONG_RUNS {
            let asked = &runs.iter().find(|(length, _)| *length == long).unwrap().1;
            assert_eq!(asked.first(), Some(&0));
            assert_eq!(asked.last(), Some(&(long - 1)));
            assert!(
                asked.len() > 7 + DRAWN_STEPS as usize / 2,
                "{long}: {asked:?}"
            );
        }
    }

    #[test]
    fn every_named_length_is_probed_at_one_longer_and_at_a_drawn_one() {
        let sizes = BTreeMap::from([("batch".to_owned(), 3), ("seq".to_owned(), 2)]);
        let further = further_sizes(&sizes, 0);
        let batches: Vec<usize> = further
            .iter()
            .filter(|other| other["seq"] == 2)
            .map(|other| other["batch"])
            .collect();
        assert!(batches.contains(&1) && batches.contains(&4), "{batches:?}");
        assert!(
            batches.iter().any(|batch| (5..=8).contains(batch)),
            "{batches:?}"
        );
        assert!(!batches.contains(&3));
    }
}
