//! The memory estimate and the fit check against examples worked out by hand. Every
//! expected number below is derived in the comment above it from the formula in
//! `src/estimate.rs`.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{
    Backend, Capacity, DType, DeviceRef, DevicesError, EstimateNature, FitHint, FitOutcome,
    FitPolicy, Memory, MissingInput, Mode, ModelShape, Optimizer, Rules, RunPlan, SystemMemory,
    assess, check_fit, estimate,
};

/// Example 1: 1,000,000 parameters, f32, Adam, batch 8, context 16, 2 layers, hidden 64,
/// 4 heads.
fn example_one() -> RunPlan {
    RunPlan {
        parameters: 1_000_000,
        dtype: DType::F32,
        batch: 8,
        context: 16,
        mode: Mode::Training {
            optimizer: Optimizer::Adam,
        },
        shape: Some(ModelShape {
            layers: 2,
            hidden: 64,
            heads: 4,
        }),
    }
}

#[test]
fn training_example_by_hand() {
    // W = 1,000,000 · 4 = 4,000,000; G = 4,000,000; O = 1,000,000 · 4 · 2 = 8,000,000.
    // A₋ = L·B·T·10h·b = 2·8·16·640·4 = 655,360.
    // A₊ = L·B·T·(34h + 5aT)·b/2 = 256 · (2176 + 320) · 4 / 2 = 1,277,952.
    // low = 16,000,000 + 655,360 = 16,655,360.
    // high = (16,000,000 + 1,277,952) · 1.25 = 21,597,440.
    let result = estimate(&example_one()).unwrap();
    assert_eq!(result.nature, EstimateNature::RoughEstimate);
    assert_eq!(result.formula_version, 1);
    assert_eq!(result.parts.weights, 4_000_000);
    assert_eq!(result.parts.gradients, 4_000_000);
    assert_eq!(result.parts.optimizer_state, 8_000_000);
    assert_eq!(result.parts.activations_low, Some(655_360));
    assert_eq!(result.parts.activations_high, Some(1_277_952));
    assert_eq!(result.low_bytes, 16_655_360);
    assert_eq!(result.high_bytes, Some(21_597_440));
    assert_eq!(result.missing, None);
}

#[test]
fn inference_example_by_hand() {
    // 135,000,000 parameters, f16, batch 1, context 2048, 30 layers, hidden 576, 9 heads.
    // W = 270,000,000; no gradients, no optimizer state.
    // cache = 2·30·1·2048·576·2 = 141,557,760.
    // A₋ = cache + 2048·4·576·2 = 141,557,760 + 9,437,184 = 150,994,944.
    // A₊ = cache + 2048·(8·576 + 9·2048)·2 = 141,557,760 + 94,371,840 = 235,929,600.
    // low = 420,994,944; high = 505,929,600 · 1.25 = 632,412,000.
    let plan = RunPlan {
        parameters: 135_000_000,
        dtype: DType::F16,
        batch: 1,
        context: 2048,
        mode: Mode::Inference,
        shape: Some(ModelShape {
            layers: 30,
            hidden: 576,
            heads: 9,
        }),
    };
    let result = estimate(&plan).unwrap();
    assert_eq!(result.parts.gradients, 0);
    assert_eq!(result.parts.optimizer_state, 0);
    assert_eq!(result.parts.activations_low, Some(150_994_944));
    assert_eq!(result.parts.activations_high, Some(235_929_600));
    assert_eq!(result.low_bytes, 420_994_944);
    assert_eq!(result.high_bytes, Some(632_412_000));
}

#[test]
fn optimizer_and_precision_change_the_fixed_part_by_hand() {
    // SGD: O = 0. bf16: W = G = 2,000,000.
    let mut plan = example_one();
    plan.mode = Mode::Training {
        optimizer: Optimizer::Sgd,
    };
    plan.dtype = DType::Bf16;
    plan.shape = None;
    let result = estimate(&plan).unwrap();
    assert_eq!(result.parts.optimizer_state, 0);
    assert_eq!(result.low_bytes, 4_000_000);
    // Momentum keeps one f32 value per parameter whatever the data type.
    plan.mode = Mode::Training {
        optimizer: Optimizer::SgdMomentum,
    };
    assert_eq!(estimate(&plan).unwrap().parts.optimizer_state, 4_000_000);
}

#[test]
fn without_the_model_shape_there_is_only_a_lower_bound() {
    let mut plan = example_one();
    plan.shape = None;
    let result = estimate(&plan).unwrap();
    assert_eq!(result.low_bytes, 16_000_000);
    assert_eq!(result.high_bytes, None);
    assert_eq!(result.parts.activations_low, None);
    assert_eq!(result.missing, Some(MissingInput::ModelShape));
}

#[test]
fn zero_inputs_and_overflow_are_refused() {
    let mut plan = example_one();
    plan.batch = 0;
    assert_eq!(
        estimate(&plan).unwrap_err(),
        DevicesError::InvalidInput {
            field: "batch",
            reason: "must be greater than zero"
        }
    );
    let mut plan = example_one();
    plan.shape = Some(ModelShape {
        layers: 2,
        hidden: 0,
        heads: 4,
    });
    assert_eq!(estimate(&plan).unwrap_err().code(), "EL-DEVICES-006");
    let huge = RunPlan {
        parameters: u64::MAX,
        dtype: DType::F32,
        batch: u32::MAX,
        context: u32::MAX,
        mode: Mode::Training {
            optimizer: Optimizer::Adam,
        },
        shape: Some(ModelShape {
            layers: u32::MAX,
            hidden: u32::MAX,
            heads: u32::MAX,
        }),
    };
    assert_eq!(estimate(&huge).unwrap_err(), DevicesError::EstimateOverflow);
}

/// An inventory with one discrete card of `card` bytes and a processor with `free` bytes.
fn card_and_processor(card: u64, free: u64) -> easylabs_devices::Inventory {
    let mut inventory = inventory_with_memory(
        Some(Os::Windows),
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: free },
            available: Memory::ReportedBySystem { bytes: free },
        },
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    inventory.graphics[0].memory = Memory::ReportedByDriver { bytes: card };
    inventory
}

const POLICY: FitPolicy = FitPolicy {
    comfortable_percent: 80,
};

fn gpu0() -> DeviceRef {
    DeviceRef::Graphics {
        id: "gpu0".to_owned(),
    }
}

#[test]
fn fits_tight_and_does_not_fit_by_hand() {
    // Example 1: low 16,655,360, high 21,597,440. At 80 %:
    // 30,000,000 · 0.8 = 24,000,000 ≥ high → fits.
    // 20,000,000: low ≤ 20,000,000 but high > 16,000,000 → tight.
    // 16,000,000: low > 16,000,000 → does not fit.
    for (card, outcome) in [
        (30_000_000, FitOutcome::Fits),
        (20_000_000, FitOutcome::Tight),
        (16_000_000, FitOutcome::DoesNotFit),
    ] {
        let inventory = card_and_processor(card, 10_000_000);
        let assessment = assess(&inventory, &Rules::engine_defaults());
        let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
        assert_eq!(report.outcome, outcome, "card of {card} bytes");
        assert_eq!(
            report.capacity,
            Capacity::DeviceMemory {
                memory: Memory::ReportedByDriver { bytes: card }
            }
        );
    }
}

#[test]
fn hints_for_precision_and_optimizer_by_hand() {
    // Card 20,000,000 at 80 %: budget 16,000,000. The fixed part alone is 16,000,000, so a
    // smaller batch or context cannot help.
    // f16 (the card offers 16-bit shaders): fixed 2M + 2M + 8M = 12,000,000; A₊ = 638,976;
    //   high = 12,638,976 · 1.25 = 15,798,720 ≤ 16,000,000 → hint.
    // Momentum: fixed 12,000,000; A₊ = 1,277,952; high = 16,597,440 > budget → no.
    // SGD: fixed 8,000,000; high = 9,277,952 · 1.25 = 11,597,440 → hint.
    // Processor with 10,000,000 bytes free: low 16,655,360 > 10,000,000 → no hint.
    let inventory = card_and_processor(20_000_000, 10_000_000);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::Tight);
    assert_eq!(
        report.hints,
        vec![
            FitHint::LowerPrecision { dtype: DType::F16 },
            FitHint::LighterOptimizer {
                optimizer: Optimizer::Sgd
            },
        ]
    );
}

#[test]
fn hints_for_batch_and_context_by_hand() {
    // 1,000 parameters, f32, SGD, batch 64, context 128, 4 layers, hidden 256, 8 heads.
    // fixed = 4,000 + 4,000 = 8,000.
    // A₊ per token and layer = (34·256 + 5·8·128)·4/2 = 27,648; L·B·T = 32,768
    //   → A₊ = 905,969,664; high = 1,132,472,080; low = 8,000 + 32,768·10,240 = 335,552,320.
    // Card 1,000,000,000 at 80 %: budget 800,000,000 → tight.
    // Batch b: (8,000 + 14,155,776·b)·1.25 ≤ 800,000,000 → b ≤ 45.2 → 45.
    // Context T: 8,000 + 512·T·(8,704 + 40T) ≤ 640,000,000 → T = 98 (99 gives 1,253,736
    //   > 1,249,984.375).
    // f16 (the card offers 16-bit shaders): high = (4,000 + 452,984,832)·1.25 = 566,236,040
    //   → hint.
    let plan = RunPlan {
        parameters: 1_000,
        dtype: DType::F32,
        batch: 64,
        context: 128,
        mode: Mode::Training {
            optimizer: Optimizer::Sgd,
        },
        shape: Some(ModelShape {
            layers: 4,
            hidden: 256,
            heads: 8,
        }),
    };
    let result = estimate(&plan).unwrap();
    assert_eq!(result.low_bytes, 335_552_320);
    assert_eq!(result.high_bytes, Some(1_132_472_080));

    let inventory = card_and_processor(1_000_000_000, 1_000_000);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &plan, &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::Tight);
    assert_eq!(
        report.hints,
        vec![
            FitHint::SmallerBatch { batch: 45 },
            FitHint::ShorterContext { context: 98 },
            FitHint::LowerPrecision { dtype: DType::F16 },
        ]
    );
}

#[test]
fn another_usable_device_is_named_when_the_run_fits_there() {
    // Example 1 on a card of 16,000,000 bytes does not fit; the processor has 64 GiB free.
    let inventory = card_and_processor(16_000_000, 64 * GIB);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
    assert!(report.hints.contains(&FitHint::OtherDevice {
        device: DeviceRef::Processor
    }));
}

#[test]
fn nothing_helps_and_that_is_said() {
    let inventory = card_and_processor(1_000, 1_000);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
    assert_eq!(report.hints, vec![FitHint::NoSingleChangeSuffices]);
}

#[test]
fn a_card_without_memory_information_gives_unknown_not_a_guess() {
    let inventory = inventory(Some(Os::Windows), vec![amd(Backend::Vulkan)], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.capacity, Capacity::Unknown);
    assert_eq!(report.outcome, FitOutcome::Unknown);
    assert_eq!(report.hints, vec![FitHint::DeviceMemoryUnknown]);
}

#[test]
fn built_in_graphics_is_bounded_by_main_memory() {
    // 32 GiB main memory. Example 1 is far below: unknown. A run whose lower bound alone
    // exceeds 32 GiB cannot fit built-in graphics.
    let inventory = inventory(
        Some(Os::Windows),
        vec![intel_integrated(Backend::Vulkan)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let small = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(
        small.capacity,
        Capacity::AtMostMainMemory {
            memory: Memory::ReportedBySystem { bytes: 32 * GIB }
        }
    );
    assert_eq!(small.outcome, FitOutcome::Unknown);

    let mut large = example_one();
    large.parameters = 4 * GIB; // f32 weights alone: 16 GiB, with gradients and Adam 64 GiB.
    let report = check_fit(&inventory, &assessment, &large, &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
}

#[test]
fn the_processor_is_held_against_free_main_memory() {
    let inventory = inventory(Some(Os::Windows), vec![], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(
        &inventory,
        &assessment,
        &example_one(),
        &DeviceRef::Processor,
        POLICY,
    )
    .unwrap();
    assert_eq!(
        report.capacity,
        Capacity::AvailableMainMemory {
            memory: Memory::ReportedBySystem { bytes: 24 * GIB }
        }
    );
    assert_eq!(report.outcome, FitOutcome::Fits);
}

#[test]
fn a_missing_shape_asks_for_it() {
    let inventory = card_and_processor(30_000_000, 10_000_000);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let mut plan = example_one();
    plan.shape = None;
    let report = check_fit(&inventory, &assessment, &plan, &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::Unknown);
    assert_eq!(report.hints, vec![FitHint::GiveModelShape]);
}

#[test]
fn bad_policy_and_unknown_device_are_refused() {
    let inventory = card_and_processor(30_000_000, 10_000_000);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let policy = FitPolicy {
        comfortable_percent: 0,
    };
    let error = check_fit(&inventory, &assessment, &example_one(), &gpu0(), policy).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-006");
    let missing = DeviceRef::Graphics {
        id: "gpu9".to_owned(),
    };
    let error = check_fit(&inventory, &assessment, &example_one(), &missing, POLICY).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-004");
}

#[test]
fn the_processor_does_not_fit_on_the_total_alone_when_the_free_memory_is_unknown() {
    // 32 GiB in total, free memory not reported. Example 1 needs about 21 MB, but whether
    // that much is free cannot be said.
    let inventory = inventory_with_memory(
        Some(Os::Windows),
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: 32 * GIB },
            available: Memory::Unknown,
        },
        vec![],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let processor = DeviceRef::Processor;
    let small = check_fit(&inventory, &assessment, &example_one(), &processor, POLICY).unwrap();
    assert_eq!(
        small.capacity,
        Capacity::AtMostMainMemory {
            memory: Memory::ReportedBySystem { bytes: 32 * GIB }
        }
    );
    assert_eq!(small.outcome, FitOutcome::Unknown);
    assert_eq!(small.hints, vec![FitHint::DeviceMemoryUnknown]);

    // A run whose lower bound alone exceeds the total cannot fit in any case.
    let mut large = example_one();
    large.parameters = 4 * GIB; // f32 with gradients and Adam: 64 GiB at the least.
    let report = check_fit(&inventory, &assessment, &large, &processor, POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
    // Nothing was tried that could be changed, so nothing is said about it.
    assert_eq!(report.hints, vec![FitHint::DeviceMemoryUnknown]);
}

/// An inventory of Windows with one NVIDIA card of 24 GiB that is reached only through
/// Direct3D 12, which the rules block, and 32 GiB of main memory with 24 GiB free.
fn blocked_card() -> easylabs_devices::Inventory {
    let mut inventory = inventory(Some(Os::Windows), vec![nvidia(Backend::Dx12, None)], vec![]);
    inventory.graphics[0].memory = Memory::ReportedByDriver { bytes: 24 * GIB };
    inventory
}

#[test]
fn a_device_the_rules_judge_unusable_never_fits() {
    let inventory = blocked_card();
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(
        assessment.verdict(&gpu0()).unwrap().usability,
        easylabs_devices::Usability::No
    );
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::Unknown);
    assert!(report.hints.contains(&FitHint::DeviceNotUsable));
    // The processor is usable and has room: it is named.
    assert!(report.hints.contains(&FitHint::OtherDevice {
        device: DeviceRef::Processor
    }));
    assert_eq!(FitHint::DeviceNotUsable.code(), "EL-DEVICES-409");
}

#[test]
fn without_the_model_shape_no_change_was_tried_and_none_is_ruled_out() {
    // 2 GiB parameters, f32, Adam, no shape: the lower bound is 2 GiB · 16 = 32 GiB, more
    // than the 24 GiB card. Without the shape no change can be judged, so the check must
    // not say that no single change suffices.
    let mut inventory = card_and_processor(24 * GIB, GIB);
    inventory.graphics[0].memory = Memory::ReportedByDriver { bytes: 24 * GIB };
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let plan = RunPlan {
        parameters: 2 * GIB,
        dtype: DType::F32,
        batch: 4,
        context: 128,
        mode: Mode::Training {
            optimizer: Optimizer::Adam,
        },
        shape: None,
    };
    let report = check_fit(&inventory, &assessment, &plan, &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
    assert_eq!(report.hints, vec![FitHint::GiveModelShape]);

    // Built-in graphics bounded by main memory: also nothing was tried.
    let built_in = inventory_with_memory(
        Some(Os::Windows),
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: 16 * GIB },
            available: Memory::ReportedBySystem { bytes: GIB },
        },
        vec![intel_integrated(Backend::Vulkan)],
        vec![],
    );
    let assessment = assess(&built_in, &Rules::engine_defaults());
    let mut large = example_one();
    large.parameters = 4 * GIB;
    let report = check_fit(&built_in, &assessment, &large, &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::DoesNotFit);
    assert_eq!(report.hints, vec![FitHint::DeviceMemoryUnknown]);
}

#[test]
fn an_assessment_without_the_device_is_refused() {
    let inventory = card_and_processor(30_000_000, 10_000_000);
    let empty = inventory_with_memory(Some(Os::Windows), SystemMemory::default(), vec![], vec![]);
    let assessment = assess(&empty, &Rules::engine_defaults());
    let error = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-004");
}

#[test]
fn a_card_without_16_bit_shaders_gets_no_hint_for_16_bits() {
    // As in `hints_for_precision_and_optimizer_by_hand`, but the card offers no 16-bit
    // shaders: only the lighter optimizer remains.
    let mut inventory = card_and_processor(20_000_000, 10_000_000);
    for route in &mut inventory.graphics[0].routes {
        route.capabilities.shader_f16 = false;
    }
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert_eq!(report.outcome, FitOutcome::Tight);
    assert_eq!(
        report.hints,
        vec![FitHint::LighterOptimizer {
            optimizer: Optimizer::Sgd
        }]
    );
}

#[test]
fn the_processor_gets_no_hint_for_16_bits_because_none_is_reported() {
    // Example 1 against 20,000,000 bytes free: budget 16,000,000 → tight. 16 bits would
    // fit (15,798,720), but nothing reports that the processor path computes in 16 bits.
    let inventory = inventory_with_memory(
        Some(Os::Windows),
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: 32 * GIB },
            available: Memory::ReportedBySystem { bytes: 20_000_000 },
        },
        vec![],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(
        &inventory,
        &assessment,
        &example_one(),
        &DeviceRef::Processor,
        POLICY,
    )
    .unwrap();
    assert_eq!(report.outcome, FitOutcome::Tight);
    assert_eq!(
        report.hints,
        vec![FitHint::LighterOptimizer {
            optimizer: Optimizer::Sgd
        }]
    );
}

#[test]
fn only_a_fully_usable_device_is_named_as_another_device() {
    // Linux: an AMD card reached only through OpenGL, which the rules allow as a limited
    // fallback, with 64 GiB. The run is tight on the processor (24 GiB free) and would fit
    // the card, but a limited route is not offered as the way out.
    let mut inventory = inventory(Some(Os::Linux), vec![amd(Backend::Gl)], vec![]);
    inventory.graphics[0].memory = Memory::ReportedByDriver { bytes: 64 * GIB };
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(
        assessment.verdict(&gpu0()).unwrap().usability,
        easylabs_devices::Usability::Limited
    );
    let mut plan = example_one();
    plan.parameters = GIB; // f32 with gradients and Adam: 16 GiB fixed.
    let report = check_fit(
        &inventory,
        &assessment,
        &plan,
        &DeviceRef::Processor,
        POLICY,
    )
    .unwrap();
    assert_eq!(report.outcome, FitOutcome::Tight);
    assert!(
        !report
            .hints
            .contains(&FitHint::OtherDevice { device: gpu0() })
    );
}

#[test]
fn a_device_usable_only_with_a_restriction_says_so_with_every_outcome() {
    // An AMD card reached only through OpenGL (a limited fallback on Linux) and a software
    // renderer (for tests only), both with known memory.
    let mut card = inventory(Some(Os::Linux), vec![amd(Backend::Gl)], vec![]);
    card.graphics[0].memory = Memory::ReportedByDriver { bytes: 64 * GIB };
    let mut renderer = inventory(Some(Os::Linux), vec![llvmpipe()], vec![]);
    renderer.graphics[0].memory = Memory::ReportedByDriver { bytes: 8 * GIB };
    for inventory in [card, renderer] {
        let assessment = assess(&inventory, &Rules::engine_defaults());
        assert_eq!(
            assessment.verdict(&gpu0()).unwrap().usability,
            easylabs_devices::Usability::Limited
        );
        let mut outcomes = Vec::new();
        for parameters in [1_000, GIB / 2, GIB, 64 * GIB] {
            let mut plan = example_one();
            plan.parameters = parameters;
            let report = check_fit(&inventory, &assessment, &plan, &gpu0(), POLICY).unwrap();
            assert!(
                report.hints.contains(&FitHint::DeviceLimited),
                "{:?}: {report:?}",
                report.outcome
            );
            outcomes.push(report.outcome);
        }
        assert!(outcomes.contains(&FitOutcome::Fits), "{outcomes:?}");
    }
    // A fully usable device has no such hint.
    let mut usable = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    usable.graphics[0].memory = Memory::ReportedByDriver { bytes: 24 * GIB };
    let assessment = assess(&usable, &Rules::engine_defaults());
    let report = check_fit(&usable, &assessment, &example_one(), &gpu0(), POLICY).unwrap();
    assert!(!report.hints.contains(&FitHint::DeviceLimited));
    assert_eq!(FitHint::DeviceLimited.code(), "EL-DEVICES-410");
}
