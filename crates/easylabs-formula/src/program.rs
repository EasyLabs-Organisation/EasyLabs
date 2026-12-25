//! A formula after reading: its parameters and its expression as a list of parts.

use crate::{
    Position,
    language::{Elementwise, Input},
    lexer::Literal,
};
use easylabs_api::{Binary, Reduction};

/// The place of a part in [`Program::parts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PartId(usize);

impl PartId {
    /// The index of the part in [`Program::parts`].
    pub fn index(self) -> usize {
        self.0
    }
}

/// What one part of an expression computes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Operation {
    /// A number written in the source.
    Number(Literal),
    /// A value the block is given by name.
    Input(Input),
    /// The value of the parameter at this place in [`Program::parameters`].
    Parameter(usize),
    /// A function of one operand, element by element.
    Elementwise(Elementwise, PartId),
    /// A function of two operands, on matching elements.
    Binary(Binary, PartId, PartId),
    /// All elements of the operand folded into one number.
    Fold(Reduction, PartId),
    /// The logarithm of the share of each element among those along the last axis.
    LogSoftmax(PartId),
    /// Of the first operand, along the last axis, the one element whose number the second
    /// one holds. The last axis is kept with length 1. The second operand is the target.
    Pick(PartId, PartId),
}

/// One part of an expression and where it stands in the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    /// What the part computes.
    pub operation: Operation,
    /// The position that messages about this part name: the number or name itself, the
    /// sign of an operator, the name of a called function.
    pub position: Position,
}

/// A parameter of a formula.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Parameter {
    /// The name in the source and in graph and recipe files.
    pub name: String,
    /// The value for uses that state none. The base learning rate of a schedule has none.
    pub default: Option<f64>,
    /// One sentence for the form that edits the block.
    pub summary: String,
}

/// A formula after reading.
///
/// The expression is a list of parts in which every operand stands before the part that
/// uses it, and the last part is the result. Reading and computing therefore walk the list
/// once from front to back; neither recurses, however deeply an expression is nested.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Program {
    parts: Vec<Part>,
    /// The parameters, in the order of their first appearance.
    pub parameters: Vec<Parameter>,
    /// Where the expression starts.
    pub start: Position,
}

impl Program {
    /// A program without parts.
    pub fn new() -> Self {
        Self {
            parts: Vec::new(),
            parameters: Vec::new(),
            start: Position::START,
        }
    }

    /// Appends a part. Its operands are ids this method returned before, so they stand
    /// before it.
    pub fn push(&mut self, operation: Operation, position: Position) -> PartId {
        self.parts.push(Part {
            operation,
            position,
        });
        PartId(self.parts.len() - 1)
    }

    /// The parts, operands first, the result last.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Whether the formula reads the target as numbers of tokens, with `pick`.
    pub fn picks(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part.operation, Operation::Pick(..)))
    }

    /// The place of the parameter called `name`.
    pub fn parameter(&self, name: &str) -> Option<usize> {
        self.parameters
            .iter()
            .position(|parameter| parameter.name == name)
    }
}
