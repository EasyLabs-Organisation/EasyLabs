//! What an error of a plan states, as text by name: so that an error found in another process
//! can be told, and shown at its place, like one found here.

use crate::{BlockError, BlockKind, ParamKind, PlanError, UseError};
use easylabs_ir::{BlockId, NodeId};
use std::collections::BTreeMap;

const BLOCK: &str = "block";
const EXPECTED: &str = "expected";
const FOUND: &str = "found";
const FROM: &str = "from";
const INPUT: &str = "input";
const MAXIMUM: &str = "maximum";
const PARAM: &str = "param";
const PORT: &str = "port";
const POSITION: &str = "position";
const REASON: &str = "reason";

/// Values by name, as an error states them.
type Named = Vec<(&'static str, String)>;

impl PlanError {
    /// The node the error is about, if it is about one.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Graph(error) => error.node(),
            Self::Block { node, .. }
            | Self::UnknownInput { node, .. }
            | Self::MissingInput { node, .. }
            | Self::BatchInputWired { node, .. }
            | Self::UnknownPort { node, .. }
            | Self::UnknownOutput { node, .. }
            | Self::MissingBatchField { node, .. }
            | Self::Shape { node, .. }
            | Self::Contract { node, .. }
            | Self::ParameterCountOverflow { node } => Some(node),
            Self::TooManyParameters { .. } => None,
        }
    }

    /// What the error states beside its code and its node, by name. With all of them
    /// [`PlanError::from_values`] makes the error again. Empty for a fault of the structure of
    /// the graph, which whoever holds the graph finds without a registry.
    pub fn values(&self) -> BTreeMap<String, String> {
        let named: Named = match self {
            Self::Graph(_) | Self::ParameterCountOverflow { .. } => Vec::new(),
            Self::Block { source, .. } => of_use(source),
            Self::UnknownInput { block, input, .. } | Self::MissingInput { block, input, .. } => {
                vec![(BLOCK, block.clone()), (INPUT, input.clone())]
            }
            Self::BatchInputWired { input, .. } | Self::MissingBatchField { input, .. } => {
                vec![(INPUT, input.clone())]
            }
            Self::UnknownPort {
                input, from, port, ..
            } => vec![
                (INPUT, input.clone()),
                (FROM, from.to_string()),
                (PORT, port.clone()),
            ],
            Self::UnknownOutput { position, port, .. } => {
                vec![(POSITION, position.to_string()), (PORT, port.clone())]
            }
            Self::Shape { source, .. } => of_block(source),
            Self::Contract { block, reason, .. } => {
                vec![(BLOCK, block.clone()), (REASON, reason.clone())]
            }
            Self::TooManyParameters { found, maximum } => {
                vec![(FOUND, found.to_string()), (MAXIMUM, maximum.to_string())]
            }
        };
        let owned = |(name, value): (&str, String)| (name.to_owned(), value);
        named.into_iter().map(owned).collect()
    }

    /// The error with `code` at `node` that states `values` ([`PlanError::values`]); `None` if
    /// they are not those of an error of this kind. The reason of a block that names neither an
    /// input nor a parameter comes back as [`BlockError::Invalid`] with the same message.
    pub fn from_values(
        code: &str,
        node: Option<&NodeId>,
        values: &BTreeMap<String, String>,
    ) -> Option<Self> {
        let text = |name: &str| values.get(name).cloned();
        let number = |name: &str| values.get(name)?.parse::<u64>().ok();
        if code == "EL-API-239" {
            return Some(Self::TooManyParameters {
                found: number(FOUND)?,
                maximum: number(MAXIMUM)?,
            });
        }
        let node = node?.clone();
        Some(match code {
            "EL-API-211" | "EL-API-212" | "EL-API-213" | "EL-API-214" | "EL-API-215"
            | "EL-API-216" => Self::Block {
                node,
                source: use_error(code, values)?,
            },
            "EL-API-231" => Self::UnknownInput {
                node,
                block: text(BLOCK)?,
                input: text(INPUT)?,
            },
            "EL-API-232" => Self::MissingInput {
                node,
                block: text(BLOCK)?,
                input: text(INPUT)?,
            },
            "EL-API-233" => Self::BatchInputWired {
                node,
                input: text(INPUT)?,
            },
            "EL-API-234" => Self::UnknownPort {
                node,
                input: text(INPUT)?,
                from: NodeId::new(text(FROM)?),
                port: text(PORT)?,
            },
            "EL-API-235" => Self::UnknownOutput {
                position: usize::try_from(number(POSITION)?).ok()?,
                node,
                port: text(PORT)?,
            },
            "EL-API-236" => Self::MissingBatchField {
                node,
                input: text(INPUT)?,
            },
            "EL-API-237" => Self::Shape {
                node,
                source: block_error(values)?,
            },
            "EL-API-238" => Self::Contract {
                node,
                block: text(BLOCK)?,
                reason: text(REASON)?,
            },
            "EL-API-240" => Self::ParameterCountOverflow { node },
            _ => return None,
        })
    }
}

/// What an error of the use of a block states.
fn of_use(error: &UseError) -> Named {
    let (block, more) = match error {
        UseError::UnknownBlock { block } => (block, Vec::new()),
        UseError::WrongKind {
            block,
            expected,
            found,
        } => {
            let kinds = vec![(EXPECTED, expected.to_string()), (FOUND, found.to_string())];
            (block, kinds)
        }
        UseError::UnknownParam { block, param } | UseError::MissingParam { block, param } => {
            (block, vec![(PARAM, param.clone())])
        }
        UseError::ParamType {
            block,
            param,
            expected,
            found,
        } => {
            let kinds = vec![
                (PARAM, param.clone()),
                (EXPECTED, expected.to_string()),
                (FOUND, (*found).to_owned()),
            ];
            (block, kinds)
        }
        UseError::Rejected { block, source } => (block, of_block(source)),
    };
    let mut named = vec![(BLOCK, block.to_string())];
    named.extend(more);
    named
}

/// What a block says about a value or an input it refuses.
fn of_block(error: &BlockError) -> Named {
    match error {
        BlockError::Input { input, reason } => {
            vec![(INPUT, input.clone()), (REASON, reason.clone())]
        }
        BlockError::Param { param, reason } => {
            vec![(PARAM, param.clone()), (REASON, reason.clone())]
        }
        other => vec![(REASON, other.to_string())],
    }
}

/// The error of the use of a block with `code` that states `values`.
fn use_error(code: &str, values: &BTreeMap<String, String>) -> Option<UseError> {
    let text = |name: &str| values.get(name).cloned();
    let block = BlockId::new(text(BLOCK)?);
    Some(match code {
        "EL-API-211" => UseError::UnknownBlock { block },
        "EL-API-212" => UseError::WrongKind {
            block,
            expected: block_kind(values.get(EXPECTED)?)?,
            found: block_kind(values.get(FOUND)?)?,
        },
        "EL-API-213" => UseError::UnknownParam {
            block,
            param: text(PARAM)?,
        },
        "EL-API-214" => UseError::MissingParam {
            block,
            param: text(PARAM)?,
        },
        "EL-API-215" => UseError::ParamType {
            block,
            param: text(PARAM)?,
            expected: param_kind(values.get(EXPECTED)?)?,
            found: stated_kind(values.get(FOUND)?)?,
        },
        "EL-API-216" => UseError::Rejected {
            block,
            source: block_error(values)?,
        },
        _ => return None,
    })
}

/// The refusal of a block that states `values`.
fn block_error(values: &BTreeMap<String, String>) -> Option<BlockError> {
    let reason = values.get(REASON)?.clone();
    Some(match (values.get(INPUT), values.get(PARAM)) {
        (Some(input), _) => BlockError::Input {
            input: input.clone(),
            reason,
        },
        (None, Some(param)) => BlockError::Param {
            param: param.clone(),
            reason,
        },
        (None, None) => BlockError::Invalid { reason },
    })
}

/// The kind of block that is written as `name`.
fn block_kind(name: &str) -> Option<BlockKind> {
    [
        BlockKind::Layer,
        BlockKind::Loss,
        BlockKind::Optimizer,
        BlockKind::Schedule,
        BlockKind::Sampler,
        BlockKind::Metric,
        BlockKind::DataStep,
    ]
    .into_iter()
    .find(|kind| kind.to_string() == name)
}

/// The kind of parameter that is written as `name`.
fn param_kind(name: &str) -> Option<ParamKind> {
    [
        ParamKind::Int,
        ParamKind::Float,
        ParamKind::Bool,
        ParamKind::Text,
    ]
    .into_iter()
    .find(|kind| kind.to_string() == name)
}

/// The kind of a stated value ([`ParamValue::kind`](easylabs_ir::ParamValue::kind)) that is
/// called `name`.
fn stated_kind(name: &str) -> Option<&'static str> {
    ["int", "float", "bool", "text"]
        .into_iter()
        .find(|kind| *kind == name)
}
