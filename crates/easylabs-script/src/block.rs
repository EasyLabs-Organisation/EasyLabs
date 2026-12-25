//! Compiling a script into a block of one kind, and registering it.

use crate::ScriptLimits;
use crate::contract::{self, Defined};
use crate::error::ScriptError;
use crate::host::{self, Host, Hosts};
use crate::instance::ScriptInstance;
use crate::types;
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Params, Source,
};
use std::sync::Arc;

/// Compiles `source` as a block of `kind`.
///
/// The source is checked against `limits`, compiled, its top-level statements are run
/// once, and it has to define the functions its kind needs (see the crate documentation).
/// Top-level statements run without settings and without tensors; they define constants
/// and functions.
///
/// # Errors
///
/// [`ScriptError::InvalidLimits`] for unusable limits, [`ScriptError::SourceTooLong`],
/// [`ScriptError::Syntax`] and the other kinds for a script that cannot be compiled or
/// fails in its top-level statements, [`ScriptError::Contract`] for a missing function and
/// [`ScriptError::WrongKind`] for a kind that has no script form.
pub fn compile(
    source: &str,
    kind: BlockKind,
    limits: &ScriptLimits,
) -> Result<ScriptBlock, ScriptError> {
    if kind == BlockKind::DataStep {
        return Err(contract::wrong_kind());
    }
    let source: Arc<str> = Arc::from(source);
    let defined = contract::check(kind, &host::functions(&source, limits)?)?;
    Ok(ScriptBlock {
        source,
        kind,
        limits: *limits,
        defined,
    })
}

/// A compiled script of one kind of block.
///
/// It holds the source, not the compiled form: every [`ScriptBlock::instance`] compiles
/// the source anew on a thread of its own, so these instances share nothing. The instances of
/// a [`ScriptBlock::factory`] that follow each other share the compiled form.
#[derive(Debug, Clone)]
pub struct ScriptBlock {
    source: Arc<str>,
    kind: BlockKind,
    limits: ScriptLimits,
    defined: Defined,
}

impl ScriptBlock {
    /// The kind of block.
    pub fn kind(&self) -> BlockKind {
        self.kind
    }

    /// The source of the script.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The limits every instance runs under.
    pub fn limits(&self) -> &ScriptLimits {
        &self.limits
    }

    /// Whether the script defines the function `name` with `inputs` inputs. It tells, for
    /// example, whether an optimizer has `step`, `step_all` or both.
    pub fn defines(&self, name: &str, inputs: usize) -> bool {
        let defined = &self.defined;
        match (name, inputs) {
            ("accepts", 2) => defined.accepts,
            ("params", 1) => defined.params,
            ("step", 3) => defined.step,
            ("step_all", 2) => defined.step_all,
            ("reference", 2) => defined.reference,
            _ => contract::required(self.kind)
                .iter()
                .any(|entry| entry.name == name && entry.inputs == inputs),
        }
    }

    /// A new instance with the settings of one use; the script reads them with
    /// `setting(name)`.
    ///
    /// # Errors
    ///
    /// The errors of [`compile`]; the source compiled before, so these are rare, for
    /// example a thread that cannot be started.
    pub fn instance(&self, params: &Params) -> Result<ScriptInstance, ScriptError> {
        let host = Host::start(
            Arc::clone(&self.source),
            types::settings(params),
            self.limits,
        )?;
        Ok(ScriptInstance::new(host, self.kind, self.defined))
    }

    /// A factory for the registry that builds a new instance for every use.
    ///
    /// An instance that is dropped leaves its thread, with the compiled script on it, to the
    /// next one of the factory, which starts with its own settings and knows nothing of the
    /// other. So a caller can build a block anew for every single run, as the acceptance check
    /// does. The threads that wait end with the factory.
    ///
    /// # Errors
    ///
    /// [`ScriptError::WrongKind`] for a kind the registry cannot hold.
    pub fn factory(&self) -> Result<BlockFactory, ScriptError> {
        let (kind, defined) = (self.kind, self.defined);
        let hosts = Arc::new(Hosts::new(Arc::clone(&self.source), self.limits));
        let build = move |params: &Params| -> Result<ScriptInstance, BlockError> {
            let host = hosts.host(types::settings(params))?;
            Ok(ScriptInstance::new(host, kind, defined))
        };
        Ok(match self.kind {
            BlockKind::Layer => BlockFactory::layer(move |params| Ok(Box::new(build(params)?))),
            BlockKind::Loss => BlockFactory::loss(move |params| Ok(Box::new(build(params)?))),
            BlockKind::Optimizer => {
                BlockFactory::optimizer(move |params| Ok(Box::new(build(params)?)))
            }
            BlockKind::Schedule => {
                BlockFactory::schedule(move |params| Ok(Box::new(build(params)?)))
            }
            BlockKind::Sampler => BlockFactory::sampler(move |params| Ok(Box::new(build(params)?))),
            BlockKind::Metric => BlockFactory::metric(move |params| Ok(Box::new(build(params)?))),
            BlockKind::DataStep => return Err(contract::wrong_kind()),
        })
    }

    /// The block for the registry: `spec` with its source set to this script, `example`
    /// for the acceptance check, and [`ScriptBlock::factory`].
    ///
    /// The kind of `spec` is left as it is; the registry refuses a block whose described
    /// kind differs from the kind of the script.
    ///
    /// # Errors
    ///
    /// The errors of [`ScriptBlock::factory`].
    pub fn into_block(self, mut spec: BlockSpec, example: CheckCase) -> Result<Block, ScriptError> {
        let factory = self.factory()?;
        spec.source = Source::Script(self.source.to_string());
        Ok(Block {
            spec,
            example,
            factory,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::STACK_BYTES_PER_CALL_LEVEL;
    use crate::worker::started;
    use easylabs_api::{
        CheckSettings, ExampleInput, Ops, OpsError, PREDICTION, RefOps, TARGET, check_block,
    };
    use easylabs_ir::{DType, Dim, TensorType};
    use std::collections::BTreeMap;

    fn limits() -> ScriptLimits {
        ScriptLimits {
            max_source_bytes: 1_000,
            max_operations: 10_000,
            max_call_depth: 8,
            max_expression_depth: 32,
            max_string_bytes: 1_000,
            max_array_length: 100,
            max_map_entries: 100,
            max_variables: 100,
            max_functions: 10,
            max_tensor_values: 10_000,
            max_tensor_work: 100_000,
            max_state_values: 100,
            max_call_millis: None,
            stack_bytes: 16 * STACK_BYTES_PER_CALL_LEVEL,
        }
    }

    /// The acceptance check builds a block anew for every run, and runs it many times. A script
    /// is compiled again only while the instance before is still there.
    #[test]
    fn the_acceptance_check_compiles_a_script_no_more_than_twice() {
        let source = "fn loss(prediction, target) { mean(square(prediction - target)) }";
        let script = compile(source, BlockKind::Loss, &limits()).unwrap();
        let input = ExampleInput {
            tensor_type: TensorType {
                dtype: DType::F32,
                shape: vec![Dim::Fixed(2), Dim::Fixed(2)],
            },
            low: -2.0,
            high: 2.0,
        };
        let example = CheckCase {
            inputs: BTreeMap::from([
                (PREDICTION.to_owned(), input.clone()),
                (TARGET.to_owned(), input),
            ]),
            ..CheckCase::default()
        };
        let spec = BlockSpec::native(
            "script.squares",
            BlockKind::Loss,
            "Squares",
            "The mean of the squares.",
        );
        let block = script.into_block(spec, example).unwrap();
        let mut runs = 0;
        let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
            runs += 1;
            Ok(Box::new(RefOps::new(seed)))
        };
        let before = started();
        check_block(&block, &mut make_ops, &CheckSettings::default()).unwrap();
        let compiled = started() - before;
        assert!(runs > 20, "{runs} runs");
        assert!(compiled <= 2, "compiled {compiled} times for {runs} runs");
    }
}
