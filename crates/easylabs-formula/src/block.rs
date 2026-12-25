//! A formula as a block: description, example and the traits of its kind.

use crate::{
    FormulaError,
    analysis::analyze,
    evaluate::{self, Given},
    host,
    language::{FormulaKind, Input},
    parser::parse,
    program::{Operation, Program},
    shadow,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Expected,
    Forward, HostTensor, InputSpec, Layer, Loss, Metric, Ops, OutputSpec, PREDICTION, ParamDecl,
    ParamKind, ParamSpec, Params, PortTypes, Schedule, SchedulePoint, Source, TARGET, TensorHandle,
    Tensors, port_type, shape,
};
use easylabs_ir::{BlockId, DType, Dim, FormulaLimits, ParamValue, TensorType};
use std::{collections::BTreeMap, sync::Arc};

/// The largest step count a schedule computes with: 2^53. Every whole number up to it has
/// an exact `f64`; beyond it two counts could share one, and `total_steps - step` could
/// give 0 where it is 1.
const LARGEST_STEP_COUNT: u64 = 1 << 53;

/// Why a schedule refuses a count beyond [`LARGEST_STEP_COUNT`] that it reads. The script
/// made from a formula refuses it with the same words.
const STEP_NOT_EXACT: &str = "the largest step count a formula holds exactly; it refuses a \
     larger one rather than compute with a count that is not exact";

/// The name of the input of a layer formula, in the graph and in the formula.
const LAYER_INPUT: &str = "x";

/// The name of the output of a layer formula.
const LAYER_OUTPUT: &str = "out";

/// The range the tensors of the example are drawn from. It spans both signs and the
/// regions in which the functions of the language bend.
const EXAMPLE_RANGE: (f32, f32) = (-2.5, 2.5);

/// The named lengths of the tensors of the example: three rows of four numbers.
const EXAMPLE_SIZES: [(&str, usize); 2] = [("batch", 3), ("width", 4)];

/// How many possible answers the scores of a position have in the example: the length of the
/// last axis of [`EXAMPLE_SIZES`]. The target of a formula with `pick` holds the numbers
/// below it.
const EXAMPLE_ANSWERS: f32 = 4.0;

/// The number of steps the example of a schedule runs for.
const EXAMPLE_STEPS: u64 = 8;

/// The value the example states for a parameter without default, the base learning rate.
const EXAMPLE_LEARNING_RATE: f64 = 0.01;

/// The example use the acceptance check runs for a formula of `kind` that has the
/// parameters `required` without a default, in this order: what
/// [`FormulaBlock::example`] gives for such a formula. It depends on nothing else, so it can
/// be known without reading the formula. `None` for a kind formulas do not describe.
///
/// Tensors of three rows of four numbers between -2.5 and 2.5 (one `x` for a layer,
/// `prediction` and `target` for a loss or metric), eight steps, and 0.01 for every
/// parameter in `required`.
///
/// One thing only the formula itself says: whether it reads `target` with `pick`. Such a
/// formula is run with the target [`FormulaBlock::example`] states, three whole numbers
/// instead of three rows of four; the rest is the same, and it takes no more room.
pub fn language_example(kind: BlockKind, required: &[&str]) -> Option<CheckCase> {
    FormulaKind::of(kind).map(|kind| example_of(kind, required))
}

/// The example of [`language_example`] for a kind of formula.
fn example_of(kind: FormulaKind, required: &[&str]) -> CheckCase {
    let tensor = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: EXAMPLE_SIZES
                .iter()
                .map(|(name, _)| Dim::Symbol((*name).to_owned()))
                .collect(),
        },
        low: EXAMPLE_RANGE.0,
        high: EXAMPLE_RANGE.1,
    };
    let names: &[&str] = match kind {
        FormulaKind::Layer => &[LAYER_INPUT],
        FormulaKind::Loss | FormulaKind::Metric => &[PREDICTION, TARGET],
        FormulaKind::Schedule => &[],
    };
    CheckCase {
        params: required
            .iter()
            .map(|name| {
                let value = ParamValue::Float(EXAMPLE_LEARNING_RATE);
                ((*name).to_owned(), value)
            })
            .collect(),
        inputs: names
            .iter()
            .map(|name| ((*name).to_owned(), tensor.clone()))
            .collect(),
        sizes: EXAMPLE_SIZES
            .iter()
            .map(|(name, size)| ((*name).to_owned(), *size))
            .collect(),
        steps: EXAMPLE_STEPS,
        learning_rate: 0.0,
    }
}

/// A formula that was read and checked, ready to be used as a block of its kind.
///
/// It implements the trait of its kind: [`Layer`], [`Loss`], [`Metric`] or [`Schedule`].
/// The other three refuse to work with [`BlockError::Invalid`]. Parameters hold their
/// defaults until [`FormulaBlock::with_params`] states other values; a registry does that
/// for every use, see [`FormulaBlock::into_block`].
#[derive(Debug, Clone)]
pub struct FormulaBlock {
    kind: FormulaKind,
    source: Arc<str>,
    program: Arc<Program>,
    /// The value of every parameter of the program; `None` for one that has no default
    /// and was not stated yet.
    values: Vec<Option<f64>>,
    /// Whether the formula names the target of a loss or metric.
    uses_target: bool,
    /// Whether the formula reads the target as the number of the right answer, with `pick`.
    picks: bool,
    /// Whether the result has one number per element of the input.
    per_element: bool,
    limits: FormulaLimits,
}

impl FormulaBlock {
    /// Reads and checks `source`. See [`compile`](crate::compile).
    pub(crate) fn read(
        source: &str,
        kind: BlockKind,
        limits: &FormulaLimits,
    ) -> Result<Self, FormulaError> {
        let formula_kind = FormulaKind::of(kind).ok_or(FormulaError::UnsupportedKind { kind })?;
        if source.len() > limits.max_source_bytes {
            return Err(FormulaError::TooLong {
                bytes: source.len(),
                limit: limits.max_source_bytes,
            });
        }
        let program = parse(source, formula_kind, limits)?;
        let values: Vec<Option<f64>> = program
            .parameters
            .iter()
            .map(|parameter| parameter.default)
            .collect();
        let analysis = analyze(&program, &values, limits)?;
        if let Some(input) = formula_kind.required_input()
            && !analysis.uses.contains(&input)
        {
            return Err(FormulaError::MissingInput {
                kind,
                input: input.name(),
            });
        }
        if formula_kind == FormulaKind::Layer
            && let Some((position, function)) = analysis.combined
        {
            return Err(FormulaError::CombinesPositions { position, function });
        }
        if formula_kind.gives_one_number() && analysis.per_element {
            return Err(FormulaError::NotOneNumber {
                position: program.start,
                kind,
            });
        }
        Ok(Self {
            kind: formula_kind,
            source: Arc::from(source),
            uses_target: analysis.uses.contains(&Input::Target),
            picks: program.picks(),
            per_element: analysis.per_element,
            program: Arc::new(program),
            values,
            limits: *limits,
        })
    }

    /// The kind of block the formula describes.
    pub fn kind(&self) -> BlockKind {
        self.kind.block_kind()
    }

    /// The source the formula was read from.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The parameters of the formula, in the order of the source: every declared one with
    /// its default, and the base learning rate `lr` of a schedule that names it, which has
    /// no default.
    pub fn params(&self) -> Vec<ParamSpec> {
        self.program
            .parameters
            .iter()
            .map(|parameter| match parameter.default {
                Some(default) => ParamSpec::optional(
                    &parameter.name,
                    ParamKind::Float,
                    ParamValue::Float(default),
                    &parameter.summary,
                ),
                None => ParamSpec::required(&parameter.name, ParamKind::Float, &parameter.summary),
            })
            .collect()
    }

    /// The same formula with the parameter values of one use.
    ///
    /// Refused are a value outside the range the project allows for numbers in formulas
    /// and values with which the formula divides by a number too close to zero or gives a
    /// part that is not finite.
    pub fn with_params(&self, params: &Params) -> Result<Self, BlockError> {
        let limit = self.limits.max_constant;
        let mut values = Vec::with_capacity(self.program.parameters.len());
        for parameter in &self.program.parameters {
            let value = params.float(&parameter.name)?;
            if value.is_nan() || value.abs() > f64::from(limit) {
                return Err(BlockError::Param {
                    param: parameter.name.clone(),
                    reason: format!(
                        "is {value}, outside the range from -{limit} to {limit} that this \
                         project allows"
                    ),
                });
            }
            values.push(Some(value));
        }
        analyze(&self.program, &values, &self.limits).map_err(FormulaError::into_block_error)?;
        Ok(Self {
            values,
            ..self.clone()
        })
    }

    /// Whether the formula reads the target as the number of the right answer at every
    /// position, with `pick`: whole numbers, as a language model is given the next token.
    /// Every other loss or metric that names the target computes with its values.
    pub fn picks(&self) -> bool {
        self.picks
    }

    /// An example use of the formula for the acceptance check: tensors of three rows of
    /// four numbers between -2.5 and 2.5, or a run of eight steps for a schedule. The target
    /// of a formula with `pick` is one whole number from 0 to 3 for each of the rows; the
    /// check runs the first and the last of them in any case.
    ///
    /// A formula that is only defined for some inputs, such as `log(pred)`, needs an
    /// example of its own; replace [`Block::example`] after [`FormulaBlock::into_block`].
    pub fn example(&self) -> CheckCase {
        let required: Vec<&str> = self
            .program
            .parameters
            .iter()
            .filter(|parameter| parameter.default.is_none())
            .map(|parameter| parameter.name.as_str())
            .collect();
        let mut example = example_of(self.kind, &required);
        if self.picks
            && let Some(target) = example.inputs.get_mut(TARGET)
        {
            target.tensor_type.dtype = DType::I64;
            target.tensor_type.shape.pop();
            (target.low, target.high) = (0.0, EXAMPLE_ANSWERS);
        }
        example
    }

    /// The formula as a block for a [`Registry`](easylabs_api::Registry), with
    /// [`Source::Formula`] as its source and [`FormulaBlock::example`] as its example.
    ///
    /// A layer formula has the input `x` and the output `out`. The fields of the result
    /// are public: a variant of another block sets [`BlockSpec::origin`] afterwards.
    pub fn into_block(self, id: &str, title: &str, summary: &str) -> Block {
        let is_layer = self.kind == FormulaKind::Layer;
        let spec =
            BlockSpec {
                id: BlockId::new(id),
                kind: self.kind(),
                title: title.to_owned(),
                summary: summary.to_owned(),
                params: self.params(),
                inputs: Vec::from_iter(is_layer.then(|| {
                    InputSpec::wired(LAYER_INPUT, "The tensor the formula is applied to.")
                })),
                outputs: Vec::from_iter(is_layer.then(|| {
                    OutputSpec::new(LAYER_OUTPUT, "The result, in the shape of the input.")
                })),
                source: Source::Formula(self.source().to_owned()),
                origin: None,
            };
        let example = self.example();
        let factory = match self.kind {
            FormulaKind::Layer => {
                BlockFactory::layer(move |params| Ok(Box::new(self.with_params(params)?)))
            }
            FormulaKind::Loss => {
                BlockFactory::loss(move |params| Ok(Box::new(self.with_params(params)?)))
            }
            FormulaKind::Metric => {
                BlockFactory::metric(move |params| Ok(Box::new(self.with_params(params)?)))
            }
            FormulaKind::Schedule => {
                BlockFactory::schedule(move |params| Ok(Box::new(self.with_params(params)?)))
            }
        };
        Block {
            spec,
            example,
            factory,
        }
    }

    /// Refuses a call through the trait of another kind than the formula describes.
    fn used_as(&self, kind: FormulaKind) -> Result<(), BlockError> {
        if self.kind == kind {
            Ok(())
        } else {
            Err(BlockError::Invalid {
                reason: format!(
                    "this formula describes a {} and cannot be used as a {}",
                    self.kind.block_kind(),
                    kind.block_kind()
                ),
            })
        }
    }

    /// Checks the types a loss or metric formula is to compare.
    fn compares(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        computes_with(PREDICTION, prediction)?;
        if self.picks {
            picks_by(prediction, target)?;
        } else if self.uses_target {
            computes_with_target(prediction, target)?;
        }
        combined_shapes(&self.program, &prediction.shape, &target.shape)?;
        Ok(())
    }

    /// Computes the formula as a tensor.
    fn tensor(&self, ops: &mut dyn Ops, given: &Given) -> Result<TensorHandle, BlockError> {
        let minimum_divisor = host::minimum_divisor(&self.limits);
        evaluate::tensor(&self.program, &self.values, given, minimum_divisor, ops)
    }

    /// The reference of the formula for the values `given`: what the computation in `f32`
    /// should give, and how far it may lie from that.
    fn shadow(
        &self,
        given: &shadow::Given<'_>,
    ) -> Result<(Expected, Option<Vec<usize>>), BlockError> {
        let minimum_divisor = host::minimum_divisor(&self.limits);
        shadow::reference(&self.program, &self.values, given, minimum_divisor)
    }

    /// The reference of a loss or metric formula: one number.
    fn compared(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Result<Expected, BlockError> {
        let given = shadow::Given {
            prediction: Some(prediction),
            target: Some(target),
            ..shadow::Given::default()
        };
        Ok(self.shadow(&given)?.0)
    }

    /// The step counts of a schedule as `f64`.
    ///
    /// A point beyond [`SchedulePoint::MAX_COUNT`] is refused, as a script refuses it. A
    /// count the formula reads is refused beyond [`LARGEST_STEP_COUNT`], where `f64` no
    /// longer holds every whole number; a count it does not read cannot change its value.
    fn step_counts(&self, at: &SchedulePoint) -> Result<(f64, f64), BlockError> {
        if let Some((name, count)) = at.beyond_max_count() {
            return Err(BlockError::Invalid {
                reason: format!(
                    "`{name}` is {count}, more than the largest step count a schedule is \
                     given, {}; a formula refuses it as a script does, whose whole numbers end \
                     there",
                    SchedulePoint::MAX_COUNT
                ),
            });
        }
        let counts = [
            ("step", Input::Step, at.step),
            ("total_steps", Input::TotalSteps, at.total_steps),
        ];
        for (name, input, count) in counts {
            if count > LARGEST_STEP_COUNT && self.reads(input) {
                return Err(BlockError::Invalid {
                    reason: format!(
                        "`{name}` is {count}, more than {LARGEST_STEP_COUNT} (2^53), {}",
                        STEP_NOT_EXACT
                    ),
                });
            }
        }
        Ok((at.step as f64, at.total_steps as f64))
    }

    /// Whether the formula reads `input`.
    fn reads(&self, input: Input) -> bool {
        self.program
            .parts()
            .iter()
            .any(|part| part.operation == Operation::Input(input))
    }

    /// Computes a loss or metric formula.
    fn compare(
        &self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        let given = Given {
            prediction: Some(prediction),
            target: Some(target),
            ..Given::default()
        };
        self.tensor(ops, &given)
    }
}

/// Follows the shape of every part of a loss or metric formula, from the shapes of the
/// prediction and the target, and checks each operation that combines two parts.
///
/// A fold gives a single number, whatever it folds, so `mean(pred) - mean(target)` never
/// combines the two shapes. Two shapes that fit no rule of broadcasting are refused as
/// such. So is a combination whose result is larger than both operands, as `[2, 1]`
/// against `[2]` gives `[2, 2]`: it would compare every element of one with every element
/// of the other, where a loss means to compare them in pairs.
fn combined_shapes(
    program: &Program,
    prediction: &[Dim],
    target: &[Dim],
) -> Result<Vec<Dim>, BlockError> {
    let mut shapes: Vec<Vec<Dim>> = Vec::with_capacity(program.parts().len());
    for part in program.parts() {
        let shape = match part.operation {
            Operation::Input(Input::Prediction) => prediction.to_vec(),
            Operation::Input(Input::Target) => target.to_vec(),
            Operation::Input(_)
            | Operation::Number(_)
            | Operation::Parameter(_)
            | Operation::Fold(..) => Vec::new(),
            Operation::Elementwise(_, operand) => shapes[operand.index()].clone(),
            Operation::Binary(operator, left, right) => {
                let (left, right) = (&shapes[left.index()], &shapes[right.index()]);
                let combined = shape::broadcast(left, right)?;
                if &combined != left && &combined != right {
                    return Err(BlockError::Source {
                        line: Some(part.position.line),
                        column: Some(part.position.column),
                        message: format!(
                            "the operation \"{}\" combines the shapes {} and {} into {}, which \
                             pairs every element of one with every element of the other; a \
                             loss or metric compares elements in pairs of the same place",
                            operator.name(),
                            shape_text(left),
                            shape_text(right),
                            shape_text(&combined)
                        ),
                        fault: None,
                    });
                }
                combined
            }
            Operation::LogSoftmax(operand) => {
                let shape = &shapes[operand.index()];
                if shape.is_empty() {
                    return Err(BlockError::Source {
                        line: Some(part.position.line),
                        column: Some(part.position.column),
                        message: "log_softmax works along the last axis, one value for every \
                                  possible answer, but is given a single number"
                            .to_owned(),
                        fault: None,
                    });
                }
                shape.clone()
            }
            // One value is left of the last axis; that the target has one number for each of
            // the positions before it is checked first, by `picks_by`.
            Operation::Pick(values, _) => {
                let mut shape = shapes[values.index()].clone();
                if let Some(last) = shape.last_mut() {
                    *last = Dim::Fixed(1);
                }
                shape
            }
        };
        shapes.push(shape);
    }
    Ok(shapes.pop().unwrap_or_default())
}

/// A shape as a list of lengths, `[2, 1]`.
fn shape_text(shape: &[Dim]) -> String {
    let lengths: Vec<String> = shape.iter().map(ToString::to_string).collect();
    format!("[{}]", lengths.join(", "))
}

/// Refuses a tensor a formula cannot compute with.
fn computes_with(name: &str, tensor_type: &TensorType) -> Result<(), BlockError> {
    if tensor_type.dtype == DType::F32 {
        Ok(())
    } else {
        Err(BlockError::Input {
            input: name.to_owned(),
            reason: format!(
                "holds {} values, a formula computes with {} values",
                tensor_type.dtype,
                DType::F32
            ),
        })
    }
}

/// Refuses a target a formula without `pick` cannot compute with. Where the target holds
/// the number of the right answer for every position of the prediction, as with text, the
/// message says how a formula reads such numbers.
fn computes_with_target(prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
    match computes_with(TARGET, target) {
        Err(BlockError::Input { input, reason })
            if target.dtype == DType::I64 && holds_answers(prediction, target) =>
        {
            Err(BlockError::Input {
                input,
                reason: format!(
                    "{reason}; the target is the number of the right answer at every position, \
                     such as the next token: read it with pick(values, target), as in \
                     -mean(pick(log_softmax(pred), target))"
                ),
            })
        }
        other => other,
    }
}

/// Whether `target` has one number for every position of `prediction`, whose last axis
/// holds one value for every possible answer.
fn holds_answers(prediction: &TensorType, target: &TensorType) -> bool {
    prediction
        .shape
        .split_last()
        .is_some_and(|(_, positions)| positions == target.shape)
}

/// Refuses a target `pick` cannot read: it takes the number of the right answer at every
/// position of the prediction.
fn picks_by(prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
    let refused = |input: &str, reason: String| {
        Err(BlockError::Input {
            input: input.to_owned(),
            reason,
        })
    };
    if prediction.shape.is_empty() {
        return refused(
            PREDICTION,
            "is a single number; pick(values, target) needs one value for every possible \
             answer"
                .to_owned(),
        );
    }
    if target.dtype != DType::I64 {
        return refused(
            TARGET,
            format!(
                "holds {} values, but pick(values, target) needs the number of the right \
                 answer at every position, as {} values; to compute with the values of the \
                 target, leave pick out",
                target.dtype,
                DType::I64
            ),
        );
    }
    if !holds_answers(prediction, target) {
        return refused(
            TARGET,
            format!(
                "has the shape {}, but pick(values, target) needs one number for every \
                 position of the prediction: its shape {} without the last axis",
                shape_text(&target.shape),
                shape_text(&prediction.shape)
            ),
        );
    }
    Ok(())
}

impl Layer for FormulaBlock {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        self.used_as(FormulaKind::Layer)?;
        let input = port_type(inputs, LAYER_INPUT)?;
        computes_with(LAYER_INPUT, input)?;
        Ok(PortTypes::from([(LAYER_OUTPUT.to_owned(), input.clone())]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        self.used_as(FormulaKind::Layer)?;
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        self.used_as(FormulaKind::Layer)?;
        let input = call.inputs.get(LAYER_INPUT)?;
        let given = Given {
            x: Some(input),
            ..Given::default()
        };
        let result = self.tensor(ops, &given)?;
        let output = if self.per_element {
            result
        } else {
            let zeros = ops.zeros_like(input)?;
            ops.add(result, zeros)?
        };
        Ok(Tensors::one(LAYER_OUTPUT, output))
    }

    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        if self.used_as(FormulaKind::Layer).is_err() {
            return None;
        }
        let input = inputs.get(LAYER_INPUT)?;
        let given = shadow::Given {
            x: Some(input),
            ..shadow::Given::default()
        };
        Some(self.shadow(&given).map(|(expected, shape)| {
            // A result with fewer elements than the input is spread over its shape, as
            // `forward` does by adding zeros.
            let spread = if shape.as_deref() == Some(input.shape()) {
                expected
            } else {
                let count = input.shape().iter().product::<usize>();
                let pick = |list: &[f64], place: usize| list[place % list.len().max(1)];
                let values = (0..count)
                    .map(|place| pick(&expected.values, place))
                    .collect();
                let allowance = (0..count)
                    .map(|place| pick(&expected.allowance, place))
                    .collect();
                Expected::new(values, allowance).on(expected.basis)
            };
            BTreeMap::from([(LAYER_OUTPUT.to_owned(), spread)])
        }))
    }
}

impl Loss for FormulaBlock {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.used_as(FormulaKind::Loss)?;
        self.compares(prediction, target)
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.used_as(FormulaKind::Loss)?;
        self.compare(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.used_as(FormulaKind::Loss).ok()?;
        Some(self.compared(prediction, target))
    }
}

impl Metric for FormulaBlock {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.used_as(FormulaKind::Metric)?;
        self.compares(prediction, target)
    }

    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.used_as(FormulaKind::Metric)?;
        self.compare(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.used_as(FormulaKind::Metric).ok()?;
        Some(self.compared(prediction, target))
    }
}

impl Schedule for FormulaBlock {
    fn learning_rate(&mut self, ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        self.used_as(FormulaKind::Schedule)?;
        let (step, total_steps) = self.step_counts(at)?;
        let given = Given {
            step: Some(step),
            total_steps: Some(total_steps),
            ..Given::default()
        };
        let minimum_divisor = host::minimum_divisor(&self.limits);
        evaluate::number(&self.program, &self.values, &given, minimum_divisor, ops)
    }

    fn reference(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        self.used_as(FormulaKind::Schedule).ok()?;
        Some(self.step_counts(at).and_then(|(step, total_steps)| {
            let given = shadow::Given {
                step: Some(step),
                total_steps: Some(total_steps),
                ..shadow::Given::default()
            };
            Ok(self.shadow(&given)?.0)
        }))
    }
}
