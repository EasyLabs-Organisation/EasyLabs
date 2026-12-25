//! The public interfaces of EasyLabs.
//!
//! Everything that can be exchanged in EasyLabs is written against this crate: the blocks
//! a model is made of, the loss, the optimizer, the engine that computes. The crate knows
//! no library that computes; `easylabs-engine` implements it with one.
//!
//! # The parts
//!
//! - **Tensor operations.** A block computes through [`Ops`], on tensors it knows only as
//!   a [`TensorHandle`]. [`RefOps`] is a plain implementation in main memory for tests.
//! - **Blocks.** One trait per kind: [`Layer`], [`Loss`], [`Optimizer`], [`Schedule`],
//!   [`Sampler`], [`Metric`]. A [`BlockSpec`] describes a block as data.
//! - **Registry.** A [`Registry`] holds every [`Block`] under its id, whatever its origin.
//!   [`plan_graph`] checks a graph file against it, before any tensor exists, and names
//!   the node of the first fault; [`survey_graph`] names every one and says what is known
//!   of the rest.
//! - **Acceptance.** [`check_block`] runs the example of a block and checks shape,
//!   finiteness, determinism and gradient.
//! - **Engine.** [`Engine`] and [`Session`] are the interface on the level of a graph:
//!   prepare, train a step, evaluate, save, load.
//! - **Weights.** A [`WeightSource`] hands named tensors from outside EasyLabs, such as a
//!   published model, to [`Session::load_weights`]; a [`WeightPlan`] says where each goes.
//! - **Commands.** A [`CommandRegistry`] lists what a program can be told to do and who
//!   may ask for it.
//!
//! # Writing a block
//!
//! A layer that scales its input by a trainable factor per feature:
//!
//! ```
//! use easylabs_api::{
//!     BlockError, Forward, Init, Layer, Ops, ParamDecl, ParamGroup, PortTypes, Tensors,
//!     port_type,
//! };
//! use easylabs_ir::Dim;
//!
//! struct Scale;
//!
//! impl Layer for Scale {
//!     fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
//!         let x = port_type(inputs, "x")?;
//!         Ok(PortTypes::from([("out".to_owned(), x.clone())]))
//!     }
//!
//!     fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
//!         let width = match port_type(inputs, "x")?.shape.last() {
//!             Some(Dim::Fixed(width)) => *width,
//!             _ => {
//!                 return Err(BlockError::Input {
//!                     input: "x".to_owned(),
//!                     reason: "needs a last axis of fixed length".to_owned(),
//!                 });
//!             }
//!         };
//!         Ok(vec![ParamDecl {
//!             name: "factor".to_owned(),
//!             shape: vec![width],
//!             init: Init::Constant(1.0),
//!             group: ParamGroup::Gain,
//!         }])
//!     }
//!
//!     fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
//!         let scaled = ops.mul(call.inputs.get("x")?, call.params.get("factor")?)?;
//!         Ok(Tensors::one("out", scaled))
//!     }
//! }
//! ```
//!
//! # Error codes
//!
//! Every error of this crate has a stable code `EL-API-<NNN>` through a method `code`:
//! [`OpsError`] 001 to 008, [`BlockError`] 101 to 106, [`shape::ShapeFault`] 121 to 126,
//! [`RegistryError`] 201 to 203, [`UseError`] 211 to 216, [`PlanError`] 231 to 240,
//! [`CheckError`] 301 to 313, [`EngineError`] 401 to 408, [`CommandError`] 501 to 504. An
//! error that wraps another one reports the code of the inner error.

mod block;
mod block_error;
pub mod bounded;
mod check;
mod command;
mod engine;
mod expected;
mod generator;
mod handle;
mod host_tensor;
mod norms;
mod operation;
mod ops;
mod ops_error;
mod params;
mod plan;
mod plan_error;
mod plan_values;
mod preference;
mod reference;
mod registry;
pub mod shape;
mod similar;
mod source_fault;
mod spec;
mod tensors;
mod weights;

pub use block::{
    Evaluation, Forward, Init, LOGITS, Layer, Loss, Metric, Optimizer, PARAMETER, PREDICTION,
    ParamDecl, ParamGroup, ParamStep, Reevaluate, Sampler, Schedule, SchedulePoint, StepInfo,
    TARGET,
};
pub use block_error::BlockError;
pub use check::{
    CheckCase, CheckError, CheckReport, CheckSettings, Coverage, ExampleInput, GradientCheck,
    MakeOps, ValueCheck, check_block,
};
pub use command::{
    ArgumentKind, ArgumentSpec, Caller, Command, CommandError, CommandLevel, CommandRegistry,
    CommandSpec,
};
pub use engine::{
    Batch, CompileRequest, DeviceInfo, Engine, EngineError, EvalReport, ParameterCount, Session,
    StepReport,
};
pub use expected::{Basis, Expected};
pub use generator::Generator;
pub use handle::TensorHandle;
pub use host_tensor::{HostTensor, HostValues, element_count};
pub use operation::{Binary, Comparison, Distribution, Reduction, Unary};
pub use ops::Ops;
pub use ops_error::OpsError;
pub use params::{Params, UseError};
pub use plan::{
    Feed, GraphPlan, GraphSurvey, PlannedNode, parameter_name, plan_graph, survey_graph,
};
pub use plan_error::PlanError;
pub use preference::{
    PairReference, PreferenceEvaluation, PreferenceMeasures, PreferencePair, PreferenceReference,
    PreferenceStepReport, RewardMeasures,
};
pub use reference::RefOps;
pub use registry::{Block, BlockFactory, Build, Registry, RegistryError};
pub use shape::ShapeFault;
pub use similar::closest_name;
pub use source_fault::SourceFault;
pub use spec::{
    BlockKind, BlockSpec, InputSource, InputSpec, OutputSpec, ParamKind, ParamSpec, Source,
};
pub use tensors::{PortTypes, Tensors, port_type};
pub use weights::{
    WeightBinding, WeightDType, WeightInfo, WeightLayout, WeightMap, WeightPlan, WeightSource,
};
