//! What a block reports when it cannot do what it was asked.

use crate::{OpsError, ShapeFault, SourceFault};

/// Why a block refused its parameters, its inputs or a computation. Each kind has a stable
/// code for messages and documentation.
///
/// A block does not know the node it runs as; whoever calls it adds the node's name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlockError {
    /// A tensor operation was refused. The code is the code of the [`OpsError`].
    #[error(transparent)]
    Ops(#[from] OpsError),
    /// Shapes do not fit. The code is the code of the [`ShapeFault`].
    #[error(transparent)]
    Shape(#[from] ShapeFault),
    /// A parameter has a value the block cannot work with.
    #[error("the parameter \"{param}\" {reason}")]
    Param {
        /// The name of the parameter.
        param: String,
        /// What is wrong with the value, as the rest of the sentence.
        reason: String,
    },
    /// The block was called without a tensor it needs.
    #[error("the tensor \"{name}\" was not given")]
    MissingTensor {
        /// The name of the input or trainable tensor.
        name: String,
    },
    /// An input has a type or shape the block cannot work with.
    #[error("the input \"{input}\" {reason}")]
    Input {
        /// The name of the input.
        input: String,
        /// What is wrong with it, as the rest of the sentence.
        reason: String,
    },
    /// The block cannot do this for a reason of its own.
    #[error("{reason}")]
    Invalid {
        /// What went wrong and what to do about it.
        reason: String,
    },
    /// The block needs something the engine does not offer, for example second derivatives.
    #[error("the block needs {what}, which is not available")]
    Unsupported {
        /// What the block needs.
        what: String,
    },
    /// The formula or script behind the block failed while it ran.
    #[error("{}{message}", source_position(.line, .column))]
    Source {
        /// The line in the source, counted from 1, if it is known.
        line: Option<u32>,
        /// The column in that line, counted from 1, if it is known.
        column: Option<u32>,
        /// The message of the formula or script host.
        message: String,
        /// The same as data, if the host knows more than the message.
        fault: Option<Box<SourceFault>>,
    },
}

impl BlockError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Ops(error) => error.code(),
            Self::Shape(fault) => fault.code(),
            Self::Param { .. } => "EL-API-101",
            Self::MissingTensor { .. } => "EL-API-102",
            Self::Input { .. } => "EL-API-103",
            Self::Invalid { .. } => "EL-API-104",
            Self::Unsupported { .. } => "EL-API-105",
            Self::Source { .. } => "EL-API-106",
        }
    }
}

/// The position in a source as a prefix of a message: `line 3, column 7: `.
fn source_position(line: &Option<u32>, column: &Option<u32>) -> String {
    match (line, column) {
        (Some(line), Some(column)) => format!("line {line}, column {column}: "),
        (Some(line), None) => format!("line {line}: "),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_code() {
        let errors = [
            BlockError::Param {
                param: "dim".to_owned(),
                reason: "is 0, at least 1 is needed".to_owned(),
            },
            BlockError::MissingTensor {
                name: "x".to_owned(),
            },
            BlockError::Input {
                input: "x".to_owned(),
                reason: "holds i64 values".to_owned(),
            },
            BlockError::Invalid {
                reason: "no".to_owned(),
            },
            BlockError::Unsupported {
                what: "second derivatives".to_owned(),
            },
            BlockError::Source {
                line: None,
                column: None,
                message: "no".to_owned(),
                fault: None,
            },
        ];
        let codes: Vec<&str> = errors.iter().map(BlockError::code).collect();
        assert_eq!(
            codes,
            [
                "EL-API-101",
                "EL-API-102",
                "EL-API-103",
                "EL-API-104",
                "EL-API-105",
                "EL-API-106"
            ]
        );
    }

    #[test]
    fn wrapped_errors_keep_their_code_and_message() {
        let fault = ShapeFault::UnknownSymbol {
            symbol: "batch".to_owned(),
        };
        let error = BlockError::from(fault.clone());
        assert_eq!(error.code(), fault.code());
        assert_eq!(error.to_string(), fault.to_string());
        let refused = OpsError::Axis {
            operation: "softmax",
            axis: 3,
            rank: 2,
        };
        assert_eq!(BlockError::from(refused.clone()).code(), refused.code());
    }

    #[test]
    fn a_source_error_states_its_position() {
        let error = |line, column| {
            BlockError::Source {
                line,
                column,
                message: "unknown name `velocity`".to_owned(),
                fault: None,
            }
            .to_string()
        };
        assert_eq!(
            error(Some(3), Some(7)),
            "line 3, column 7: unknown name `velocity`"
        );
        assert_eq!(error(Some(3), None), "line 3: unknown name `velocity`");
        assert_eq!(error(None, Some(7)), "unknown name `velocity`");
    }

    #[test]
    fn messages_read_as_sentences() {
        let error = BlockError::Param {
            param: "heads".to_owned(),
            reason: "is 3, but \"dim\" (32) has to be divisible by it".to_owned(),
        };
        assert_eq!(
            error.to_string(),
            "the parameter \"heads\" is 3, but \"dim\" (32) has to be divisible by it"
        );
    }
}
