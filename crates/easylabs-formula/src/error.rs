//! Why a formula was refused when it was read.

use crate::{Position, host::HostFault};
use easylabs_api::{BlockError, BlockKind, SourceFault, closest_name};

/// Why a formula was refused when it was read. Each kind has a stable code for messages
/// and documentation; a fault that belongs to a place in the source states its position.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FormulaError {
    /// Formulas cannot describe a block of this kind.
    #[error(
        "a formula cannot describe a block of the kind \"{kind}\"; formulas describe layers, \
         losses, metrics and schedules"
    )]
    UnsupportedKind {
        /// The kind that was asked for.
        kind: BlockKind,
    },
    /// The source is longer than the project allows.
    #[error("the formula is {bytes} bytes long, this project allows {limit}")]
    TooLong {
        /// The length of the source in bytes.
        bytes: usize,
        /// The limit of the project.
        limit: usize,
    },
    /// The expression has more parts than the project allows.
    #[error("{position}: the formula has more than {limit} parts, the limit of this project")]
    TooManyNodes {
        /// The part that is one too many.
        position: Position,
        /// The limit of the project.
        limit: usize,
    },
    /// A character that is not part of the language.
    #[error("{position}: the character {character:?} cannot be used in a formula")]
    UnexpectedCharacter {
        /// Where the character stands.
        position: Position,
        /// The character.
        character: char,
    },
    /// A number that is not written the way the language reads numbers.
    #[error("{position}: the number \"{text}\" {reason}")]
    InvalidNumber {
        /// Where the number starts.
        position: Position,
        /// The number as far as it was read.
        text: String,
        /// What is wrong with it, as the rest of the sentence.
        reason: &'static str,
    },
    /// A number that is larger than the project allows.
    #[error(
        "{position}: the number {value} is outside the range from -{limit} to {limit} that this \
         project allows"
    )]
    ConstantOutOfRange {
        /// Where the number stands.
        position: Position,
        /// The number.
        value: f64,
        /// The largest distance from zero the project allows.
        limit: u32,
    },
    /// Something else stands where the grammar needs a certain thing.
    #[error("{position}: {expected} is expected here, but {found} was found")]
    Syntax {
        /// Where the unexpected thing stands.
        position: Position,
        /// What the grammar needs.
        expected: String,
        /// What stands there.
        found: String,
    },
    /// A name that is neither an input of this kind of block nor a declared parameter.
    #[error(
        "{position}: the name \"{name}\" is not known in a formula for a {kind}; known are: {known}"
    )]
    UnknownName {
        /// Where the name stands.
        position: Position,
        /// The name.
        name: String,
        /// The kind of block the formula describes.
        kind: BlockKind,
        /// The inputs and parameters the formula can name, separated by commas.
        known: String,
    },
    /// A call of something that is not a function.
    #[error("{position}: \"{name}\" is not a function; the functions are {known}")]
    UnknownFunction {
        /// Where the name stands.
        position: Position,
        /// The name.
        name: String,
        /// The functions a formula of this kind can call, separated by commas.
        known: &'static str,
    },
    /// A function was called with the wrong number of arguments.
    #[error(
        "{position}: the function \"{function}\" takes {}, but the call gives {found}",
        arguments(.expected)
    )]
    ArgumentCount {
        /// Where the call starts.
        position: Position,
        /// The function.
        function: &'static str,
        /// The number of arguments it takes.
        expected: usize,
        /// The number of arguments of the call.
        found: usize,
    },
    /// The declaration of a parameter breaks a rule.
    #[error("{position}: the parameter \"{name}\" {reason}")]
    Parameter {
        /// Where the name of the parameter stands.
        position: Position,
        /// The name.
        name: String,
        /// The rule that is broken, as the rest of the sentence.
        reason: &'static str,
    },
    /// A division by something that depends on a tensor.
    #[error(
        "{position}: the divisor depends on the input \"{input}\"; a formula divides only by \
         numbers and parameters, so that no input can make it divide by zero"
    )]
    DivisorDependsOnInput {
        /// Where the division sign stands.
        position: Position,
        /// The input the divisor depends on.
        input: &'static str,
    },
    /// A division by a number too close to zero.
    #[error("{position}: {}", HostFault::DivisorTooSmall { value: *.value, minimum: *.minimum })]
    DivisorTooSmall {
        /// Where the division sign stands.
        position: Position,
        /// The divisor.
        value: f64,
        /// The smallest distance from zero the project allows.
        minimum: f64,
    },
    /// A part made of numbers and parameters is infinite or not a number.
    #[error("{position}: {}", HostFault::NotFinite)]
    NotFinite {
        /// Where the part stands.
        position: Position,
    },
    /// A part made of numbers and parameters is not 0, but becomes 0 as the `f32` it is
    /// where it meets a tensor.
    #[error("{position}: {}", HostFault::Vanishes { value: *value })]
    Vanishes {
        /// Where the part meets the tensor.
        position: Position,
        /// The value of the part.
        value: f64,
    },
    /// A part made of numbers and parameters is not 0, but too small for an `f64`, so that
    /// it was computed as 0.
    #[error("{position}: {}", HostFault::Underflow)]
    Underflow {
        /// Where the part stands.
        position: Position,
    },
    /// The formula does not use the input its kind of block exists for.
    #[error("a formula for a {kind} has to use the input \"{input}\"")]
    MissingInput {
        /// The kind of block the formula describes.
        kind: BlockKind,
        /// The input it has to use.
        input: &'static str,
    },
    /// A loss or metric gives one number per element instead of one number.
    #[error(
        "{position}: a {kind} is a single number, but this formula gives one number per element; \
         put it inside mean(...) or sum(...)"
    )]
    NotOneNumber {
        /// Where the expression starts.
        position: Position,
        /// The kind of block the formula describes.
        kind: BlockKind,
    },
    /// A layer combines the numbers of all positions of its input into one.
    #[error(
        "{position}: \"{function}\" combines every number of the input x, across all positions \
         and sequences; a layer computes each position from that position alone, so that in \
         a causal model no position sees a later one: in a layer, mean and sum take only \
         numbers and parameters"
    )]
    CombinesPositions {
        /// Where the call starts.
        position: Position,
        /// The function: mean or sum.
        function: &'static str,
    },
    /// One formula both picks by the target and computes with it.
    #[error(
        "{position}: the formula computes with target here, while pick at {picked} reads target \
         as the number of the right answer; in one formula target can only be one of the two: \
         give it to pick everywhere, as in -mean(pick(log_softmax(pred), target)), or leave \
         pick out"
    )]
    TargetReadTwoWays {
        /// Where the target is computed with.
        position: Position,
        /// Where the first `pick` stands.
        picked: Position,
    },
    /// The second argument of `pick` is something else than the target.
    #[error(
        "{position}: the second argument of pick has to be target alone, the number of the \
         right answer at every position; write pick(values, target)"
    )]
    PicksWithoutTarget {
        /// Where the second argument stands.
        position: Position,
    },
    /// The argument of a function that works along the last axis has none.
    #[error(
        "{position}: {function} looks at all values of a position, the last axis of a tensor, \
         but is given {found}; give it one value for every possible answer, such as pred or \
         log_softmax(pred)"
    )]
    NoLastAxis {
        /// Where the call starts.
        position: Position,
        /// The function: log_softmax or pick.
        function: &'static str,
        /// What it is given instead.
        found: &'static str,
    },
    /// A formula of another kind calls a function that only a loss or metric has.
    #[error(
        "{position}: \"{function}\" is a function for a loss or metric, which compares a \
         prediction with the right answer; a formula for a {kind} cannot use it"
    )]
    OnlyInComparisons {
        /// Where the call starts.
        position: Position,
        /// The function: log_softmax or pick.
        function: &'static str,
        /// The kind of block the formula describes.
        kind: BlockKind,
    },
    /// An opening bracket has no closing one.
    #[error("{position}: this `(` is never closed; it needs a `)`")]
    NeverClosed {
        /// Where the opening bracket stands.
        position: Position,
    },
    /// A closing bracket has no opening one.
    #[error("{position}: this `)` closes nothing; no `(` before it is open")]
    NeverOpened {
        /// Where the closing bracket stands.
        position: Position,
    },
}

impl FormulaError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedKind { .. } => "EL-FORMULA-001",
            Self::TooLong { .. } => "EL-FORMULA-002",
            Self::TooManyNodes { .. } => "EL-FORMULA-003",
            Self::UnexpectedCharacter { .. } => "EL-FORMULA-004",
            Self::InvalidNumber { .. } => "EL-FORMULA-005",
            Self::ConstantOutOfRange { .. } => "EL-FORMULA-006",
            Self::Syntax { .. } => "EL-FORMULA-007",
            Self::UnknownName { .. } => "EL-FORMULA-008",
            Self::UnknownFunction { .. } => "EL-FORMULA-009",
            Self::ArgumentCount { .. } => "EL-FORMULA-010",
            Self::Parameter { .. } => "EL-FORMULA-011",
            Self::DivisorDependsOnInput { .. } => "EL-FORMULA-012",
            Self::DivisorTooSmall { .. } => "EL-FORMULA-013",
            Self::NotFinite { .. } => "EL-FORMULA-014",
            Self::MissingInput { .. } => "EL-FORMULA-015",
            Self::NotOneNumber { .. } => "EL-FORMULA-016",
            Self::Vanishes { .. } => "EL-FORMULA-017",
            Self::Underflow { .. } => "EL-FORMULA-018",
            Self::CombinesPositions { .. } => "EL-FORMULA-019",
            Self::TargetReadTwoWays { .. } => "EL-FORMULA-020",
            Self::PicksWithoutTarget { .. } => "EL-FORMULA-021",
            Self::NoLastAxis { .. } => "EL-FORMULA-022",
            Self::OnlyInComparisons { .. } => "EL-FORMULA-023",
            Self::NeverClosed { .. } => "EL-FORMULA-024",
            Self::NeverOpened { .. } => "EL-FORMULA-025",
        }
    }

    /// The place in the source the fault belongs to, if it belongs to one.
    pub fn position(&self) -> Option<Position> {
        match self {
            Self::UnsupportedKind { .. } | Self::TooLong { .. } | Self::MissingInput { .. } => None,
            Self::TooManyNodes { position, .. }
            | Self::UnexpectedCharacter { position, .. }
            | Self::InvalidNumber { position, .. }
            | Self::ConstantOutOfRange { position, .. }
            | Self::Syntax { position, .. }
            | Self::UnknownName { position, .. }
            | Self::UnknownFunction { position, .. }
            | Self::ArgumentCount { position, .. }
            | Self::Parameter { position, .. }
            | Self::DivisorDependsOnInput { position, .. }
            | Self::DivisorTooSmall { position, .. }
            | Self::NotFinite { position }
            | Self::Vanishes { position, .. }
            | Self::Underflow { position }
            | Self::NotOneNumber { position, .. }
            | Self::CombinesPositions { position, .. }
            | Self::TargetReadTwoWays { position, .. }
            | Self::PicksWithoutTarget { position }
            | Self::NoLastAxis { position, .. }
            | Self::OnlyInComparisons { position, .. }
            | Self::NeverClosed { position }
            | Self::NeverOpened { position } => Some(*position),
        }
    }

    /// The error as data for a user interface: the code, and every value of the error but its
    /// places in the source ([`FormulaError::position`]).
    pub fn fault(&self) -> SourceFault {
        let fault = SourceFault::new(self.code());
        match self {
            Self::UnsupportedKind { kind } | Self::NotOneNumber { kind, .. } => {
                fault.with("kind", kind)
            }
            Self::TooLong { bytes, limit } => fault.with("bytes", bytes).with("limit", limit),
            Self::TooManyNodes { limit, .. } => fault.with("limit", limit),
            Self::UnexpectedCharacter { character, .. } => fault.with("character", character),
            Self::InvalidNumber { text, reason, .. } => {
                fault.with("text", text).with("reason", reason)
            }
            Self::ConstantOutOfRange { value, limit, .. } => {
                fault.with("value", value).with("limit", limit)
            }
            Self::Syntax {
                expected, found, ..
            } => fault.with("expected", expected).with("found", found),
            Self::UnknownName {
                name, kind, known, ..
            } => with_similar(fault.with("kind", kind), name, known),
            Self::UnknownFunction { name, known, .. } => with_similar(fault, name, known),
            Self::ArgumentCount {
                function,
                expected,
                found,
                ..
            } => fault
                .with("function", function)
                .with("expected", expected)
                .with("found", found),
            Self::Parameter { name, reason, .. } => fault.with("name", name).with("reason", reason),
            Self::DivisorDependsOnInput { input, .. } => fault.with("input", input),
            Self::DivisorTooSmall { value, minimum, .. } => {
                fault.with("value", value).with("minimum", minimum)
            }
            // As its message writes it: the value is close to zero, with many zeros before its
            // first digit otherwise.
            Self::Vanishes { value, .. } => fault.with("value", format!("{value:e}")),
            Self::MissingInput { kind, input } => fault.with("kind", kind).with("input", input),
            Self::CombinesPositions { function, .. } => fault.with("function", function),
            Self::NoLastAxis {
                function, found, ..
            } => fault.with("function", function).with("found", found),
            Self::OnlyInComparisons { function, kind, .. } => {
                fault.with("function", function).with("kind", kind)
            }
            Self::NotFinite { .. }
            | Self::Underflow { .. }
            | Self::TargetReadTwoWays { .. }
            | Self::PicksWithoutTarget { .. }
            | Self::NeverClosed { .. }
            | Self::NeverOpened { .. } => fault,
        }
    }

    /// The same fault as the fault of a block that is built or run, for a formula that
    /// was read without fault but cannot work with the parameter values of one use.
    pub(crate) fn into_block_error(self) -> BlockError {
        let text = self.to_string();
        match self.position() {
            Some(position) => BlockError::Source {
                line: Some(position.line),
                column: Some(position.column),
                message: text
                    .strip_prefix(&format!("{position}: "))
                    .unwrap_or(&text)
                    .to_owned(),
                fault: Some(Box::new(self.fault())),
            },
            None => BlockError::Invalid { reason: text },
        }
    }
}

impl HostFault {
    /// The fault as a fault of reading, at the part of the source that caused it.
    pub(crate) fn at(self, position: Position) -> FormulaError {
        match self {
            Self::DivisorTooSmall { value, minimum } => FormulaError::DivisorTooSmall {
                position,
                value,
                minimum,
            },
            Self::NotFinite => FormulaError::NotFinite { position },
            Self::Vanishes { value } => FormulaError::Vanishes { position, value },
            Self::Underflow => FormulaError::Underflow { position },
        }
    }
}

/// `fault` with the `name` that is not known, the names that are, separated by commas, and the one
/// of them that may be meant.
fn with_similar(fault: SourceFault, name: &str, known: &str) -> SourceFault {
    let fault = fault.with("name", name).with("known", known);
    match closest_name(name, known.split(", ")) {
        Some(similar) => fault.with("similar", similar),
        None => fault,
    }
}

/// A number of arguments as words: `1 argument`, `2 arguments`.
fn arguments(count: &usize) -> String {
    match count {
        1 => "1 argument".to_owned(),
        count => format!("{count} arguments"),
    }
}
