//! The check of a formula before anything is computed: what its parts depend on, whether
//! the parts made of numbers alone are sound, and whether the target is read in one way.

use crate::{
    FormulaError,
    host::{self, HostFault},
    language::Input,
    position::Position,
    program::{Operation, Program},
};
use easylabs_api::Binary;
use easylabs_ir::FormulaLimits;

/// What is known about a formula without running it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Analysis {
    /// The inputs the formula names.
    pub uses: Vec<Input>,
    /// Whether the result has one number per element of an input tensor, as opposed to a
    /// single number.
    pub per_element: bool,
    /// The first `mean` or `sum` of something that depends on a tensor: where it stands
    /// and its name. Such a part combines the numbers of every position of the tensor.
    pub combined: Option<(Position, &'static str)>,
}

/// How many numbers a part has. A part that combines two others has as many as the larger.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Span {
    /// One.
    Single,
    /// One per position: the last axis of the tensor has length 1.
    Position,
    /// One per element of a tensor.
    Element,
}

impl Span {
    /// Refuses the argument of `function`, called at `position`, that has no last axis to
    /// work along.
    fn along(self, function: &'static str, position: Position) -> Result<(), FormulaError> {
        let found = match self {
            Self::Element => return Ok(()),
            Self::Position => "one number per position, as pick gives it",
            Self::Single => "a single number",
        };
        Err(FormulaError::NoLastAxis {
            position,
            function,
            found,
        })
    }
}

/// What is known about one part.
#[derive(Clone, Copy)]
struct Known {
    /// The value, if it depends on numbers and known parameters only.
    value: Option<f64>,
    /// The first tensor input the part depends on.
    tensor: Option<Input>,
    /// How many numbers the part has.
    span: Span,
}

/// Checks `program` with the parameter values that are known.
///
/// Refused are a division by something that depends on a tensor, a divisor that is known
/// and too close to zero, and a part of known numbers that is not finite; an argument of
/// `log_softmax` or `pick` without a last axis; and a target that is both picked by and
/// computed with. The check runs when a formula is read, with the defaults of its
/// parameters, and again when a block is built, with the values of that use.
pub(crate) fn analyze(
    program: &Program,
    values: &[Option<f64>],
    limits: &FormulaLimits,
) -> Result<Analysis, FormulaError> {
    let minimum_divisor = host::minimum_divisor(limits);
    let mut uses = Vec::new();
    let mut combined = None;
    // The places of the target in the list of parts, and the ones among them `pick` reads.
    let mut targets: Vec<(usize, Position)> = Vec::new();
    let mut picked: Vec<(usize, Position)> = Vec::new();
    let mut known: Vec<Known> = Vec::with_capacity(program.parts().len());
    for (index, part) in program.parts().iter().enumerate() {
        let position = part.position;
        let refused = |fault: HostFault| fault.at(position);
        let entry = match part.operation {
            Operation::Number(number) => Known {
                value: Some(number.value),
                tensor: None,
                span: Span::Single,
            },
            Operation::Input(input) => {
                if !uses.contains(&input) {
                    uses.push(input);
                }
                if input == Input::Target {
                    targets.push((index, position));
                }
                Known {
                    value: None,
                    tensor: input.is_tensor().then_some(input),
                    span: if input.is_tensor() {
                        Span::Element
                    } else {
                        Span::Single
                    },
                }
            }
            Operation::Parameter(parameter) => Known {
                value: values.get(parameter).copied().flatten(),
                tensor: None,
                span: Span::Single,
            },
            Operation::Elementwise(function, operand) => {
                let operand = known[operand.index()];
                let value = operand
                    .value
                    .map(|value| host::elementwise(function, value))
                    .transpose()
                    .map_err(refused)?;
                Known { value, ..operand }
            }
            Operation::Binary(operator, left, right) => {
                let (left, right) = (known[left.index()], known[right.index()]);
                if operator == Binary::Divide {
                    if let Some(input) = right.tensor {
                        return Err(FormulaError::DivisorDependsOnInput {
                            position,
                            input: input.name(),
                        });
                    }
                    if let Some(divisor) = right.value {
                        host::divisor(divisor, minimum_divisor).map_err(refused)?;
                    }
                }
                // A number that meets a tensor becomes an f32 there.
                for (number, other) in [(left, right), (right, left)] {
                    if let (Some(value), Some(_)) = (number.value, other.tensor) {
                        host::single(value).map_err(refused)?;
                    }
                }
                let value = match (left.value, right.value) {
                    (Some(left), Some(right)) => Some(
                        host::binary(operator, left, right, minimum_divisor).map_err(refused)?,
                    ),
                    _ => None,
                };
                Known {
                    value,
                    tensor: left.tensor.or(right.tensor),
                    span: left.span.max(right.span),
                }
            }
            Operation::Fold(reduction, operand) => {
                let operand = known[operand.index()];
                if operand.tensor.is_some() && combined.is_none() {
                    combined = Some((position, reduction.name()));
                }
                Known {
                    span: Span::Single,
                    ..operand
                }
            }
            Operation::LogSoftmax(operand) => {
                let operand = known[operand.index()];
                operand.span.along("log_softmax", position)?;
                operand
            }
            Operation::Pick(values, target) => {
                let numbers = &program.parts()[target.index()];
                if numbers.operation != Operation::Input(Input::Target) {
                    return Err(FormulaError::PicksWithoutTarget {
                        position: numbers.position,
                    });
                }
                let values = known[values.index()];
                values.span.along("pick", position)?;
                picked.push((target.index(), position));
                Known {
                    span: Span::Position,
                    ..values
                }
            }
        };
        known.push(entry);
    }
    if let Some((_, pick)) = picked.first() {
        // Both lists follow the order of the parts, so one walk over them finds the first
        // mention of the target that no `pick` reads.
        let mut read = picked.iter().map(|(target, _)| *target).peekable();
        for (index, position) in targets {
            if read.next_if_eq(&index).is_none() {
                return Err(FormulaError::TargetReadTwoWays {
                    position,
                    picked: *pick,
                });
            }
        }
    }
    Ok(Analysis {
        uses,
        per_element: known
            .last()
            .is_some_and(|result| result.span != Span::Single),
        combined,
    })
}
