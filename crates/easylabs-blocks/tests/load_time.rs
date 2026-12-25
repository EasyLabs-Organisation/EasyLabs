//! How long one load of a project may keep a computer busy: the work its checks do, the
//! time it may take, and the signal that ends it.

mod common;

use common::*;
use easylabs_api::{
    BlockKind, CheckCase, CheckSettings, ExampleInput, InputSource, Ops, OpsError, Registry,
};
use easylabs_blocks::{
    BlockLimits, BlockState, BlocksError, CancelSignal, ExampleFile, InputFile, NewBlock,
    OutputFile, ProjectBlocks, SourceLanguage, Trust, create_block, load_project,
};
use easylabs_ir::{DType, Dim, TensorType};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// A script layer with the input `x` of shape `[3, width]` and the output `out`, with the
/// further functions `more`.
fn script_layer(id: &str, width: usize, forward: &str, more: &str) -> NewBlock {
    let source = format!(
        "fn infer(inputs) {{ #{{ out: inputs.x }} }}\n\
         fn forward(inputs, params) {{ let x = inputs.x; {forward} }}\n{more}\n"
    );
    let mut block = new_block(id, BlockKind::Layer, SourceLanguage::Script, &source);
    block.inputs = vec![InputFile {
        name: "x".to_owned(),
        summary: "The input.".to_owned(),
        from: InputSource::Node,
    }];
    block.outputs = vec![OutputFile {
        name: "out".to_owned(),
        summary: "The output.".to_owned(),
    }];
    let input = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(3), Dim::Fixed(width)],
        },
        low: -2.0,
        high: 2.0,
    };
    block.example = Some(ExampleFile::from(&CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::from([("x".to_owned(), input)]),
        sizes: BTreeMap::new(),
        steps: 1,
        learning_rate: 0.1,
    }));
    block
}

/// The steps of the example of a schedule that is asked for the rate of every one of them:
/// the check leaves out steps of a longer run.
const STEPS: u64 = 4096;

/// A project with one script schedule that does `work` at every step of a run of [`STEPS`]
/// steps, and nothing in a run of another length, and limits that allow that.
fn schedule_project(name: &str, work: &str) -> (TempProject, BlockLimits) {
    let source = format!(
        "fn learning_rate(step, total_steps) {{\n\
         if total_steps == {STEPS} {{ {work} }}\n0.5 }}\n"
    );
    let mut block = new_block("a", BlockKind::Schedule, SourceLanguage::Script, &source);
    block.example = Some(ExampleFile::from(&CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::new(),
        sizes: BTreeMap::new(),
        steps: STEPS,
        learning_rate: 0.1,
    }));
    let mut limits = limits();
    limits.max_check_steps = STEPS;
    limits.max_load_check_work = u64::MAX;
    let project = TempProject::new(name);
    create_block(&project.root, &block, &limits, &Registry::new()).expect("it is created");
    (project, limits)
}

/// A schedule that spins for a while at every step. Each call keeps to the limits of a
/// script; only the [`STEPS`] calls of one run together take from many seconds to minutes.
fn slow_project(name: &str) -> (TempProject, BlockLimits) {
    schedule_project(name, "let n = 0; while n < 15000 { n += 1; }")
}

/// Which run of a load is the first one over all [`STEPS`] steps, counted from 1, and how
/// long the load takes until then. The check asks about the first step of runs of other
/// lengths before, and a schedule that fails at the first step of this one ends there.
fn first_long_run() -> (u64, Duration) {
    let (project, limits) = schedule_project("fails-at-once", "throw \"no rate\";");
    let mut runs = 0;
    let start = Instant::now();
    let blocks = load(&project, &limits, &CancelSignal::new(), |run| runs = run)
        .expect("the project is loaded");
    assert_ne!(words(&blocks), ["usable"]);
    (runs, start.elapsed())
}

/// Loads the project under `limits` and calls `at_run` with the number of every run of a
/// block, counted from 1, before the run.
fn load(
    project: &TempProject,
    limits: &BlockLimits,
    cancel: &CancelSignal,
    mut at_run: impl FnMut(u64),
) -> Result<ProjectBlocks, BlocksError> {
    let mut runs = 0;
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        runs += 1;
        at_run(runs);
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    load_project(
        &project.root,
        limits,
        &Trust::Own,
        &mut make_ops,
        &CheckSettings::default(),
        cancel,
    )
}

/// The state of every block in a word: `usable`, or the code of the rejection.
fn words(blocks: &ProjectBlocks) -> Vec<String> {
    blocks
        .blocks()
        .iter()
        .map(|block| match &block.state {
            state if state.is_usable() => "usable".to_owned(),
            BlockState::Rejected { rejection } => rejection.code.clone(),
            other => other.describe(),
        })
        .collect()
}

/// The check runs a block once for every probe point, step length and direction. The work
/// it does is counted run by run, whatever it was thought to be before.
#[test]
fn the_checks_of_a_load_stay_within_the_work_they_may_do() {
    for width in [4_usize, 16, 32] {
        let project = TempProject::new("check-runs");
        create(&project, &script_layer("a", width, "#{ out: x * 2.0 }", ""));
        let values = 3 * width as u64;
        let mut limits = limits();
        for allowed in [values, values * BlockLimits::RUNS_PER_CHECK] {
            limits.max_load_check_work = allowed;
            let mut runs = 0;
            let blocks = load(&project, &limits, &CancelSignal::new(), |run| runs = run)
                .expect("the project is loaded");
            let word = &words(&blocks)[0];
            assert!(
                runs * values <= allowed,
                "{values} values: {runs} runs, the limit is {allowed}, {word}"
            );
            let whole = allowed > values;
            assert_eq!(word, if whole { "usable" } else { "EL-BLOCKS-031" });
        }
    }
}

/// The trainable values of a layer stand in its code, so they are not known when work is
/// set aside for its check. Every run fills and reads them all the same.
#[test]
fn the_trainable_values_of_a_layer_count_as_work() {
    let declare = "fn params(inputs) {\n\
                   [#{ name: \"w\", shape: [1000], init: \"constant\", value: 0.0 }] }";
    let project = TempProject::new("check-weights");
    let forward = "#{ out: x + sum(params.w) }";
    create(&project, &script_layer("a", 4, forward, declare));
    let mut limits = limits();
    let generous = load(&project, &limits, &CancelSignal::new(), |_| ()).expect("it is loaded");
    assert_eq!(
        words(&generous),
        ["usable"],
        "{:?}",
        generous.blocks()[0].state
    );

    limits.max_load_check_work = 12 * BlockLimits::RUNS_PER_CHECK;
    let mut runs = 0;
    let blocks = load(&project, &limits, &CancelSignal::new(), |run| runs = run)
        .expect("the project is loaded");
    assert_eq!(words(&blocks), ["EL-BLOCKS-031"]);
    assert!(
        runs * 1012 <= limits.max_load_check_work,
        "{runs} runs of 1012 values"
    );
}

/// A load whose time is over checks nothing more, but every block can still be read, so
/// that a person can change the one that takes so long.
#[test]
fn a_load_whose_time_is_over_reads_the_blocks_and_checks_none() {
    let project = TempProject::new("no-time");
    for id in ["a", "b"] {
        let formula = new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x * 2.0");
        create(&project, &formula);
    }
    let mut limits = limits();
    limits.max_load_millis = 0;
    let mut runs = 0;
    let blocks = load(&project, &limits, &CancelSignal::new(), |run| runs = run)
        .expect("the project is loaded");
    assert_eq!(words(&blocks), ["EL-BLOCKS-034", "EL-BLOCKS-034"]);
    assert_eq!(runs, 0);
    for block in blocks.blocks() {
        assert_eq!(block.source.as_deref(), Some("x * 2.0"));
        assert!(block.version.is_some(), "the block can be written again");
    }
}

/// One block that takes long costs its own acceptance and that of the blocks after it, not
/// that of the blocks before it.
#[test]
fn the_blocks_checked_in_time_stay_accepted() {
    let project = TempProject::new("some-time");
    let formula = |id: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x * 2.0");
    create(&project, &formula("a"));
    let mut runs_of_one = 0;
    let first = load(&project, &limits(), &CancelSignal::new(), |run| {
        runs_of_one = run
    })
    .expect("the project is loaded");
    assert_eq!(words(&first), ["usable"]);
    create(&project, &formula("b"));
    create(&project, &formula("c"));

    let mut limits = limits();
    limits.max_load_millis = 4_000;
    let mut runs = 0;
    let blocks = load(&project, &limits, &CancelSignal::new(), |run| {
        runs = run;
        if run == runs_of_one + 1 {
            std::thread::sleep(Duration::from_millis(limits.max_load_millis));
        }
    })
    .expect("the project is loaded");
    assert_eq!(words(&blocks), ["usable", "EL-BLOCKS-034", "EL-BLOCKS-034"]);
    assert_eq!(
        runs,
        runs_of_one + 1,
        "the run that took so long was the last"
    );
}

/// One run of a schedule asks for the learning rate of every step. The time is looked at
/// before every step, so the first long run is not computed to its end.
#[test]
fn a_slow_script_does_not_keep_a_load_busy_beyond_its_time() {
    let (first_long, quick) = first_long_run();
    let (project, mut limits) = slow_project("slow-check");
    // Enough to come to the long run, and far too little for all of its steps.
    let allowed = quick * 3 + Duration::from_millis(300);
    limits.max_load_millis = u64::try_from(allowed.as_millis()).expect("a short time");
    let mut runs = 0;
    let start = Instant::now();
    let blocks = load(&project, &limits, &CancelSignal::new(), |run| runs = run)
        .expect("the project is loaded");
    let spent = start.elapsed();
    assert_eq!(words(&blocks), ["EL-BLOCKS-034"], "after {spent:?}");
    assert!(
        runs <= first_long,
        "{runs} runs: the time was over within the first long one, number {first_long}"
    );
    // The last call may take as long as the limits of a script allow; far less than all steps.
    let longest = Duration::from_millis(limits.script.max_call_millis.unwrap_or(0));
    assert!(
        spent < allowed + longest,
        "it took {spent:?} of {allowed:?}"
    );
}

/// The signal ends a load between two runs, and nothing of it is a result.
#[test]
fn a_cancelled_load_ends_at_once_without_a_result() {
    let project = TempProject::new("cancelled");
    for id in ["a", "b"] {
        let formula = new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x * 2.0");
        create(&project, &formula);
    }
    let cancel = CancelSignal::new();
    let mut runs = 0;
    let error = load(&project, &limits(), &cancel, |run| {
        runs = run;
        if run == 3 {
            cancel.cancel();
        }
    })
    .expect_err("the load was cancelled");
    assert_eq!(error.code(), "EL-BLOCKS-035", "{error}");
    assert_eq!(runs, 3);

    // A signal that was given before ends the load before it runs anything.
    let error = load(&project, &limits(), &cancel, |_| panic!("a block was run"))
        .expect_err("the load was cancelled");
    assert_eq!(error, BlocksError::LoadCancelled);
}

/// The signal is looked at before every step of a schedule, not only between two runs.
#[test]
fn a_cancelled_load_does_not_wait_for_all_steps() {
    let (first_long, _) = first_long_run();
    let (project, limits) = slow_project("cancelled-steps");
    let cancel = CancelSignal::new();
    let mut runs = 0;
    let mut start = Instant::now();
    let error = load(&project, &limits, &cancel, |run| {
        runs = run;
        if run == first_long {
            start = Instant::now();
            let later = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                later.cancel();
            });
        }
    })
    .expect_err("the load was cancelled");
    let spent = start.elapsed();
    assert_eq!(error, BlocksError::LoadCancelled);
    assert_eq!(runs, first_long, "the second long run did not begin");
    let longest = Duration::from_millis(limits.script.max_call_millis.unwrap_or(0));
    assert!(spent < longest * 3, "it took {spent:?}");
}

/// The calls of an optimizer and a schedule go through a wrapper that counts them; the two
/// are accepted as before.
#[test]
fn an_optimizer_and_a_schedule_are_accepted_while_their_steps_are_counted() {
    let project = TempProject::new("counted-steps");
    let mut optimizer = new_block(
        "a",
        BlockKind::Optimizer,
        SourceLanguage::Script,
        easylabs_script::examples::MOMENTUM,
    );
    let momentum = float_param("momentum", 0.9);
    optimizer.params = vec![easylabs_blocks::ParamFile::from(&momentum)];
    optimizer.example = Some(ExampleFile::from(&optimizer_example(&[])));
    create(&project, &optimizer);
    let schedule = new_block(
        "b",
        BlockKind::Schedule,
        SourceLanguage::Formula,
        "lr * 0.5",
    );
    create(&project, &schedule);
    let blocks = load(&project, &limits(), &CancelSignal::new(), |_| ()).expect("it is loaded");
    let states: Vec<&BlockState> = blocks.blocks().iter().map(|block| &block.state).collect();
    assert_eq!(words(&blocks), ["usable", "usable"], "{states:?}");
}
