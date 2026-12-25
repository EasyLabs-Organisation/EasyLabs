//! What is written can be read again: a block is created or saved only if the project
//! then opens under the same limits.

mod common;

use common::*;
use easylabs_api::{BlockKind, CheckSettings, Ops, OpsError, Registry};
use easylabs_blocks::{
    BlockLimits, CancelSignal, Original, ProjectBlocks, Replicas, SourceLanguage, Trust,
    convert_to_script, create_block, create_variant, load_project, reset_variant, variant_diff,
    write_source,
};
use easylabs_ir::BlockId;

fn open(project: &TempProject, limits: &BlockLimits) -> ProjectBlocks {
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    load_project(
        &project.root,
        limits,
        &Trust::Own,
        &mut make_ops,
        &CheckSettings::default(),
        &CancelSignal::new(),
    )
    .unwrap_or_else(|error| panic!("the project opens: {} {error}", error.code()))
}

/// With `max_file_bytes = 180` and `max_blocks = 1`, two blocks with descriptions of 575
/// and 578 bytes could once be created, and the project no longer opened.
#[test]
fn a_block_is_created_only_if_the_project_opens_with_the_same_limits() {
    let project = TempProject::new("create-limits");
    let mut small = limits();
    small.max_file_bytes = 180;
    small.max_blocks = 1;
    let layer = |id: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x");
    let error = create_block(&project.root, &layer("first"), &small, &Registry::new())
        .expect_err("the description is longer than a file may be");
    assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");
    assert!(!project.exists("blocks/first.block.json"));
    assert!(!project.exists("blocks/first.formula"));
    assert!(open(&project, &small).blocks().is_empty());

    small.max_file_bytes = limits().max_file_bytes;
    create_block(&project.root, &layer("first"), &small, &Registry::new()).expect("one block fits");
    let error = create_block(&project.root, &layer("second"), &small, &Registry::new())
        .expect_err("a second block is one more than the project may hold");
    assert_eq!(error.code(), "EL-BLOCKS-012", "{error}");
    assert!(!project.exists("blocks/second.block.json"));
    let blocks = open(&project, &small);
    assert_eq!(blocks.blocks().len(), 1);
    assert!(blocks.blocks()[0].state.is_usable());
}

/// A save that would make the description longer than a file may be is refused, and the
/// block stays as it was.
#[test]
fn a_source_is_saved_only_if_the_block_opens_with_the_same_limits() {
    let project = TempProject::new("save-limits");
    let mut tight = limits();
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let length = project.read("blocks/a.block.json").len() as u64;
    tight.max_file_bytes = length + 8;
    let many = "param a = 1  # The first number.\nparam b = 2  # The second number.\nx * a + b";
    let id = BlockId::new("a");
    let error = write_source(
        &project.root,
        &id,
        many,
        &version_in(&project.root, &id, &tight),
        &tight,
    )
    .expect_err("the parameters make the description too long");
    assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");
    assert_eq!(project.read("blocks/a.formula"), "x");
    let blocks = open(&project, &tight);
    assert!(blocks.blocks()[0].state.is_usable());
    assert_eq!(blocks.blocks()[0].source.as_deref(), Some("x"));
}

/// The codes of the states of the blocks, in the order of the load: `usable` or the code
/// of the rejection.
fn states(project: &TempProject, limits: &BlockLimits) -> Vec<String> {
    open(project, limits)
        .blocks()
        .iter()
        .map(|block| match &block.state {
            easylabs_blocks::BlockState::Rejected { rejection } => rejection.code.clone(),
            state if state.is_usable() => "usable".to_owned(),
            state => format!("{state:?}"),
        })
        .collect()
}

/// The bytes a load reads for the block `id`: its description and its source.
fn cost(project: &TempProject, id: &str, source: &str) -> u64 {
    (project.read(&format!("blocks/{id}.block.json")).len()
        + project.read(&format!("blocks/{id}.{source}")).len()) as u64
}

/// With a budget that holds exactly the block `b`, creating `a` (which is loaded first)
/// once succeeded and made `b` unloadable.
#[test]
fn creating_a_block_never_pushes_another_one_past_the_load_budget() {
    let project = TempProject::new("create-budget");
    let layer = |id: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x");
    create(&project, &layer("b"));
    let mut tight = limits();
    tight.max_load_bytes = cost(&project, "b", "formula");
    assert_eq!(states(&project, &tight), ["usable"]);
    let error = create_block(&project.root, &layer("a"), &tight, &Registry::new())
        .expect_err("the project would no longer load whole");
    assert_eq!(error.code(), "EL-BLOCKS-028", "{error}");
    assert_eq!(error.file(), Some("blocks/b.block.json"), "{error}");
    assert_eq!(states(&project, &tight), ["usable"], "{error}");
    assert!(!project.exists("blocks/a.block.json"));
    assert!(!project.exists("blocks/a.formula"));
    assert!(!project.exists("blocks/a.formula.next"));
}

/// A block whose files fill the budget exactly could once be saved with a longer source,
/// and then no longer loaded.
#[test]
fn saving_a_source_never_pushes_the_block_past_the_load_budget() {
    let project = TempProject::new("save-budget");
    create(
        &project,
        &new_block("b", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let mut tight = limits();
    tight.max_load_bytes = cost(&project, "b", "formula");
    let id = BlockId::new("b");
    let base = version_in(&project.root, &id, &tight);
    let error = write_source(&project.root, &id, "x + 1", &base, &tight)
        .expect_err("the longer source does not fit the budget");
    assert_eq!(error.code(), "EL-BLOCKS-028", "{error}");
    assert_eq!(error.file(), Some("blocks/b.block.json"), "{error}");
    assert_eq!(states(&project, &tight), ["usable"]);
    assert_eq!(project.read("blocks/b.formula"), "x");
}

/// Counting the descriptions stops one above the limit, however many there are.
#[test]
fn counting_the_blocks_stops_one_above_the_limit() {
    let project = TempProject::new("count-limit");
    for index in 0..6 {
        create(
            &project,
            &new_block(
                &format!("b{index}"),
                BlockKind::Layer,
                SourceLanguage::Formula,
                "x",
            ),
        );
    }
    let mut two = limits();
    two.max_blocks = 2;
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    let error = load_project(
        &project.root,
        &two,
        &Trust::Own,
        &mut make_ops,
        &CheckSettings::default(),
        &CancelSignal::new(),
    )
    .expect_err("six blocks are more than two");
    assert_eq!(error.code(), "EL-BLOCKS-012");
    assert!(matches!(
        error,
        easylabs_blocks::BlocksError::TooManyBlocks { found: 3, limit: 2 }
    ));
}

/// A load reads all descriptions and sources together up to its budget; the blocks
/// beyond it are rejected, the others load.
#[test]
fn loading_reads_no_more_than_its_budget() {
    let project = TempProject::new("load-budget");
    for id in ["a", "b", "c"] {
        create(
            &project,
            &new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x"),
        );
    }
    let first =
        (project.read("blocks/a.block.json").len() + project.read("blocks/a.formula").len()) as u64;
    let mut budget = limits();
    budget.max_load_bytes = first;
    let blocks = open(&project, &budget);
    let states: Vec<(String, Option<String>)> = blocks
        .blocks()
        .iter()
        .map(|block| {
            let code = match &block.state {
                easylabs_blocks::BlockState::Rejected { rejection } => Some(rejection.code.clone()),
                _ => None,
            };
            (block.id.to_string(), code)
        })
        .collect();
    assert_eq!(
        states,
        vec![
            ("a".to_owned(), None),
            ("b".to_owned(), Some("EL-BLOCKS-027".to_owned())),
            ("c".to_owned(), Some("EL-BLOCKS-027".to_owned())),
        ]
    );
    assert!(blocks.blocks()[0].state.is_usable());
    budget.max_load_bytes = first * 3;
    assert!(
        open(&project, &budget)
            .blocks()
            .iter()
            .all(|block| block.state.is_usable())
    );
}

/// Comparing a variant with its starting point keeps to the work limit of the project.
#[test]
fn a_variant_is_compared_within_the_work_limit() {
    let project = TempProject::new("diff-limit");
    let start: String = (0..30)
        .map(|i| format!("x * {i}.0 + \n"))
        .collect::<String>()
        + "x";
    create(
        &project,
        &new_block("w", BlockKind::Layer, SourceLanguage::Formula, &start),
    );
    let original =
        easylabs_blocks::Original::from_project(&project.root, &BlockId::new("w"), &limits())
            .unwrap();
    easylabs_blocks::create_variant(
        &project.root,
        &original,
        &BlockId::new("v"),
        &limits(),
        &Registry::new(),
    )
    .unwrap();
    let changed: String = (0..30)
        .map(|i| format!("x * {i}.5 + \n"))
        .collect::<String>()
        + "x";
    let id = BlockId::new("v");
    write_source(
        &project.root,
        &id,
        &changed,
        &version_in(&project.root, &id, &limits()),
        &limits(),
    )
    .unwrap();
    let compared = |limits: &BlockLimits| {
        let (known, replicas) = (Registry::new(), Replicas::new());
        variant_diff(&project.root, &id, limits, &known, &replicas)
            .expect("the variant is compared")
            .diff
    };
    let full = compared(&limits());
    assert!(!full.coarse);
    let mut small = limits();
    small.max_diff_work = 10;
    let coarse = compared(&small);
    assert!(coarse.coarse);
    assert_eq!(coarse.lines.len(), 61);
}

/// Every file of the folder `blocks` with its bytes.
fn snapshot(project: &TempProject) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(project.path("blocks"))
        .map(|entries| {
            entries
                .map(|entry| {
                    let entry = entry.unwrap();
                    let name = entry.file_name().into_string().unwrap();
                    (name, std::fs::read(entry.path()).unwrap())
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// The bytes a load reads for every block of the project together: descriptions and
/// sources (no block of these tests has a `.next` file).
fn total(project: &TempProject) -> u64 {
    snapshot(project)
        .iter()
        .filter(|(name, _)| {
            name.ends_with(".block.json") || name.ends_with(".formula") || name.ends_with(".rhai")
        })
        .map(|(_, bytes)| bytes.len() as u64)
        .sum()
}

type Change<'a> =
    dyn Fn(&std::path::Path, &BlockLimits) -> Result<(), easylabs_blocks::BlocksError> + 'a;

/// Runs `change` on a project made by `prepare` three times: with the default limits, to
/// learn how many bytes a load reads afterwards; with exactly that budget, where it has to
/// succeed and leave every block usable; and with one byte less, where it has to be
/// refused with `EL-BLOCKS-028` and leave every file as it was.
fn at_the_edge(name: &str, prepare: &dyn Fn(&TempProject), change: &Change<'_>) {
    let probe = TempProject::new(name);
    prepare(&probe);
    change(&probe.root, &limits()).unwrap_or_else(|error| panic!("{name}: {error}"));
    let needed = total(&probe);

    let fits = TempProject::new(name);
    prepare(&fits);
    let mut edge = limits();
    edge.max_load_bytes = needed;
    change(&fits.root, &edge).unwrap_or_else(|error| panic!("{name} at {needed}: {error}"));
    let after = states(&fits, &edge);
    assert!(
        after.iter().all(|state| state == "usable"),
        "{name}: {after:?}"
    );

    let over = TempProject::new(name);
    prepare(&over);
    edge.max_load_bytes = needed - 1;
    let (files, before) = (snapshot(&over), states(&over, &edge));
    let error = change(&over.root, &edge).expect_err(name);
    assert_eq!(error.code(), "EL-BLOCKS-028", "{name}: {error}");
    assert_eq!(snapshot(&over), files, "{name}: nothing was written");
    assert_eq!(states(&over, &edge), before, "{name}");
}

const LONG: &str = "param a = 1  # The first number.\nparam b = 2  # The second number.\nx * a + b";

/// Every way that writes a description and a source keeps to the load budget, to the
/// byte: creating a block, creating a variant, converting a formula into a script, saving
/// a source and resetting a variant.
#[test]
fn every_way_of_writing_keeps_to_the_load_budget_to_the_byte() {
    let layer =
        |id: &str, source: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, source);
    let one = |project: &TempProject| create(project, &layer("w", LONG));
    at_the_edge("edge-create", &one, &|root, limits| {
        create_block(root, &layer("a", "x"), limits, &Registry::new()).map(|_| ())
    });
    at_the_edge("edge-variant", &one, &|root, limits| {
        let original = Original::from_project(root, &BlockId::new("w"), limits)?;
        create_variant(
            root,
            &original,
            &BlockId::new("v"),
            limits,
            &Registry::new(),
        )
        .map(|_| ())
    });
    at_the_edge("edge-convert", &one, &|root, limits| {
        convert_to_script(
            root,
            &BlockId::new("w"),
            &BlockId::new("s"),
            limits,
            &Registry::new(),
        )
        .map(|_| ())
    });
    at_the_edge("edge-save", &one, &|root, limits| {
        let id = BlockId::new("w");
        let base = version_in(root, &id, limits);
        write_source(root, &id, &format!("{LONG} + 1"), &base, limits).map(|_| ())
    });
    let shortened = |project: &TempProject| {
        one(project);
        let original =
            Original::from_project(&project.root, &BlockId::new("w"), &limits()).unwrap();
        let id = BlockId::new("v");
        create_variant(&project.root, &original, &id, &limits(), &Registry::new()).unwrap();
        let base = version_in(&project.root, &id, &limits());
        write_source(&project.root, &id, "x", &base, &limits()).unwrap();
    };
    at_the_edge("edge-reset", &shortened, &|root, limits| {
        let id = BlockId::new("v");
        reset_variant(root, &id, &version_in(root, &id, limits), limits)
    });
}

/// The limits of a file, of the number of blocks and of the load hold together, each to
/// its edge, and a refusal by one never lets a write past another.
#[test]
fn the_limits_hold_together_at_their_edges() {
    let project = TempProject::new("all-limits");
    let layer =
        |id: &str, source: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, source);
    create(&project, &layer("a", "x"));
    let mut tight = limits();
    tight.max_blocks = 2;
    tight.max_file_bytes = project.read("blocks/a.block.json").len() as u64 + 64;
    let id = BlockId::new("a");

    // A source exactly as long as a file may be is saved; one byte more is refused.
    let longest = format!("x{}", " ".repeat(tight.max_file_bytes as usize - 1));
    write_source(
        &project.root,
        &id,
        &longest,
        &version_in(&project.root, &id, &tight),
        &tight,
    )
    .expect("a source of the largest size");
    let longer = format!("{longest} ");
    let error = write_source(
        &project.root,
        &id,
        &longer,
        &version_in(&project.root, &id, &tight),
        &tight,
    )
    .expect_err("one byte more than a file may be");
    assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");

    // The budget is what the project takes now: a second block does not fit, even though
    // the count would allow it.
    tight.max_load_bytes = total(&project);
    let error = create_block(&project.root, &layer("b", "x"), &tight, &Registry::new())
        .expect_err("no room in the budget");
    assert_eq!(error.code(), "EL-BLOCKS-028", "{error}");

    // With room in the budget, the second block is made, and a third one is one more than
    // the count allows, whatever the budget.
    tight.max_load_bytes = u64::MAX;
    create_block(&project.root, &layer("b", "x"), &tight, &Registry::new()).expect("two fit");
    let error = create_block(&project.root, &layer("c", "x"), &tight, &Registry::new())
        .expect_err("three are too many");
    assert_eq!(error.code(), "EL-BLOCKS-012", "{error}");
    tight.max_load_bytes = total(&project);
    assert_eq!(states(&project, &tight), ["usable", "usable"]);
    // Shrinking a source always fits.
    write_source(
        &project.root,
        &id,
        "x",
        &version_in(&project.root, &id, &tight),
        &tight,
    )
    .expect("a smaller source");
    assert_eq!(states(&project, &tight), ["usable", "usable"]);
}

/// A schedule whose example asks for `steps` steps: its check does `steps` units of work.
fn schedule(id: &str, steps: u64) -> easylabs_blocks::NewBlock {
    let mut block = new_block(id, BlockKind::Schedule, SourceLanguage::Formula, "lr * 0.5");
    block.example = Some(easylabs_blocks::ExampleFile {
        params: std::collections::BTreeMap::from([(
            "lr".to_owned(),
            easylabs_ir::ParamValue::Float(0.1),
        )]),
        inputs: Default::default(),
        sizes: Default::default(),
        steps,
        learning_rate: 0.1,
    });
    block
}

/// The example of one block may ask for as many steps and values as the limits allow, and
/// not one more: on creating, on saving and on loading.
#[test]
fn the_example_of_a_check_keeps_to_its_limits_to_the_one() {
    let project = TempProject::new("check-limits");
    let mut tight = limits();
    tight.max_check_steps = 7;
    create_block(&project.root, &schedule("s7", 7), &tight, &Registry::new()).expect("7 steps");
    let error = create_block(&project.root, &schedule("s8", 8), &tight, &Registry::new())
        .expect_err("8 steps");
    assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");
    assert!(error.to_string().contains("example.steps"), "{error}");
    assert!(!project.exists("blocks/s8.block.json"));

    // A layer on `[batch, 4]` with a batch of 3 holds 12 values.
    let mut layer = new_block("l", BlockKind::Layer, SourceLanguage::Formula, "x");
    layer.example = Some(easylabs_blocks::ExampleFile::from(
        &easylabs_api::CheckCase {
            params: Default::default(),
            inputs: std::collections::BTreeMap::from([(
                "x".to_owned(),
                easylabs_api::ExampleInput {
                    tensor_type: batch_by_four(),
                    low: -1.0,
                    high: 1.0,
                },
            )]),
            sizes: std::collections::BTreeMap::from([("batch".to_owned(), 3)]),
            steps: 1,
            learning_rate: 0.1,
        },
    ));
    tight.max_check_values = 11;
    let error = create_block(&project.root, &layer, &tight, &Registry::new()).expect_err("12 > 11");
    assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");
    assert!(error.to_string().contains("example.inputs"), "{error}");
    tight.max_check_values = 12;
    create_block(&project.root, &layer, &tight, &Registry::new()).expect("12 values");
    assert_eq!(states(&project, &tight), ["usable", "usable"]);

    // A description changed by hand past the limit is rejected when it is loaded.
    let text = project
        .read("blocks/s7.block.json")
        .replace("\"steps\": 7", "\"steps\": 9");
    assert!(text.contains("\"steps\": 9"), "{text}");
    project.write("blocks/s7.block.json", &text);
    let after = states(&project, &tight);
    assert_eq!(after, ["usable", "EL-BLOCKS-004"]);
}

/// All checks of one load together do at most the work the limits allow, to the unit; a
/// write that would push a block past it is refused before anything is written.
#[test]
fn the_checks_of_one_load_keep_to_their_work_together() {
    let project = TempProject::new("check-work");
    for (id, steps) in [("a", 5), ("b", 6)] {
        create(&project, &schedule(id, steps));
    }
    let mut tight = limits();
    // Each of the 11 steps is set aside as often as a check may run the example.
    tight.max_load_check_work = 11 * BlockLimits::RUNS_PER_CHECK;
    assert_eq!(states(&project, &tight), ["usable", "usable"]);
    tight.max_load_check_work = 11 * BlockLimits::RUNS_PER_CHECK - 1;
    assert_eq!(states(&project, &tight), ["usable", "EL-BLOCKS-031"]);
    tight.max_load_check_work = 11 * BlockLimits::RUNS_PER_CHECK;
    let before = snapshot(&project);
    let error = create_block(&project.root, &schedule("c", 1), &tight, &Registry::new())
        .expect_err("one more unit of work than there is");
    assert_eq!(error.code(), "EL-BLOCKS-028", "{error}");
    assert_eq!(snapshot(&project), before);
    let id = BlockId::new("a");
    let longer = project.read("blocks/a.formula");
    let base = version_in(&project.root, &id, &tight);
    // The same work with another text fits; the description keeps its example.
    write_source(&project.root, &id, &format!("{longer} * 1"), &base, &tight).expect("same work");
    assert_eq!(states(&project, &tight), ["usable", "usable"]);
}
