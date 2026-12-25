//! The example the acceptance check of a block runs, whichever way it came to exist.
//!
//! A block is checked with the example its description states. A formula whose description
//! states none is checked with the example of the formula language for its kind and its
//! parameters without a default ([`easylabs_formula::language_example`]). Both are the
//! same kind of thing and meet the same limits: [`used_example`] is the one place that says
//! which example a block runs, and every user of an example takes it from there — the rules
//! of a description ([`crate::rules`]), the block a registry gets ([`crate::build`]), the
//! work a load counts ([`crate::room`]) and the script a formula becomes
//! ([`crate::convert_to_script`]).
//!
//! The example of the formula language follows from the description alone, so it is known
//! without compiling the source: also for a block of a project from elsewhere that is not
//! approved, whose source is never compiled. One thing is only in the source: a formula with
//! `pick` is run with numbers of answers as its target instead of a tensor of values. Where
//! the source is compiled, the block and the script made from it get that target from the
//! formula. The rules and the room are asked before, with the target of values: it has the
//! same named lengths and holds more values, so whatever passes them passes with the other.

use crate::{BlockManifest, ExampleFile, SourceLanguage};

/// The example a block runs, and whether its description states it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UsedExample {
    /// The example.
    pub example: ExampleFile,
    /// `true` if the description states it, `false` for the example of the formula
    /// language that a formula without one runs.
    pub stated: bool,
}

/// The example the acceptance check of the block described by `manifest` runs: the one the
/// description states, or for a formula without one the example of the formula language;
/// `None` for a script without one (which the rules refuse) and for a formula of a kind
/// formulas do not describe (which does not compile).
///
/// For a formula, the parameters without a default are taken from the description. A
/// formula is only checked if its description lists exactly the parameters, kinds and
/// defaults the formula declares (see `build`), so this is the example
/// [`easylabs_formula::FormulaBlock::example`] gives for every formula that is checked,
/// except for the target of one with `pick`; see the documentation of this module.
pub(crate) fn used_example(manifest: &BlockManifest) -> Option<UsedExample> {
    match &manifest.example {
        Some(example) => Some(UsedExample {
            example: example.clone(),
            stated: true,
        }),
        None if manifest.source.language == SourceLanguage::Formula => {
            let required: Vec<&str> = manifest
                .params
                .iter()
                .filter(|param| param.default.is_none())
                .map(|param| param.name.as_str())
                .collect();
            easylabs_formula::language_example(manifest.kind, &required).map(|case| UsedExample {
                example: ExampleFile::from(&case),
                stated: false,
            })
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ParamFile, SourceRef};
    use easylabs_api::{BlockKind, TARGET};
    use easylabs_ir::{BlockId, Hardware, SCHEMA_VERSION, SafetyProfile};

    /// For every kind a formula describes, with and without parameters that have no
    /// default, the example that follows from the description is the example the formula
    /// itself gives.
    #[test]
    fn the_example_of_a_formula_follows_from_its_description() {
        let limits = SafetyProfile::Standard
            .limits(&Hardware { memory_mib: 8_192 })
            .formula;
        let formulas = [
            (BlockKind::Layer, "x"),
            (BlockKind::Layer, "param a = 2  # A factor.\nx * a"),
            (BlockKind::Loss, "mean(square(pred - target))"),
            (BlockKind::Metric, "mean(abs(pred - target))"),
            (BlockKind::Schedule, "lr * 0.5"),
            (BlockKind::Schedule, "param f = 0.5  # A factor.\nlr * f"),
        ];
        for (kind, source) in formulas {
            let formula = easylabs_formula::compile(source, kind, &limits).expect(source);
            let manifest = BlockManifest {
                schema_version: SCHEMA_VERSION,
                id: BlockId::new("f"),
                kind,
                title: "F".to_owned(),
                summary: "A formula.".to_owned(),
                source: SourceRef {
                    language: SourceLanguage::Formula,
                    file: "f.formula".to_owned(),
                    sha256: "0".repeat(64),
                },
                params: formula.params().iter().map(ParamFile::from).collect(),
                inputs: Vec::new(),
                outputs: Vec::new(),
                example: None,
                origin: None,
            };
            let used = used_example(&manifest).expect(source);
            assert!(!used.stated, "{source}");
            assert_eq!(used.example.to_case(), formula.example(), "{source}");
            let stated = BlockManifest {
                example: Some(used.example.clone()),
                ..manifest
            };
            assert_eq!(
                used_example(&stated),
                Some(UsedExample {
                    example: used.example,
                    stated: true
                }),
                "{source}"
            );
        }
    }

    /// What the rules and the room are asked for a formula with `pick` is no less than what
    /// it runs: everything but the target is the same, and the target has fewer axes.
    #[test]
    fn the_example_of_a_formula_with_pick_is_smaller_than_the_one_of_its_description() {
        let limits = SafetyProfile::Standard
            .limits(&Hardware { memory_mib: 8_192 })
            .formula;
        let source = "-mean(pick(log_softmax(pred), target))";
        let formula = easylabs_formula::compile(source, BlockKind::Loss, &limits).expect(source);
        let mut run = formula.example();
        let mut asked = easylabs_formula::language_example(BlockKind::Loss, &[]).expect(source);
        let run_target = run.inputs.remove(TARGET).expect("a target");
        let asked_target = asked.inputs.remove(TARGET).expect("a target");
        assert_eq!(run, asked);
        let (_, positions) = asked_target
            .tensor_type
            .shape
            .split_last()
            .expect("an axis of answers");
        assert_eq!(run_target.tensor_type.shape, positions);
    }
}
