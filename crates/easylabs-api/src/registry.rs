//! The registry: every block a program can use, under its id.

use crate::{
    BlockError, BlockKind, BlockSpec, CheckCase, Layer, Loss, Metric, Optimizer, Params, Sampler,
    Schedule, UseError,
};
use easylabs_ir::{BlockId, BlockUse, ParamValue, check_identifier};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// A function that builds a block of one kind from checked parameter values.
///
/// It refuses values that are of the right kind but make no sense for the block, for
/// example a size of zero. It is called once per use of the block, so every node of a
/// graph gets a block of its own.
pub type Build<T> = Box<dyn Fn(&Params) -> Result<Box<T>, BlockError> + Send + Sync>;

/// How a block is built. The variant states the kind of the block.
pub enum BlockFactory {
    /// Builds a [`Layer`].
    Layer(Build<dyn Layer>),
    /// Builds a [`Loss`].
    Loss(Build<dyn Loss>),
    /// Builds an [`Optimizer`].
    Optimizer(Build<dyn Optimizer>),
    /// Builds a [`Schedule`].
    Schedule(Build<dyn Schedule>),
    /// Builds a [`Sampler`].
    Sampler(Build<dyn Sampler>),
    /// Builds a [`Metric`].
    Metric(Build<dyn Metric>),
}

/// Defines a constructor of [`BlockFactory`] that boxes a function.
macro_rules! factory_from {
    ($(#[$attribute:meta])* $name:ident, $variant:ident, $block:ident) => {
        $(#[$attribute])*
        pub fn $name(
            build: impl Fn(&Params) -> Result<Box<dyn $block>, BlockError> + Send + Sync + 'static,
        ) -> Self {
            Self::$variant(Box::new(build))
        }
    };
}

impl BlockFactory {
    factory_from! {
        /// A factory that builds a layer with `build`.
        layer, Layer, Layer
    }
    factory_from! {
        /// A factory that builds a loss with `build`.
        loss, Loss, Loss
    }
    factory_from! {
        /// A factory that builds an optimizer with `build`.
        optimizer, Optimizer, Optimizer
    }
    factory_from! {
        /// A factory that builds a schedule with `build`.
        schedule, Schedule, Schedule
    }
    factory_from! {
        /// A factory that builds a sampler with `build`.
        sampler, Sampler, Sampler
    }
    factory_from! {
        /// A factory that builds a metric with `build`.
        metric, Metric, Metric
    }

    /// The kind of block this factory builds.
    pub fn kind(&self) -> BlockKind {
        match self {
            Self::Layer(_) => BlockKind::Layer,
            Self::Loss(_) => BlockKind::Loss,
            Self::Optimizer(_) => BlockKind::Optimizer,
            Self::Schedule(_) => BlockKind::Schedule,
            Self::Sampler(_) => BlockKind::Sampler,
            Self::Metric(_) => BlockKind::Metric,
        }
    }
}

impl fmt::Debug for BlockFactory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "BlockFactory({})", self.kind())
    }
}

/// A block as the registry holds it: its description, an example use for the acceptance
/// check, and the way to build it.
#[derive(Debug)]
pub struct Block {
    /// What the block is.
    pub spec: BlockSpec,
    /// A use of the block that [`check_block`](crate::check_block) can run.
    pub example: CheckCase,
    /// How the block is built.
    pub factory: BlockFactory,
}

/// Defines a method of [`Block`] that builds the block as one kind.
macro_rules! build_as {
    ($(#[$attribute:meta])* $name:ident, $variant:ident, $block:ident) => {
        $(#[$attribute])*
        pub fn $name(
            &self,
            given: &BTreeMap<String, ParamValue>,
        ) -> Result<Box<dyn $block>, UseError> {
            match &self.factory {
                BlockFactory::$variant(build) => {
                    let params = self.spec.resolve_params(given)?;
                    build(&params).map_err(|source| UseError::Rejected {
                        block: self.spec.id.clone(),
                        source,
                    })
                }
                other => Err(UseError::WrongKind {
                    block: self.spec.id.clone(),
                    expected: BlockKind::$variant,
                    found: other.kind(),
                }),
            }
        }
    };
}

impl Block {
    build_as! {
        /// Builds the block as a layer with the stated parameters.
        build_layer, Layer, Layer
    }
    build_as! {
        /// Builds the block as a loss with the stated parameters.
        build_loss, Loss, Loss
    }
    build_as! {
        /// Builds the block as an optimizer with the stated parameters.
        build_optimizer, Optimizer, Optimizer
    }
    build_as! {
        /// Builds the block as a schedule with the stated parameters.
        build_schedule, Schedule, Schedule
    }
    build_as! {
        /// Builds the block as a sampler with the stated parameters.
        build_sampler, Sampler, Sampler
    }
    build_as! {
        /// Builds the block as a metric with the stated parameters.
        build_metric, Metric, Metric
    }
}

/// Why a block was not registered. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    /// A block with this id is registered already.
    #[error("the block \"{block}\" is registered already")]
    Duplicate {
        /// The repeated id.
        block: BlockId,
    },
    /// The description of the block breaks a rule.
    #[error("the description of the block \"{block}\" is not valid: {reason}")]
    InvalidSpec {
        /// The id of the block, as it was given.
        block: String,
        /// The rule that is broken.
        reason: String,
    },
    /// The description states another kind than the factory builds.
    #[error(
        "the block \"{block}\" is described as the kind \"{described}\", but its factory builds the \
         kind \"{built}\""
    )]
    KindMismatch {
        /// The block.
        block: BlockId,
        /// The kind in the description.
        described: BlockKind,
        /// The kind the factory builds.
        built: BlockKind,
    },
}

impl RegistryError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Duplicate { .. } => "EL-API-201",
            Self::InvalidSpec { .. } => "EL-API-202",
            Self::KindMismatch { .. } => "EL-API-203",
        }
    }
}

/// Every block a program can use, under its id.
///
/// Built-in blocks, formulas, scripts and blocks from other crates are all registered the
/// same way and found the same way.
#[derive(Debug, Default)]
pub struct Registry {
    blocks: BTreeMap<BlockId, Block>,
}

impl Registry {
    /// A registry without blocks.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a block.
    ///
    /// Refused are an id that is taken, a description that breaks a rule (see
    /// [`RegistryError::InvalidSpec`]) and a description whose kind differs from the kind
    /// the factory builds. A refused block changes nothing.
    pub fn register(&mut self, block: Block) -> Result<(), RegistryError> {
        check_spec(&block.spec)?;
        if block.spec.kind != block.factory.kind() {
            return Err(RegistryError::KindMismatch {
                block: block.spec.id.clone(),
                described: block.spec.kind,
                built: block.factory.kind(),
            });
        }
        if self.blocks.contains_key(&block.spec.id) {
            return Err(RegistryError::Duplicate {
                block: block.spec.id.clone(),
            });
        }
        self.blocks.insert(block.spec.id.clone(), block);
        Ok(())
    }

    /// The block with this id.
    pub fn get(&self, id: &BlockId) -> Option<&Block> {
        self.blocks.get(id)
    }

    /// The block with this id, or the error for an id that is not registered.
    pub fn require(&self, id: &BlockId) -> Result<&Block, UseError> {
        self.get(id)
            .ok_or_else(|| UseError::UnknownBlock { block: id.clone() })
    }

    /// Every block, ordered by id.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.blocks.values()
    }

    /// The description of every block, ordered by id.
    pub fn specs(&self) -> impl Iterator<Item = &BlockSpec> {
        self.blocks().map(|block| &block.spec)
    }

    /// The number of blocks.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether no block is registered.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Builds the loss a recipe names.
    pub fn loss(&self, block: &BlockUse) -> Result<Box<dyn Loss>, UseError> {
        self.require(&block.id)?.build_loss(&block.params)
    }

    /// Builds the optimizer a recipe names.
    pub fn optimizer(&self, block: &BlockUse) -> Result<Box<dyn Optimizer>, UseError> {
        self.require(&block.id)?.build_optimizer(&block.params)
    }

    /// Builds the schedule a recipe names.
    pub fn schedule(&self, block: &BlockUse) -> Result<Box<dyn Schedule>, UseError> {
        self.require(&block.id)?.build_schedule(&block.params)
    }

    /// Builds the sampler a caller names.
    pub fn sampler(&self, block: &BlockUse) -> Result<Box<dyn Sampler>, UseError> {
        self.require(&block.id)?.build_sampler(&block.params)
    }

    /// Builds the metric a caller names.
    pub fn metric(&self, block: &BlockUse) -> Result<Box<dyn Metric>, UseError> {
        self.require(&block.id)?.build_metric(&block.params)
    }
}

/// Checks the rules every description follows:
///
/// - the id, every parameter name and every port name is an identifier, so that a graph
///   file can name it;
/// - title and summary are not empty, because the library shows them;
/// - no two parameters, inputs or outputs share a name;
/// - a default value has the kind of its parameter;
/// - a layer has at least one output, and only a layer has ports.
fn check_spec(spec: &BlockSpec) -> Result<(), RegistryError> {
    let invalid = |reason: String| RegistryError::InvalidSpec {
        block: spec.id.to_string(),
        reason,
    };
    let identifier = |what: &str, name: &str| {
        check_identifier(name, usize::MAX).map_err(|fault| {
            invalid(format!(
                "the {what} \"{name}\" is not an identifier: {fault}"
            ))
        })
    };
    let listed_once = |what: &str, names: Vec<&str>| match repeated(&names) {
        Some(name) => Err(invalid(format!("the {what} \"{name}\" is listed twice"))),
        None => Ok(()),
    };

    identifier("id", spec.id.as_str())?;
    if spec.title.trim().is_empty() {
        return Err(invalid("the title is empty".to_owned()));
    }
    if spec.summary.trim().is_empty() {
        return Err(invalid("the summary is empty".to_owned()));
    }
    for param in &spec.params {
        identifier("parameter name", &param.name)?;
        if let Some(default) = &param.default
            && param.kind.convert(default).is_none()
        {
            return Err(invalid(format!(
                "the default of the parameter \"{}\" is of the kind \"{}\", the parameter is of the kind \"{}\"",
                param.name,
                default.kind(),
                param.kind
            )));
        }
        if let Some(ParamValue::Float(float)) = &param.default
            && !float.is_finite()
        {
            return Err(invalid(format!(
                "the default of the parameter \"{}\" is {float}, not a finite number",
                param.name
            )));
        }
    }
    let inputs: Vec<&str> = spec
        .inputs
        .iter()
        .map(|input| input.name.as_str())
        .collect();
    let outputs: Vec<&str> = spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    for name in &inputs {
        identifier("input name", name)?;
    }
    for name in &outputs {
        identifier("output name", name)?;
    }
    let params = spec
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    listed_once("parameter", params)?;
    listed_once("input", inputs)?;
    let has_ports = !spec.inputs.is_empty() || !outputs.is_empty();
    listed_once("output", outputs)?;
    match spec.kind {
        BlockKind::Layer if spec.outputs.is_empty() => {
            Err(invalid("a layer needs at least one output".to_owned()))
        }
        BlockKind::Layer => Ok(()),
        kind if has_ports => Err(invalid(format!(
            "a block of the kind \"{kind}\" has no inputs or outputs of its own; only a layer lists ports"
        ))),
        _ => Ok(()),
    }
}

/// The first name that occurs a second time.
fn repeated<'a>(names: &[&'a str]) -> Option<&'a str> {
    let mut seen = BTreeSet::new();
    names.iter().copied().find(|name| !seen.insert(*name))
}
