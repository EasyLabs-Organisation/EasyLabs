//! An example is checked against the same limits by the same rule, however it came to
//! exist: stated in the description, or the example of the formula language that a formula
//! without one runs. Every way into a project (creating, saving, loading, a variant, a
//! conversion) gives the same verdict for both, and that verdict is the one the test works
//! out on its own from the steps and values of the example.

#[path = "common/mod.rs"]
mod common;

use common::*;
use easylabs_api::{BlockKind, CheckCase, CheckSettings, Ops, OpsError, Registry};
use easylabs_blocks::{
    BlockLimits, BlockState, CancelSignal, ExampleFile, NewBlock, Original, ParamFile, RangeFile,
    SourceLanguage, Trust, convert_to_script, create_block, create_variant, load_project,
    write_source,
};
use easylabs_ir::{BlockId, Dim};

/// A formula of every kind formulas describe, and the same formula with one more part
/// (the same work).
const FORMULAS: [(BlockKind, &str, &str); 4] = [
    (BlockKind::Layer, "x", "x * 1"),
    (
        BlockKind::Loss,
        "mean(square(pred - target))",
        "mean(square(pred - target)) * 1",
    ),
    (
        BlockKind::Metric,
        "mean(abs(pred - target))",
        "mean(abs(pred - target)) * 1",
    ),
    (BlockKind::Schedule, "lr * 0.5", "lr * 0.5 * 1"),
];

/// How an example came to exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    /// The description states none; the formula language gives it.
    Generated,
    /// The description states the very same example.
    Stated,
}

/// The example of the formula language for `source`, as the formula crate makes it.
fn language_example(kind: BlockKind, source: &str) -> CheckCase {
    easylabs_formula::compile(source, kind, &limits().formula)
        .expect("the formula compiles")
        .example()
}

/// The steps and values of `case`, worked out here: every named length resolved by the
/// sizes of the example, the values of all tensors added up.
fn steps_and_values(case: &CheckCase) -> (u64, u64) {
    let values = case
        .inputs
        .values()
        .map(|input| {
            input
                .tensor_type
                .shape
                .iter()
                .map(|dim| match dim {
                    Dim::Fixed(length) => *length as u64,
                    Dim::Symbol(name) => case.sizes[name] as u64,
                })
                .product::<u64>()
        })
        .sum();
    (case.steps, values)
}

/// A block of `kind` with `source`, whose example is made as `made`, with the parameter
/// ranges `params`.
fn block(id: &str, kind: BlockKind, source: &str, made: Made, params: &[ParamFile]) -> NewBlock {
    let mut block = new_block(id, kind, SourceLanguage::Formula, source);
    block.params = params.to_vec();
    if made == Made::Stated {
        block.example = Some(ExampleFile::from(&language_example(kind, source)));
    }
    block
}

/// What a step gave: `ok`, or the code of the error.
fn verdict<T>(result: Result<T, easylabs_blocks::BlocksError>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_owned(),
    }
}

/// The state of the block `id` after a load under `limits`: `ok` for a usable block, the
/// code of the rejection otherwise.
fn loaded(project: &TempProject, limits: &BlockLimits, id: &str) -> String {
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    let blocks = load_project(
        &project.root,
        limits,
        &Trust::Own,
        &mut make_ops,
        &CheckSettings::default(),
        &CancelSignal::new(),
    )
    .expect("the project is loaded");
    let block = blocks.get(&BlockId::new(id)).expect("the block is listed");
    match &block.state {
        state if state.is_usable() => "ok".to_owned(),
        BlockState::Rejected { rejection } => rejection.code.clone(),
        state => format!("{state:?}"),
    }
}

/// The verdict of every way into a project for a block of `kind` with `source` (and
/// `longer` for a save), whose example is made as `made`, under `tight`; the block that is
/// changed, loaded or copied is created under the ordinary limits first.
fn verdicts(
    name: &str,
    (kind, source, longer): (BlockKind, &str, &str),
    made: Made,
    params: &[ParamFile],
    tight: &BlockLimits,
) -> Vec<(&'static str, String)> {
    let project = TempProject::new(name);
    let taken = Registry::new();
    let mut found = vec![(
        "create",
        verdict(create_block(
            &project.root,
            &block("made", kind, source, made, params),
            tight,
            &taken,
        )),
    )];
    create(&project, &block("base", kind, source, made, params));
    let id = BlockId::new("base");
    found.push(("load", loaded(&project, tight, "base")));
    let original = Original::from_project(&project.root, &id, &limits()).expect("the original");
    found.push((
        "variant",
        verdict(create_variant(
            &project.root,
            &original,
            &BlockId::new("copy"),
            tight,
            &taken,
        )),
    ));
    found.push((
        "convert",
        verdict(convert_to_script(
            &project.root,
            &id,
            &BlockId::new("script"),
            tight,
            &taken,
        )),
    ));
    let base = version_in(&project.root, &id, &limits());
    found.push((
        "save",
        verdict(write_source(&project.root, &id, longer, &base, tight)),
    ));
    found
}

/// Every formula kind, with its example generated and stated, under limits on the steps
/// and on the values of one example one below, at and one above what the example asks for:
/// the verdict of every way into a project is the same for both, and it is the verdict the
/// test works out from the steps and values alone.
#[test]
fn an_example_meets_the_same_limits_however_it_came_to_exist() {
    let mut cases = 0;
    for (index, formula) in FORMULAS.into_iter().enumerate() {
        let (kind, source, _) = formula;
        let (steps, values) = steps_and_values(&language_example(kind, source));
        let around = |bound: u64| {
            let mut edges = vec![bound.saturating_sub(1), bound, bound + 1];
            edges.dedup();
            edges
        };
        for max_steps in around(steps) {
            for max_values in around(values) {
                let mut tight = limits();
                tight.max_check_steps = max_steps;
                tight.max_check_values = max_values;
                let fits = steps <= max_steps && values <= max_values;
                let expected = if fits { "ok" } else { "EL-BLOCKS-004" };
                let name = format!("examples-{index}-{max_steps}-{max_values}");
                let generated =
                    verdicts(&format!("{name}-g"), formula, Made::Generated, &[], &tight);
                let stated = verdicts(&format!("{name}-s"), formula, Made::Stated, &[], &tight);
                let context = format!(
                    "{kind:?} asks for {steps} steps and {values} values; the limits are \
                     {max_steps} and {max_values}"
                );
                assert_eq!(generated, stated, "{context}");
                for (way, found) in &generated {
                    assert_eq!(found, expected, "{way}: {context}");
                }
                cases += 1;
            }
        }
    }
    // Four kinds, three edges of the steps, two or three edges of the values (a schedule
    // has no tensors, so its values have no edge below 0).
    assert_eq!(cases, 3 * 9 + 3 * 2);
}

/// The range of a parameter holds the value the example gives it, whether the description
/// states the example or the formula language gives it: on creating, and on loading a
/// description changed by hand.
#[test]
fn a_range_meets_the_example_however_it_came_to_exist() {
    let (kind, source, _) = FORMULAS[3];
    let example = language_example(kind, source);
    let value = match example.params["lr"] {
        easylabs_ir::ParamValue::Float(value) => value,
        ref other => panic!("the learning rate of the example is {other:?}"),
    };
    let wide = RangeFile { min: 0.0, max: 1.0 };
    let ranges = [
        (wide, true),
        (
            RangeFile {
                min: value,
                max: 1.0,
            },
            true,
        ),
        (
            RangeFile {
                min: 0.0,
                max: value,
            },
            true,
        ),
        (
            RangeFile {
                min: value * 1.5,
                max: 1.0,
            },
            false,
        ),
        (
            RangeFile {
                min: 0.0,
                max: value * 0.5,
            },
            false,
        ),
    ];
    for (index, (range, fits)) in ranges.into_iter().enumerate() {
        let param = |range: RangeFile| ParamFile {
            name: "lr".to_owned(),
            kind: easylabs_api::ParamKind::Float,
            default: None,
            range: Some(range),
            summary: "The base learning rate.".to_owned(),
            advanced: false,
        };
        let expected = if fits { "ok" } else { "EL-BLOCKS-004" };
        let mut seen = Vec::new();
        for made in [Made::Generated, Made::Stated] {
            let project = TempProject::new(&format!("example-range-{index}-{made:?}"));
            let created = verdict(create_block(
                &project.root,
                &block("made", kind, source, made, &[param(range)]),
                &limits(),
                &Registry::new(),
            ));
            // The same range written into a description that was created with a wide one.
            create(
                &project,
                &block("edited", kind, source, made, &[param(wide)]),
            );
            let file = "blocks/edited.block.json";
            let text = project.read(file);
            let number = |value: f64| serde_json::to_string(&value).unwrap();
            for from in ["\"min\": 0.0", "\"max\": 1.0"] {
                assert_eq!(text.matches(from).count(), 1, "{text}");
            }
            let text = text
                .replace("\"min\": 0.0", &format!("\"min\": {}", number(range.min)))
                .replace("\"max\": 1.0", &format!("\"max\": {}", number(range.max)));
            project.write(file, &text);
            let on_load = loaded(&project, &limits(), "edited");
            assert_eq!(created, expected, "{made:?} {range:?}");
            assert_eq!(on_load, expected, "{made:?} {range:?}");
            seen.push((created, on_load));
        }
        assert_eq!(seen[0], seen[1], "{range:?}");
    }
}
