//! The bridge from a formula to a script: once, in one direction.

mod emit;
mod helpers;
mod reader;
mod script;

use crate::{
    BlockLimits, BlocksError, Created, ExampleFile, InputFile, OriginKind, Original, OutputFile,
    SourceLanguage,
    build::{FORMULA_INPUT, FORMULA_OUTPUT},
    create::{read_manifest, read_source},
    create_variant,
};
use easylabs_api::{BlockKind, InputSource, Registry};
use easylabs_formula::{FormulaBlock, FormulaError};
use easylabs_ir::{BlockId, FormulaLimits, fingerprint};
use std::path::Path;

/// The name under which an error of [`formula_to_script`] names the formula it was given.
const GIVEN: &str = "(formula)";

/// Turns a formula of `kind` into a script that computes the same values and refuses the
/// same inputs.
///
/// Every part of the formula becomes one variable of the script, computed in the order
/// of the formula: plain numbers in `f64` with the same functions, tensors through the
/// same tensor operations. Where the formula refuses a part (a divisor too close to zero,
/// a part that is not a finite `f32`, a parameter beyond the largest number of the
/// project), the script throws the line and column of that part in the formula. The
/// bounds are those of `limits` at the time of the conversion; they are written into the
/// script. Parameters are read with `setting(name)`.
///
/// Both refuse a step count or run length beyond
/// [`SchedulePoint::MAX_COUNT`](easylabs_api::SchedulePoint::MAX_COUNT), a step count the
/// formula reads beyond 2^53, a part of plain numbers that falls below the smallest normal
/// `f64`, and a number that an `f32` cannot hold where it meets a tensor or leaves as a
/// learning rate.
///
/// What still differs, in one direction only: before a `sum` or `mean` of a tensor, the
/// script host bounds every sum it could form and refuses one that could leave the range
/// of `f32` (`EL-SCRIPT-022`); the formula computes such a sum, which may then be
/// infinite, as it computes `exp` or `square` of large values. A layer, loss or metric
/// reports at its first call what a formula reports when its block is built.
///
/// A formula with `pick` becomes a script with an `accepts` that takes a target of whole
/// numbers, one for every position of the prediction, as the formula does. Both refuse a
/// number outside the last axis, each with its own words.
///
/// # Errors
///
/// [`BlocksError::Formula`] for a formula that cannot be read;
/// [`BlocksError::NotEquivalent`] if the converter cannot vouch for the same behaviour,
/// for example because the limits allow no divisor; [`BlocksError::Conversion`] if the
/// script made from it is refused by the script host, for example because it needs more
/// variables than [`ScriptLimits`](easylabs_script::ScriptLimits) allow.
pub fn formula_to_script(
    source: &str,
    kind: BlockKind,
    limits: &BlockLimits,
) -> Result<String, BlocksError> {
    let formula = compiled(source, kind, limits)?;
    let not_equivalent = |reason: String| BlocksError::NotEquivalent { reason };
    let read = reader::read(source).map_err(not_equivalent)?;
    verify(source, kind, &limits.formula, &formula, &read).map_err(not_equivalent)?;
    let helpers = helpers::helpers(&limits.formula).ok_or_else(|| {
        not_equivalent(
            "the limits of the project allow no divisor (the largest number is 0)".to_owned(),
        )
    })?;
    let script = script::assemble(source, kind, &read, &helpers).map_err(not_equivalent)?;
    let refused = |reason: String, example: &str| BlocksError::Conversion {
        reason,
        example: example.to_owned(),
    };
    easylabs_script::compile(&script, kind, &limits.script).map_err(|error| {
        refused(
            format!(
                "the script made from it is refused: {} {}",
                error.code(),
                error.report()
            ),
            &script,
        )
    })?;
    Ok(script)
}

/// `source` as `easylabs-formula` reads it.
fn compiled(
    source: &str,
    kind: BlockKind,
    limits: &BlockLimits,
) -> Result<FormulaBlock, BlocksError> {
    easylabs_formula::compile(source, kind, &limits.formula).map_err(|error| BlocksError::Formula {
        block: BlockId::new(GIVEN),
        file: GIVEN.to_owned(),
        error: Box::new(error),
    })
}

/// Checks the reading of this crate against `easylabs-formula`: the same parameters in
/// the same order, the same number of parts, and the same place of the last part.
///
/// `easylabs-formula` refuses a formula with more parts than its limit and names the part
/// that is one too many, so a formula of `n` parts has to pass with the limit `n` and be
/// refused at the place of its last part with the limit `n - 1`.
fn verify(
    source: &str,
    kind: BlockKind,
    limits: &FormulaLimits,
    formula: &FormulaBlock,
    read: &reader::Formula,
) -> Result<(), String> {
    let declared: Vec<String> = formula
        .params()
        .into_iter()
        .map(|param| param.name)
        .collect();
    if declared != read.params {
        return Err(format!(
            "the formula declares the parameters {declared:?}, the converter read {:?}",
            read.params
        ));
    }
    let count = read.parts.len();
    let with_limit = |max_nodes: usize| {
        let limits = FormulaLimits {
            max_nodes,
            ..*limits
        };
        easylabs_formula::compile(source, kind, &limits)
    };
    let differs =
        || format!("the converter read {count} parts, a number easylabs-formula does not confirm");
    with_limit(count).map_err(|_| differs())?;
    let last = read
        .parts
        .last()
        .map(|(_, place)| *place)
        .ok_or_else(differs)?;
    match with_limit(count - 1) {
        Err(FormulaError::TooManyNodes { position, .. })
            if position.line == last.line && position.column == last.column =>
        {
            Ok(())
        }
        _ => Err(differs()),
    }
}

/// Makes the formula block `id` of the project into the new script block `new_id`.
///
/// The formula block stays as it is; the script block records it as its origin (how
/// [`OriginKind::Converted`]), and its starting point is the script as it was made, so
/// comparing and resetting work on the script. Parameters, ports and example are taken
/// from the formula block; a formula without an example gets the example of the formula
/// language, because a script needs one.
///
/// # Errors
///
/// [`BlocksError::Conversion`] if the block is no formula, the errors of
/// [`formula_to_script`], and those of [`create_variant`].
pub fn convert_to_script(
    root: &Path,
    id: &BlockId,
    new_id: &BlockId,
    limits: &BlockLimits,
    taken: &Registry,
) -> Result<Created, BlocksError> {
    let folder = crate::paths::Folder::open(root)?;
    let manifest = read_manifest(&folder, id, limits)?;
    if manifest.source.language != SourceLanguage::Formula {
        return Err(BlocksError::Conversion {
            reason: format!("the block \"{id}\" is a script already"),
            example: manifest.source.file,
        });
    }
    let source = read_source(&folder, &manifest, limits)?;
    drop(folder);
    let script = formula_to_script(&source, manifest.kind, limits)?;
    // The example the formula block runs, its own or that of the formula; the script states
    // it, since a script needs one.
    let example = match &manifest.example {
        Some(example) => example.clone(),
        None => {
            let formula = compiled(&source, manifest.kind, limits)?;
            ExampleFile::from(&formula.example())
        }
    };
    let (mut inputs, mut outputs) = (manifest.inputs.clone(), manifest.outputs.clone());
    if manifest.kind == BlockKind::Layer && inputs.is_empty() {
        inputs = vec![InputFile {
            name: FORMULA_INPUT.to_owned(),
            summary: "The tensor the script is applied to.".to_owned(),
            from: InputSource::Node,
        }];
        outputs = vec![OutputFile {
            name: FORMULA_OUTPUT.to_owned(),
            summary: "The result, in the shape of the input.".to_owned(),
        }];
    }
    let original = Original {
        id: manifest.id.clone(),
        version: "project".to_owned(),
        how: OriginKind::Converted,
        kind: manifest.kind,
        title: manifest.title.clone(),
        summary: manifest.summary.clone(),
        language: SourceLanguage::Script,
        sha256: fingerprint(source.as_bytes()),
        source: script,
        params: manifest.params.clone(),
        inputs,
        outputs,
        example: Some(example),
    };
    create_variant(root, &original, new_id, limits, taken)
}
