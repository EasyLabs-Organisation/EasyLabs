//! Training and computing on a graphics card. On a machine without a usable card every
//! check here is reported as skipped, never as passed: a missing card is no fault of the
//! engine, but a run without one proves nothing about the card. With
//! `EASYLABS_GPU_REQUIRE=1` a skipped check makes the run fail.
//!
//! The standard blocks are held to what the processor computes, number by number. The whole
//! acceptance check of every block, which on a card takes more than an hour, runs only with
//! `EASYLABS_GPU_FULL=1`.
//!
//! The program has its own runner instead of the test harness, so that it can tell a
//! skipped check from a passed one.

mod common;

use common::{
    Setup, Task, VOCAB, bits,
    block_runs::{lengths, run_block},
    checked, largest_difference, llama_reference,
    llama_small::{random_weights, scores, setup, shapes, task_rows},
    lora::{model_part, same_names, spec},
    mlp, moe_task, parameters_of,
    runner::{self, GPU_REQUIRE, Outcome},
    train, transformer_block,
};
use easylabs_api::{
    CheckSettings, Engine, Forward, Generator, Ops, OpsError, Session, Tensors, check_block,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::DeviceChoice;
use std::{process::ExitCode, time::Instant};

/// Set to `1`, it adds the whole acceptance check of every standard block. The check runs a
/// block many thousand times and reads the numbers back each time.
const GPU_FULL: &str = "EASYLABS_GPU_FULL";

fn main() -> ExitCode {
    let mut checks: Vec<runner::Check> = vec![
        (
            "both_graphs_train_on_the_graphics_card",
            both_graphs_train_on_the_graphics_card,
        ),
        (
            "a_checkpoint_moves_between_the_processor_and_the_graphics_card",
            a_checkpoint_moves_between_the_processor_and_the_graphics_card,
        ),
        (
            "the_graphics_card_is_listed_with_its_interface_and_not_as_exact",
            the_graphics_card_is_listed_with_its_interface_and_not_as_exact,
        ),
        (
            "the_standard_blocks_compute_the_same_on_the_graphics_card",
            the_standard_blocks_compute_the_same_on_the_graphics_card,
        ),
        (
            "on_the_graphics_card_the_model_agrees_with_the_published_definition",
            on_the_graphics_card_the_model_agrees_with_the_published_definition,
        ),
        (
            "the_router_keeps_the_same_experts_on_the_graphics_card",
            the_router_keeps_the_same_experts_on_the_graphics_card,
        ),
        (
            "a_mixture_of_experts_trains_on_the_graphics_card",
            a_mixture_of_experts_trains_on_the_graphics_card,
        ),
        (
            "an_adapter_on_the_graphics_card_starts_exactly_trains_alone_and_merges_exactly",
            an_adapter_on_the_graphics_card_starts_exactly_trains_alone_and_merges_exactly,
        ),
    ];
    let whole: runner::Check = (
        "the_standard_blocks_pass_the_acceptance_check_on_the_graphics_card",
        the_standard_blocks_pass_the_acceptance_check_on_the_graphics_card,
    );
    if runner::is_required(GPU_FULL) {
        checks.push(whole);
    } else {
        println!("left out, it takes more than an hour: {}", whole.0);
        println!("With {GPU_FULL}=1 it runs too.");
    }
    runner::run(&checks, GPU_REQUIRE)
}

/// A session on the graphics card, or why the machine has no usable one.
fn gpu_session(setup: &Setup) -> Result<Box<dyn Session>, Outcome> {
    match setup.compile(DeviceChoice::Gpu) {
        Ok(session) => Ok(session),
        Err(error) if error.can_fall_back_to_cpu() => Err(Outcome::Skipped(error.to_string())),
        Err(error) => panic!("{error}"),
    }
}

fn both_graphs_train_on_the_graphics_card() -> Outcome {
    for graph in [mlp(), transformer_block()] {
        let setup = Setup::new(graph).with_adamw();
        let mut session = match gpu_session(&setup) {
            Ok(session) => session,
            Err(skipped) => return skipped,
        };
        let reports = train(session.as_mut(), &mut Task::new(setup.seed), 50);
        assert!(
            reports[49].loss < 0.5,
            "{}: {} -> {}",
            setup.graph.name,
            reports[0].loss,
            reports[49].loss
        );
        // The processor computes the same model: the losses agree to rounding.
        let mut on_cpu = setup.cpu();
        let expected = train(on_cpu.as_mut(), &mut Task::new(setup.seed), 3);
        for (one, other) in reports.iter().zip(&expected) {
            assert!(
                (one.loss - other.loss).abs() < 1e-3,
                "step {}: {} on the card, {} on the processor",
                one.step,
                one.loss,
                other.loss
            );
        }
    }
    Outcome::Passed
}

fn a_checkpoint_moves_between_the_processor_and_the_graphics_card() -> Outcome {
    let scratch = common::Scratch::new("gpu-checkpoint");
    let setup = Setup::new(transformer_block()).with_adamw();
    let mut on_card = match gpu_session(&setup) {
        Ok(session) => session,
        Err(skipped) => return skipped,
    };
    let mut task = Task::new(setup.seed);
    let mut on_cpu = setup.cpu();
    train(on_cpu.as_mut(), &mut task, 4);
    let path = scratch.file("from-cpu");
    on_cpu.save(&path).unwrap();

    on_card.load(checked(&path)).unwrap();
    assert_eq!(on_card.steps_done(), 4);
    let batch = task.next_batch();
    let (card, cpu) = (on_card.eval(&batch).unwrap(), on_cpu.eval(&batch).unwrap());
    let difference = (card.loss.unwrap() - cpu.loss.unwrap()).abs();
    assert!(difference < 1e-3, "the losses differ by {difference}");
    let report = on_card.train_step(&batch).unwrap();
    assert_eq!(report.step, 4);

    let back = scratch.file("from-card");
    on_card.save(&back).unwrap();
    on_cpu.load(checked(&back)).unwrap();
    assert_eq!(on_cpu.steps_done(), 5);
    Outcome::Passed
}

fn the_graphics_card_is_listed_with_its_interface_and_not_as_exact() -> Outcome {
    let devices = BurnEngine::new().devices();
    let Some(card) = devices
        .iter()
        .find(|device| device.kind == DeviceChoice::Gpu)
    else {
        return Outcome::Skipped("the machine lists no graphics card".to_owned());
    };
    println!("graphics card: {}", card.name);
    assert!(!card.repeats_exactly);
    assert!(!card.name.is_empty());
    if cfg!(windows) {
        // DirectX 12 is not offered: on Windows a card is reached through Vulkan only.
        assert!(card.name.contains("Vulkan"), "{}", card.name);
    }
    Outcome::Passed
}

/// Every standard block gives on the card what it gives on the processor, where the
/// acceptance check holds its values to its reference and its derivatives to the slopes of
/// the values. So the card is right wherever the processor is.
fn the_standard_blocks_compute_the_same_on_the_graphics_card() -> Outcome {
    let engine = BurnEngine::new();
    if let Err(error) = engine.ops(DeviceChoice::Gpu, 0) {
        return Outcome::Skipped(error.to_string());
    }
    let registry = standard_registry().unwrap();
    for block in registry.blocks() {
        let id = &block.spec.id;
        let started = Instant::now();
        let mut furthest = 0.0_f64;
        for sizes in lengths(block) {
            for seed in 0..3 {
                let place = format!("{id}, seed {seed}, lengths {sizes:?}");
                let run_on = |device: DeviceChoice| {
                    let mut ops = engine.ops(device, seed).unwrap();
                    run_block(block, &sizes, seed, ops.as_mut())
                };
                match (run_on(DeviceChoice::Gpu), run_on(DeviceChoice::Cpu)) {
                    (Ok(card), Ok(processor)) => {
                        let difference = card
                            .compare(&processor)
                            .unwrap_or_else(|difference| panic!("{place}: {difference}"));
                        furthest = furthest.max(difference);
                    }
                    // A block may refuse a length its parameters do not allow, but not the
                    // lengths of its example.
                    (Err(card), Err(processor)) => {
                        assert_eq!(card.code(), processor.code(), "{place}: {card}");
                        assert_ne!(sizes, block.example.sizes, "{place}: {card}");
                    }
                    (Err(card), Ok(_)) => panic!("{place}: only the card refuses: {card}"),
                    (Ok(_), Err(processor)) => {
                        panic!("{place}: only the processor refuses: {processor}")
                    }
                }
            }
        }
        println!(
            "{id}: at most {furthest:.1e} apart, {:.1?}",
            started.elapsed()
        );
    }
    Outcome::Passed
}

fn the_standard_blocks_pass_the_acceptance_check_on_the_graphics_card() -> Outcome {
    let engine = BurnEngine::new();
    if let Err(error) = engine.ops(DeviceChoice::Gpu, 0) {
        return Outcome::Skipped(error.to_string());
    }
    let mut make =
        |seed: u64| -> Result<Box<dyn Ops>, OpsError> { engine.ops(DeviceChoice::Gpu, seed) };
    let registry = standard_registry().unwrap();
    for block in registry.blocks() {
        let started = Instant::now();
        check_block(block, &mut make, &CheckSettings::default())
            .unwrap_or_else(|error| panic!("{error}"));
        println!("{}: accepted, {:.1?}", block.spec.id, started.elapsed());
    }
    Outcome::Passed
}

fn on_the_graphics_card_the_model_agrees_with_the_published_definition() -> Outcome {
    for shape in shapes() {
        let (published, mut map) = random_weights(&shape, 5);
        let mut session = match gpu_session(&setup(&shape)) {
            Ok(session) => session,
            Err(skipped) => return skipped,
        };
        session
            .load_weights(&mut map, &shape.weight_plan())
            .unwrap();
        let rows = task_rows(7);
        let computed = scores(session.as_mut(), &rows[..1]);
        let ids: Vec<usize> = rows[0].iter().map(|id| *id as usize).collect();
        let expected = llama_reference::logits(&published, &shape, &ids);
        let expected: Vec<f64> = expected.into_iter().flatten().collect();
        let largest = largest_difference(&computed, &expected);
        println!("largest difference on the graphics card: {largest:e}");
        assert!(largest < 1e-3, "{largest}");
        // A later change leaves the earlier positions as they were, on the card as well.
        let mut edited = rows[..1].to_vec();
        edited[0][9] = (edited[0][9] + 7) % VOCAB as i64;
        let after = scores(session.as_mut(), &edited);
        let earlier = 9 * VOCAB;
        assert_eq!(bits(&computed[..earlier]), bits(&after[..earlier]));
        assert_ne!(bits(&computed[earlier..]), bits(&after[earlier..]));
    }
    Outcome::Passed
}

/// The weights of a router of `experts` experts keeping `top_k`, for `x` `[rows, width]`
/// and its matrix `[width, experts]`, computed by `ops`.
fn router_weights(
    ops: &mut dyn Ops,
    (experts, top_k): (usize, usize),
    x: &[f32],
    width: usize,
    matrix: &[f32],
) -> Vec<f32> {
    let params = common::values(&[
        ("experts", easylabs_ir::ParamValue::Int(experts as i64)),
        ("top_k", easylabs_ir::ParamValue::Int(top_k as i64)),
    ]);
    let registry = standard_registry().unwrap();
    let mut router = registry
        .get(&"std.moe_router".into())
        .unwrap()
        .build_layer(&params)
        .unwrap();
    let input = ops.tensor_f32(&[x.len() / width, width], x).unwrap();
    let weight = ops.tensor_f32(&[width, experts], matrix).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", input),
        params: &Tensors::one("weight", weight),
        training: false,
    };
    let output = router.forward(ops, &call).unwrap().get("out").unwrap();
    ops.read(output).unwrap()
}

/// Which weights are above zero: the kept experts.
fn kept(weights: &[f32]) -> Vec<bool> {
    weights.iter().map(|weight| *weight > 0.0).collect()
}

fn the_router_keeps_the_same_experts_on_the_graphics_card() -> Outcome {
    let engine = BurnEngine::new();
    let mut card = match engine.ops(DeviceChoice::Gpu, 0) {
        Ok(ops) => ops,
        Err(error) => return Outcome::Skipped(error.to_string()),
    };
    let mut cpu = engine.ops(DeviceChoice::Cpu, 0).unwrap();
    // Exact ties: one feature of 1, so the scores are the row of the matrix itself.
    let rows: [&[f32]; 4] = [
        &[0.5, 0.5, 0.5, 0.5],
        &[0.1, 0.7, 0.7, 0.7],
        &[0.7, 0.1, 0.7, 0.7],
        &[-0.0, 0.0, -1.0, -0.0],
    ];
    for row in rows {
        for top_k in 1..=4 {
            let on_card = router_weights(card.as_mut(), (4, top_k), &[1.0], 1, row);
            let on_cpu = router_weights(cpu.as_mut(), (4, top_k), &[1.0], 1, row);
            assert_eq!(kept(&on_card), kept(&on_cpu), "{row:?} top_k {top_k}");
            for (one, other) in on_card.iter().zip(&on_cpu) {
                assert!(
                    (one - other).abs() <= 1e-6,
                    "{row:?} top_k {top_k}: {on_card:?}"
                );
            }
        }
    }
    // Ties from a product: the columns 1 and 3 of the matrix equal the columns 0 and 2.
    let mut generator = Generator::for_name(5, "router");
    let x: Vec<f32> = (0..64 * 4).map(|_| generator.uniform(-1.0, 1.0)).collect();
    let half: Vec<f32> = (0..4 * 2).map(|_| generator.uniform(-1.0, 1.0)).collect();
    let matrix: Vec<f32> = half
        .chunks(2)
        .flat_map(|pair| [pair[0], pair[0], pair[1], pair[1]])
        .collect();
    for top_k in 1..=4 {
        let on_card = router_weights(card.as_mut(), (4, top_k), &x, 4, &matrix);
        let on_cpu = router_weights(cpu.as_mut(), (4, top_k), &x, 4, &matrix);
        assert_eq!(kept(&on_card), kept(&on_cpu), "planted ties, top_k {top_k}");
        let on_cpu: Vec<f64> = on_cpu.iter().map(|value| f64::from(*value)).collect();
        let largest = largest_difference(&on_card, &on_cpu);
        assert!(largest <= 1e-5, "planted ties, top_k {top_k}: {largest}");
    }
    Outcome::Passed
}

fn a_mixture_of_experts_trains_on_the_graphics_card() -> Outcome {
    let examples = moe_task::examples(1, "train", 600);
    let batch = |step: usize| {
        let chosen: Vec<moe_task::Example> = (0..60)
            .map(|place| examples[(step * 60 + place) % examples.len()].clone())
            .collect();
        moe_task::batch(&chosen)
    };
    for (top_k, renormalize) in [(3, true), (2, true), (1, false)] {
        let setup = moe_task::setup(moe_task::mixture(3, top_k, renormalize), 1, 200, 0.05);
        let mut on_card = match gpu_session(&setup) {
            Ok(session) => session,
            Err(skipped) => return skipped,
        };
        let mut on_cpu = setup.cpu();
        let mut losses = Vec::new();
        for step in 0..200 {
            let report = on_card.train_step(&batch(step)).unwrap();
            if step < 3 {
                let expected = on_cpu.train_step(&batch(step)).unwrap();
                assert!(
                    (report.loss - expected.loss).abs() < 1e-3,
                    "top_k {top_k} step {step}: {} on the card, {} on the processor",
                    report.loss,
                    expected.loss
                );
            }
            losses.push(report.loss);
        }
        let held_back = moe_task::examples(1, "held-back", 600);
        let loss = on_card
            .eval(&moe_task::batch(&held_back))
            .unwrap()
            .loss
            .unwrap();
        println!("mixture top_k {top_k} on the graphics card: held-back loss {loss}");
        // Below the loss of the constant answer, ln 2, by far.
        assert!(
            loss < 0.3,
            "top_k {top_k}: {} -> held back {loss}",
            losses[0]
        );
    }
    Outcome::Passed
}

/// A low-rank adapter on the graphics card: the model starts with exactly its scores, only
/// the adapter trains, the merged model gives exactly the scores of the adapted one, and the
/// adapter file moves to the processor, where it gives the same scores up to rounding.
fn an_adapter_on_the_graphics_card_starts_exactly_trains_alone_and_merges_exactly() -> Outcome {
    let scratch = common::Scratch::new("gpu-lora");
    let adapter = spec(4, 8.0, &["l*_attn/query", "l*_mlp/down", "embed/weight"]);
    for (index, shape) in shapes().into_iter().enumerate() {
        let setup = setup(&shape).with_adamw();
        let mut session = match gpu_session(&setup) {
            Ok(session) => session,
            Err(skipped) => return skipped,
        };
        let (_, mut weights) = random_weights(&shape, 3);
        session
            .load_weights(&mut weights, &shape.weight_plan())
            .unwrap();
        let rows = task_rows(11);
        let before = scores(session.as_mut(), &rows);
        let model = parameters_of(session.as_ref());
        session.adapt(&adapter).unwrap();
        assert_eq!(bits(&scores(session.as_mut(), &rows)), bits(&before));

        train(session.as_mut(), &mut Task::new(6), 5);
        let after = parameters_of(session.as_ref());
        assert_eq!(model_part(&after).len(), model.len());
        for (name, (_, values)) in &model {
            assert_eq!(bits(&after[name].1), bits(values), "{name}");
        }
        let adapted = scores(session.as_mut(), &rows);
        assert_ne!(bits(&adapted), bits(&before));

        let mut merged = session.merged_weights().unwrap();
        let mut plain = match gpu_session(&setup) {
            Ok(session) => session,
            Err(skipped) => return skipped,
        };
        plain
            .load_weights(&mut merged, &same_names(model.keys()))
            .unwrap();
        assert_eq!(bits(&scores(plain.as_mut(), &rows)), bits(&adapted));

        let path = scratch.file(&format!("adapter-{index}"));
        session.save_adapter(&path).unwrap();
        let mut on_cpu = setup.cpu();
        let (_, mut weights) = random_weights(&shape, 3);
        on_cpu
            .load_weights(&mut weights, &shape.weight_plan())
            .unwrap();
        on_cpu.load_adapter(checked(&path), &adapter).unwrap();
        let largest = scores(on_cpu.as_mut(), &rows)
            .iter()
            .zip(&adapted)
            .map(|(cpu, gpu)| (cpu - gpu).abs())
            .fold(0.0_f32, f32::max);
        eprintln!(
            "adapter moved from the graphics card to the processor: largest difference {largest:e}"
        );
        assert!(largest < 1e-3, "{largest}");
    }
    Outcome::Passed
}
