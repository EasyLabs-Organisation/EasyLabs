//! A description and its source, compiled into a block of the registry.

use crate::{
    BlockLimits, BlockManifest, BlocksError, ParamFile, SourceLanguage, example::used_example,
    rules::outside_range,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockSpec, InputSource, InputSpec, OutputSpec, Params,
};
use easylabs_formula::FormulaBlock;
use easylabs_script::ScriptBlock;

/// The input of a layer formula.
pub(crate) const FORMULA_INPUT: &str = "x";
/// The output of a layer formula.
pub(crate) const FORMULA_OUTPUT: &str = "out";

/// What compiling a source gave.
#[derive(Debug, Clone)]
enum Compiled {
    Formula(FormulaBlock),
    Script(ScriptBlock),
}

/// A block whose description and source fit together and compiled.
///
/// It keeps the compiled form, not a [`Block`]: a block of the registry cannot be copied,
/// so every [`CompiledBlock::block`] builds a new one.
#[derive(Debug, Clone)]
pub(crate) struct CompiledBlock {
    manifest: BlockManifest,
    source_file: String,
    compiled: Compiled,
}

impl CompiledBlock {
    /// Compiles `source` as `manifest` describes it, and checks that the description fits
    /// what the source defines. `file` is the source file, for messages.
    pub fn compile(
        manifest: &BlockManifest,
        source: &str,
        file: &str,
        limits: &BlockLimits,
    ) -> Result<Self, BlocksError> {
        let block = manifest.id.clone();
        let compiled = match manifest.source.language {
            SourceLanguage::Formula => {
                let formula = easylabs_formula::compile(source, manifest.kind, &limits.formula)
                    .map_err(|error| BlocksError::Formula {
                        block: block.clone(),
                        file: file.to_owned(),
                        error: Box::new(error),
                    })?;
                fits_formula(manifest, &formula)?;
                Compiled::Formula(formula)
            }
            SourceLanguage::Script => {
                let script = easylabs_script::compile(source, manifest.kind, &limits.script)
                    .map_err(|error| BlocksError::Script {
                        block: block.clone(),
                        file: file.to_owned(),
                        error: Box::new(error),
                    })?;
                Compiled::Script(script)
            }
        };
        Ok(Self {
            manifest: manifest.clone(),
            source_file: file.to_owned(),
            compiled,
        })
    }

    /// The description the block was compiled from.
    pub fn manifest(&self) -> &BlockManifest {
        &self.manifest
    }

    /// The file the source was read from, relative to the project folder.
    pub fn source_file(&self) -> &str {
        &self.source_file
    }

    /// A new block for a registry: the description as its [`BlockSpec`], the example the
    /// block runs ([`used_example`]: that of the description, for a formula without one the
    /// example of the formula itself, which knows how it reads its target), and a factory
    /// that refuses parameter values outside their ranges.
    pub fn block(&self) -> Result<Block, BlocksError> {
        let manifest = &self.manifest;
        let example = match &self.compiled {
            Compiled::Formula(formula) if manifest.example.is_none() => formula.example(),
            _ => used_example(manifest)
                .map(|used| used.example.to_case())
                .unwrap_or_default(),
        };
        let mut block = match &self.compiled {
            Compiled::Formula(formula) => {
                let mut block = formula.clone().into_block(
                    manifest.id.as_str(),
                    &manifest.title,
                    &manifest.summary,
                );
                if !manifest.inputs.is_empty() {
                    block.spec.inputs = inputs(manifest);
                    block.spec.outputs = outputs(manifest);
                }
                block.example = example;
                block
            }
            Compiled::Script(script) => {
                let spec = BlockSpec {
                    inputs: inputs(manifest),
                    outputs: outputs(manifest),
                    ..BlockSpec::native(
                        manifest.id.as_str(),
                        manifest.kind,
                        &manifest.title,
                        &manifest.summary,
                    )
                };
                script
                    .clone()
                    .into_block(spec, example)
                    .map_err(|error| BlocksError::Script {
                        block: manifest.id.clone(),
                        file: crate::paths::shown(&manifest.source.file),
                        error: Box::new(error),
                    })?
            }
        };
        block.spec.params = manifest.params.iter().map(ParamFile::to_spec).collect();
        block.spec.origin = manifest.origin.as_ref().map(|origin| origin.block.clone());
        block.factory = guarded(block.factory, &manifest.params);
        Ok(block)
    }
}

fn inputs(manifest: &BlockManifest) -> Vec<InputSpec> {
    manifest
        .inputs
        .iter()
        .map(|input| InputSpec {
            name: input.name.clone(),
            summary: input.summary.clone(),
            source: input.from,
        })
        .collect()
}

fn outputs(manifest: &BlockManifest) -> Vec<OutputSpec> {
    manifest
        .outputs
        .iter()
        .map(|output| OutputSpec::new(&output.name, &output.summary))
        .collect()
}

/// Checks that the description of a formula block names the parameters and ports the
/// formula defines.
fn fits_formula(manifest: &BlockManifest, formula: &FormulaBlock) -> Result<(), BlocksError> {
    let mismatch = |reason: String| BlocksError::Mismatch {
        block: manifest.id.clone(),
        reason,
    };
    let declared = formula.params();
    let names = |names: Vec<&str>| names.join(", ");
    let described: Vec<&str> = manifest
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    let defined: Vec<&str> = declared.iter().map(|param| param.name.as_str()).collect();
    if described != defined {
        return Err(mismatch(format!(
            "the description lists the parameters [{}], the formula declares [{}]",
            names(described),
            names(defined)
        )));
    }
    for (param, spec) in manifest.params.iter().zip(&declared) {
        let default = param
            .default
            .as_ref()
            .and_then(|value| spec.kind.convert(value));
        if param.kind != spec.kind || default != spec.default {
            return Err(mismatch(format!(
                "the parameter \"{}\" is described as a {} with the default {:?}; the formula \
                 declares a {} with the default {:?}",
                param.name, param.kind, param.default, spec.kind, spec.default
            )));
        }
    }
    let ports_fit = match manifest.kind {
        easylabs_api::BlockKind::Layer => {
            (manifest.inputs.is_empty() && manifest.outputs.is_empty())
                || (manifest.inputs.len() == 1
                    && manifest.inputs[0].name == FORMULA_INPUT
                    && manifest.inputs[0].from == InputSource::Node
                    && manifest.outputs.len() == 1
                    && manifest.outputs[0].name == FORMULA_OUTPUT)
        }
        _ => manifest.inputs.is_empty() && manifest.outputs.is_empty(),
    };
    if !ports_fit {
        return Err(mismatch(format!(
            "a layer formula has the wired input \"{FORMULA_INPUT}\" and the output \
             \"{FORMULA_OUTPUT}\", and no other ports"
        )));
    }
    Ok(())
}

/// Refuses a use whose parameter values leave their ranges.
fn in_range(params: &[ParamFile], given: &Params) -> Result<(), BlockError> {
    for param in params {
        if let Some(value) = given.get(&param.name)
            && let Some(reason) = outside_range(param, value)
        {
            return Err(BlockError::Param {
                param: param.name.clone(),
                reason,
            });
        }
    }
    Ok(())
}

/// `factory` with the range check of `params` in front.
fn guarded(factory: BlockFactory, params: &[ParamFile]) -> BlockFactory {
    let ranged: Vec<ParamFile> = params
        .iter()
        .filter(|param| param.range.is_some())
        .cloned()
        .collect();
    if ranged.is_empty() {
        return factory;
    }
    macro_rules! guard {
        ($build:ident, $make:ident) => {
            BlockFactory::$make(move |given: &Params| {
                in_range(&ranged, given)?;
                $build(given)
            })
        };
    }
    match factory {
        BlockFactory::Layer(build) => guard!(build, layer),
        BlockFactory::Loss(build) => guard!(build, loss),
        BlockFactory::Optimizer(build) => guard!(build, optimizer),
        BlockFactory::Schedule(build) => guard!(build, schedule),
        BlockFactory::Sampler(build) => guard!(build, sampler),
        BlockFactory::Metric(build) => guard!(build, metric),
    }
}
