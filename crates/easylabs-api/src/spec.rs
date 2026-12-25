//! What a block is, as data: everything a library view, a form or a check needs to know
//! about a block without running it.

use easylabs_ir::{BlockId, ParamValue};
use std::fmt;

/// What a block does in a training run. The kind decides which trait the block implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockKind {
    /// A node of a model graph: [`Layer`](crate::Layer).
    Layer,
    /// The number a training run makes small: [`Loss`](crate::Loss).
    Loss,
    /// The rule that changes the trainable tensors: [`Optimizer`](crate::Optimizer).
    Optimizer,
    /// The learning rate at every step: [`Schedule`](crate::Schedule).
    Schedule,
    /// The choice of the next token from scores: [`Sampler`](crate::Sampler).
    Sampler,
    /// A number that describes how good a model is: [`Metric`](crate::Metric).
    Metric,
    /// A step that prepares data before it reaches a model. It has no trait yet, so no
    /// block of this kind can be registered.
    DataStep,
}

impl fmt::Display for BlockKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Layer => "layer",
            Self::Loss => "loss",
            Self::Optimizer => "optimizer",
            Self::Schedule => "schedule",
            Self::Sampler => "sampler",
            Self::Metric => "metric",
            Self::DataStep => "data step",
        })
    }
}

/// Where the behaviour of a block comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Compiled Rust.
    Native,
    /// A formula; the text is its source.
    Formula(String),
    /// A script; the text is its source.
    Script(String),
}

/// The kind of value a parameter takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamKind {
    /// A whole number.
    Int,
    /// A number with a fraction. A whole number is accepted in its place.
    Float,
    /// A switch.
    Bool,
    /// Text.
    Text,
}

impl ParamKind {
    /// `value` as a value of this kind, or `None` if it is of another kind.
    ///
    /// The only conversion is from a whole number to a number with a fraction, and only
    /// where it is exact: someone who writes `"rate": 1` means 1.0.
    pub fn convert(self, value: &ParamValue) -> Option<ParamValue> {
        match (self, value) {
            (Self::Int, ParamValue::Int(_))
            | (Self::Float, ParamValue::Float(_))
            | (Self::Bool, ParamValue::Bool(_))
            | (Self::Text, ParamValue::Text(_)) => Some(value.clone()),
            (Self::Float, ParamValue::Int(whole)) => {
                let float = *whole as f64;
                // Compared in i128, where no f64 of a whole number saturates: 2^63, the
                // f64 of i64::MAX, is no i64.
                (float as i128 == i128::from(*whole)).then_some(ParamValue::Float(float))
            }
            _ => None,
        }
    }
}

impl fmt::Display for ParamKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Text => "text",
        })
    }
}

/// One parameter of a block.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamSpec {
    /// The name under which a graph or recipe states the value.
    pub name: String,
    /// The kind of value.
    pub kind: ParamKind,
    /// The value used when none is stated. Without one the parameter has to be stated.
    pub default: Option<ParamValue>,
    /// One sentence for the form that edits the block.
    pub summary: String,
    /// Whether a form shows the parameter only under "Advanced".
    pub advanced: bool,
}

impl ParamSpec {
    /// A parameter that every use of the block has to state.
    pub fn required(name: &str, kind: ParamKind, summary: &str) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            default: None,
            summary: summary.to_owned(),
            advanced: false,
        }
    }

    /// A parameter with a value for uses that state none.
    pub fn optional(name: &str, kind: ParamKind, default: ParamValue, summary: &str) -> Self {
        Self {
            default: Some(default),
            ..Self::required(name, kind, summary)
        }
    }

    /// The same parameter, shown only under "Advanced".
    pub fn advanced(self) -> Self {
        Self {
            advanced: true,
            ..self
        }
    }
}

/// Where an input of a layer gets its tensor from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputSource {
    /// From the output of another node; the graph wires it.
    Node,
    /// From the batch of the step: the field with the name of the input. The graph must
    /// not wire such an input. This is how data enters a graph.
    Batch,
}

/// One input of a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSpec {
    /// The name under which a graph wires the input.
    pub name: String,
    /// One sentence for the editor.
    pub summary: String,
    /// Where the tensor comes from.
    pub source: InputSource,
}

impl InputSpec {
    /// An input that a graph wires to the output of another node.
    pub fn wired(name: &str, summary: &str) -> Self {
        Self {
            name: name.to_owned(),
            summary: summary.to_owned(),
            source: InputSource::Node,
        }
    }

    /// An input that is fed from the batch field of the same name.
    pub fn fed(name: &str, summary: &str) -> Self {
        Self {
            source: InputSource::Batch,
            ..Self::wired(name, summary)
        }
    }
}

/// One output of a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSpec {
    /// The name of the port other nodes read from.
    pub name: String,
    /// One sentence for the editor.
    pub summary: String,
}

impl OutputSpec {
    /// An output with this name.
    pub fn new(name: &str, summary: &str) -> Self {
        Self {
            name: name.to_owned(),
            summary: summary.to_owned(),
        }
    }
}

/// The description of a block.
///
/// Every input of a layer is required: a node that leaves one unwired is refused. Blocks of
/// other kinds have no ports of their own; what they receive is fixed by their trait.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockSpec {
    /// The name under which graphs and recipes use the block, for example `std.linear`.
    pub id: BlockId,
    /// What the block does in a training run.
    pub kind: BlockKind,
    /// A short name for people.
    pub title: String,
    /// What the block does, in everyday language.
    pub summary: String,
    /// The parameters, in the order a form shows them.
    pub params: Vec<ParamSpec>,
    /// The inputs of a layer. Empty for every other kind.
    pub inputs: Vec<InputSpec>,
    /// The outputs of a layer. Empty for every other kind.
    pub outputs: Vec<OutputSpec>,
    /// Where the behaviour comes from.
    pub source: Source,
    /// The block this one was copied from as a variant, if any.
    pub origin: Option<BlockId>,
}

impl BlockSpec {
    /// The description of a native block without parameters and ports; the caller adds
    /// those with struct update syntax.
    pub fn native(id: &str, kind: BlockKind, title: &str, summary: &str) -> Self {
        Self {
            id: BlockId::new(id),
            kind,
            title: title.to_owned(),
            summary: summary.to_owned(),
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            source: Source::Native,
            origin: None,
        }
    }

    /// The parameter with this name.
    pub fn param(&self, name: &str) -> Option<&ParamSpec> {
        self.params.iter().find(|param| param.name == name)
    }

    /// The input with this name.
    pub fn input(&self, name: &str) -> Option<&InputSpec> {
        self.inputs.iter().find(|input| input.name == name)
    }

    /// Whether the block has an output with this name.
    pub fn has_output(&self, name: &str) -> bool {
        self.outputs.iter().any(|output| output.name == name)
    }
}
