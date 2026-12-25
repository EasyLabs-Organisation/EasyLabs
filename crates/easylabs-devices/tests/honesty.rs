//! What the operating system lists next to what the graphics interfaces reach: a device that
//! EasyLabs cannot compute on is reported as found and not usable, never counted as a way
//! to run a model, and its memory never counts as free memory. Unknown memory is never
//! enough. No test needs a graphics card or an NPU; the sightings are written by hand.

mod common;

use common::*;
use easylabs_components::{GpuVendor, Os};
use easylabs_devices::{
    AdapterSighting, Assessment, Backend, Capacity, DType, DeviceRef, DeviceStatus, Discovery,
    FitHint, FitOutcome, FitPolicy, GraphicsKind, Inventory, ListedAdapter, Memory, Mode,
    ModelShape, Optimizer, Reason, Rules, RunPlan, Usability, assess, check_fit, hardware_profile,
};

const POLICY: FitPolicy = FitPolicy {
    comfortable_percent: 80,
};

/// A small run whose estimate is far below a gigabyte.
fn small_run() -> RunPlan {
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

/// A run far larger than any memory of the tests.
fn huge_run() -> RunPlan {
    RunPlan {
        parameters: 400_000_000_000,
        ..small_run()
    }
}

fn gpu(id: &str) -> DeviceRef {
    DeviceRef::Graphics { id: id.to_owned() }
}

fn rtx(backend: Backend, bus: Option<&str>) -> AdapterSighting {
    nvidia(backend, bus)
}

fn rtx_listed(bus: Option<&str>, memory: Memory) -> ListedAdapter {
    listing(
        "NVIDIA GeForce RTX 4070",
        NVIDIA,
        0x2786,
        bus,
        memory,
        DeviceStatus::Working,
    )
}

fn twelve_gib() -> Memory {
    Memory::ReportedByDriver { bytes: 12 * GIB }
}

/// Every device of `inventory`, the processor included.
fn devices(inventory: &Inventory) -> Vec<DeviceRef> {
    let mut all = vec![DeviceRef::Processor];
    all.extend(inventory.graphics.iter().map(|device| gpu(&device.id)));
    all.extend(
        inventory
            .accelerators
            .iter()
            .map(|device| DeviceRef::Accelerator {
                id: device.id.clone(),
            }),
    );
    all
}

/// The rules every inventory and assessment must keep, for both runs on every device.
fn check_honesty(inventory: &Inventory, assessment: &Assessment) {
    let usability = |device: &DeviceRef| assessment.verdict(device).unwrap().usability;
    assert_eq!(
        usability(&assessment.recommendation.device),
        Usability::Yes,
        "{inventory:#?}"
    );
    for device in &inventory.graphics {
        // A device that no graphics interface reached cannot be computed on and says why.
        if device.routes.is_empty() {
            let verdict = assessment.verdict(&gpu(&device.id)).unwrap();
            assert_eq!(verdict.usability, Usability::No, "{device:#?}");
            assert!(
                verdict
                    .reasons
                    .iter()
                    .any(|reason| reason.code() == "EL-DEVICES-212"),
                "{verdict:#?}"
            );
            assert_eq!(device.memory, Memory::Unknown, "{device:#?}");
        }
        // Built-in graphics never has memory of its own from the system listing.
        if device.kind != GraphicsKind::Discrete && device.listed_by_system.is_some() {
            assert_eq!(device.memory, Memory::Unknown, "{device:#?}");
        }
    }
    for device in &inventory.accelerators {
        let device = DeviceRef::Accelerator {
            id: device.id.clone(),
        };
        let verdict = assessment.verdict(&device).unwrap();
        assert_eq!(verdict.usability, Usability::No);
        assert!(verdict.reasons.contains(&Reason::NoComputePath));
    }
    for device in devices(inventory) {
        for plan in [small_run(), huge_run()] {
            let report = check_fit(inventory, assessment, &plan, &device, POLICY).unwrap();
            let verdict = usability(&device);
            if matches!(report.outcome, FitOutcome::Fits | FitOutcome::Tight) {
                assert_ne!(verdict, Usability::No, "{report:#?}");
                assert!(report.capacity.known_bytes().is_some(), "{report:#?}");
            }
            if report.capacity.known_bytes().is_none() {
                assert!(report.hints.contains(&FitHint::DeviceMemoryUnknown));
                assert!(!matches!(
                    report.outcome,
                    FitOutcome::Fits | FitOutcome::Tight
                ));
            }
            if verdict == Usability::No {
                assert!(report.hints.contains(&FitHint::DeviceNotUsable));
            }
            for hint in &report.hints {
                if let FitHint::OtherDevice { device: other } = hint {
                    assert_eq!(usability(other), Usability::Yes, "{report:#?}");
                }
            }
        }
    }
}

#[test]
fn a_card_seen_through_vulkan_and_listed_by_the_system_is_one_device_with_its_memory() {
    // Windows lists the bus without the domain; Linux lists it with the domain.
    for listed_bus in ["01:00.0", "0000:01:00.0"] {
        let inventory = inventory_with_listings(
            Some(Os::Windows),
            vec![
                rtx(Backend::Vulkan, Some("0000:01:00.0")),
                rtx(Backend::Dx12, None),
            ],
            vec![rtx_listed(Some(listed_bus), twelve_gib())],
            vec![],
        );
        assert_eq!(inventory.graphics.len(), 1, "{inventory:#?}");
        let card = &inventory.graphics[0];
        assert_eq!(card.memory, twelve_gib());
        assert!(card.may_be_same_as.is_empty());
        let listed = card.listed_by_system.as_ref().unwrap();
        assert_eq!(listed.status, DeviceStatus::Working);
        assert_eq!(listed.found_by, Discovery::WindowsDisplayClass);
        let assessment = assess(&inventory, &Rules::engine_defaults());
        assert_eq!(assessment.recommendation.device, gpu("gpu0"));
        let report =
            check_fit(&inventory, &assessment, &small_run(), &gpu("gpu0"), POLICY).unwrap();
        assert_eq!(report.outcome, FitOutcome::Fits);
        assert_eq!(
            report.capacity,
            Capacity::DeviceMemory {
                memory: twelve_gib()
            }
        );
        check_honesty(&inventory, &assessment);
    }
}

#[test]
fn built_in_graphics_never_takes_the_memory_the_system_lists_as_its_own() {
    // Drivers of built-in graphics report a share of the main memory as "dedicated", often
    // more than is free.
    let shared = Memory::ReportedByDriver { bytes: 55 * GIB };
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        vec![sighting(
            Backend::Vulkan,
            "Intel(R) Arc(TM) 140T GPU",
            INTEL,
            0x7D51,
            GraphicsKind::Integrated,
            Some("0000:00:02.0"),
        )],
        vec![listing(
            "Intel(R) Arc(TM) 140T GPU",
            INTEL,
            0x7D51,
            Some("00:02.0"),
            shared,
            DeviceStatus::Working,
        )],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 1);
    let device = &inventory.graphics[0];
    assert_eq!(device.memory, Memory::Unknown);
    assert_eq!(
        device.listed_by_system.as_ref().unwrap().dedicated_memory,
        shared
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let report = check_fit(&inventory, &assessment, &small_run(), &gpu("gpu0"), POLICY).unwrap();
    assert_eq!(
        report.capacity,
        Capacity::AtMostMainMemory {
            memory: Memory::ReportedBySystem { bytes: 32 * GIB }
        }
    );
    assert_eq!(report.outcome, FitOutcome::Unknown);
    check_honesty(&inventory, &assessment);
}

#[test]
fn a_card_only_the_system_lists_is_found_and_not_usable() {
    // An NVIDIA card without its own driver: Windows shows it with a generic name, and no
    // graphics interface reaches it.
    for (status, memory) in [
        (DeviceStatus::Working, twelve_gib()),
        (DeviceStatus::Working, Memory::Unknown),
        (DeviceStatus::Problem { code: 43 }, twelve_gib()),
        (DeviceStatus::Unknown, Memory::Unknown),
    ] {
        let inventory = inventory_with_listings(
            Some(Os::Windows),
            vec![intel_integrated(Backend::Vulkan)],
            vec![listing(
                "Microsoft Basic Display Adapter",
                NVIDIA,
                0x2786,
                Some("01:00.0"),
                memory,
                status,
            )],
            vec![],
        );
        assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
        let card = &inventory.graphics[1];
        assert!(card.routes.is_empty());
        assert_eq!(card.kind, GraphicsKind::Other);
        assert_eq!(card.vendor, easylabs_devices::Vendor::Nvidia);
        assert_eq!(card.memory, Memory::Unknown);
        assert_eq!(
            card.listed_by_system.as_ref().unwrap().dedicated_memory,
            memory
        );
        let assessment = assess(&inventory, &Rules::engine_defaults());
        let verdict = assessment.verdict(&gpu("gpu1")).unwrap();
        assert_eq!(verdict.usability, Usability::No);
        assert_eq!(verdict.best_backend, None);
        let mut expected = vec![Reason::NotReachedByInterface];
        if let DeviceStatus::Problem { code } = status {
            expected.push(Reason::DeviceProblem { code });
        }
        assert_eq!(verdict.reasons, expected);
        assert_eq!(assessment.recommendation.device, gpu("gpu0"));
        for plan in [small_run(), huge_run()] {
            let report = check_fit(&inventory, &assessment, &plan, &gpu("gpu1"), POLICY).unwrap();
            assert_eq!(report.capacity, Capacity::Unknown);
            assert_eq!(report.outcome, FitOutcome::Unknown);
            assert!(report.hints.contains(&FitHint::DeviceNotUsable));
            assert!(report.hints.contains(&FitHint::DeviceMemoryUnknown));
        }
        // The maker counts for the components: a compute component brings its own way to
        // the card.
        assert!(
            hardware_profile(&inventory)
                .unwrap()
                .gpu_vendors
                .contains(&GpuVendor::Nvidia)
        );
        check_honesty(&inventory, &assessment);
    }
}

#[test]
fn every_combination_of_found_usable_and_memory_keeps_the_rules() {
    // Found through an interface, listed by the system, or both; an interface the rules
    // allow or one they block; memory listed or not; with or without an NPU.
    for through_interface in [false, true] {
        for listed in [false, true] {
            for usable in [false, true] {
                for memory in [twelve_gib(), Memory::Unknown] {
                    for with_npu in [false, true] {
                        let backend = if usable {
                            Backend::Vulkan
                        } else {
                            Backend::Dx12
                        };
                        let adapters = if through_interface {
                            vec![rtx(backend, Some("0000:01:00.0"))]
                        } else {
                            vec![]
                        };
                        let listings = if listed {
                            vec![rtx_listed(Some("01:00.0"), memory)]
                        } else {
                            vec![]
                        };
                        let accelerators = if with_npu {
                            vec![npu(DeviceStatus::Working)]
                        } else {
                            vec![]
                        };
                        let inventory = inventory_with_listings(
                            Some(Os::Windows),
                            adapters,
                            listings,
                            accelerators,
                        );
                        let found = usize::from(through_interface || listed);
                        assert_eq!(inventory.graphics.len(), found, "{inventory:#?}");
                        let assessment = assess(&inventory, &Rules::engine_defaults());
                        check_honesty(&inventory, &assessment);
                        if let Some(card) = inventory.graphics.first() {
                            let verdict = assessment.verdict(&gpu(&card.id)).unwrap();
                            let expected = if through_interface && usable {
                                Usability::Yes
                            } else {
                                Usability::No
                            };
                            assert_eq!(verdict.usability, expected, "{inventory:#?}");
                            let memory_counts =
                                through_interface && listed && memory != Memory::Unknown;
                            assert_eq!(
                                card.memory != Memory::Unknown,
                                memory_counts,
                                "{inventory:#?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn of_two_identical_cards_each_takes_only_the_memory_that_is_certainly_its_own() {
    let eight = Memory::ReportedByDriver { bytes: 8 * GIB };
    let sixteen = Memory::ReportedByDriver { bytes: 16 * GIB };
    let both = || {
        vec![
            rtx(Backend::Vulkan, Some("0000:01:00.0")),
            rtx(Backend::Vulkan, Some("0000:02:00.0")),
        ]
    };

    // With bus addresses each listing goes to its card, whatever the order.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        both(),
        vec![
            rtx_listed(Some("02:00.0"), sixteen),
            rtx_listed(Some("01:00.0"), eight),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
    assert_eq!(inventory.graphics[0].memory, eight);
    assert_eq!(inventory.graphics[1].memory, sixteen);

    // Without bus addresses and with different memory, nothing says which is which: the
    // listings stay devices of their own, marked, and the cards keep unknown memory.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        both(),
        vec![rtx_listed(None, sixteen), rtx_listed(None, eight)],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 4, "{inventory:#?}");
    for card in &inventory.graphics[..2] {
        assert_eq!(card.memory, Memory::Unknown);
        assert!(card.listed_by_system.is_none());
    }
    for listed in &inventory.graphics[2..] {
        assert!(listed.routes.is_empty());
        assert!(listed.may_be_same_as.contains(&"gpu0".to_owned()));
        assert!(listed.may_be_same_as.contains(&"gpu1".to_owned()));
    }
    let assessment = assess(&inventory, &Rules::engine_defaults());
    check_honesty(&inventory, &assessment);

    // Without bus addresses but alike in every respect, either way round is right.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        both(),
        vec![rtx_listed(None, eight), rtx_listed(None, eight)],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
    assert!(
        inventory
            .graphics
            .iter()
            .all(|card| card.memory == eight && card.may_be_same_as.is_empty())
    );
}

#[test]
fn a_card_that_vanished_from_the_interfaces_stays_listed_and_one_the_system_misses_stays_usable() {
    // The system still lists an AMD card that no interface reaches any more (its driver
    // stopped); the interfaces reach an NVIDIA card that the system listing missed.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        vec![rtx(Backend::Vulkan, Some("0000:01:00.0"))],
        vec![listing(
            "AMD Radeon RX 7800 XT",
            AMD,
            0x747E,
            Some("03:00.0"),
            Memory::ReportedByDriver { bytes: 16 * GIB },
            DeviceStatus::Problem { code: 43 },
        )],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(
        assessment.verdict(&gpu("gpu0")).unwrap().usability,
        Usability::Yes
    );
    assert_eq!(inventory.graphics[0].memory, Memory::Unknown);
    let amd = assessment.verdict(&gpu("gpu1")).unwrap();
    assert_eq!(amd.usability, Usability::No);
    assert!(amd.may_be_same_as.is_empty());
    check_honesty(&inventory, &assessment);
}

#[test]
fn the_same_card_listed_twice_by_the_system_is_one_device() {
    let inventory = inventory_with_listings(
        Some(Os::Linux),
        vec![amd(Backend::Vulkan)],
        vec![
            listing(
                "amdgpu",
                AMD,
                0x747E,
                Some("0000:03:00.0"),
                Memory::ReportedByDriver { bytes: 16 * GIB },
                DeviceStatus::Working,
            ),
            listing(
                "amdgpu",
                AMD,
                0x747E,
                Some("0000:03:00.0"),
                Memory::ReportedByDriver { bytes: 16 * GIB },
                DeviceStatus::Working,
            ),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 1, "{inventory:#?}");
    assert_eq!(
        inventory.graphics[0].memory,
        Memory::ReportedByDriver { bytes: 16 * GIB }
    );
    assert_eq!(
        inventory.graphics[0].pci_bus_id.as_deref(),
        Some("0000:03:00.0")
    );
}

#[test]
fn an_npu_is_found_never_usable_and_its_memory_never_counts() {
    for status in [
        DeviceStatus::Working,
        DeviceStatus::Unknown,
        DeviceStatus::Problem { code: 10 },
    ] {
        let inventory =
            inventory_with_listings(Some(Os::Windows), vec![], vec![], vec![npu(status)]);
        let assessment = assess(&inventory, &Rules::engine_defaults());
        let device = DeviceRef::Accelerator {
            id: "acc0".to_owned(),
        };
        let verdict = assessment.verdict(&device).unwrap();
        assert_eq!(verdict.usability, Usability::No);
        assert_eq!(verdict.reasons[0], Reason::NoComputePath);
        for plan in [small_run(), huge_run()] {
            let report = check_fit(&inventory, &assessment, &plan, &device, POLICY).unwrap();
            assert_eq!(report.capacity, Capacity::Unknown);
            assert_eq!(report.outcome, FitOutcome::Unknown);
            assert!(report.hints.contains(&FitHint::DeviceNotUsable));
            // The processor fits the small run; the NPU is never named as a way out.
            let on_cpu = check_fit(
                &inventory,
                &assessment,
                &plan,
                &DeviceRef::Processor,
                POLICY,
            )
            .unwrap();
            assert!(!on_cpu.hints.contains(&FitHint::OtherDevice {
                device: device.clone()
            }));
        }
        assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
        check_honesty(&inventory, &assessment);
    }
}

#[test]
fn a_part_a_probe_could_not_look_at_is_listed_as_undetermined() {
    use easylabs_devices::{Findings, ProbeKind, ProbeOutcome, ProbeReport, SystemPart};
    let findings = Findings {
        undetermined: vec![SystemPart::Accelerators, SystemPart::GraphicsListing],
        ..Findings::default()
    };
    let inventory = easylabs_devices::assemble(
        Some(Os::Linux),
        None,
        vec![(ProbeKind::System, findings)],
        vec![ProbeReport {
            probe: ProbeKind::System,
            outcome: ProbeOutcome::Completed { found: 0 },
            elapsed_ms: 1,
        }],
    );
    let parts: Vec<SystemPart> = inventory
        .undetermined
        .iter()
        .map(|entry| entry.part)
        .collect();
    assert_eq!(
        parts,
        vec![SystemPart::Accelerators, SystemPart::GraphicsListing]
    );
    assert!(
        inventory
            .undetermined
            .iter()
            .all(|entry| entry.probe == ProbeKind::System)
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(assessment.undetermined, inventory.undetermined);
    assert!(
        assessment
            .undetermined
            .iter()
            .all(|entry| entry.code() == "EL-DEVICES-213")
    );
    // Back and forth through JSON.
    let text = inventory.to_json().unwrap();
    assert_eq!(Inventory::from_json(&text).unwrap(), inventory);
}

#[test]
fn a_listed_card_in_another_slot_is_another_card_and_one_without_slot_may_be_the_same() {
    // Two identical cards; the system lists the second one in its own slot, and no
    // interface reached it.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        vec![rtx(Backend::Vulkan, Some("0000:01:00.0"))],
        vec![
            rtx_listed(Some("01:00.0"), twelve_gib()),
            rtx_listed(Some("02:00.0"), twelve_gib()),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
    assert!(inventory.graphics[0].listed_by_system.is_some());
    assert!(inventory.graphics[1].routes.is_empty());
    assert!(
        inventory
            .graphics
            .iter()
            .all(|card| card.may_be_same_as.is_empty()),
        "{inventory:#?}"
    );

    // Without a slot on either side nothing tells the listing from the card that the
    // interface reached, and there are two listings for one card: kept apart, marked.
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        vec![rtx(Backend::Vulkan, None)],
        vec![
            rtx_listed(None, twelve_gib()),
            rtx_listed(None, Memory::Unknown),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 3, "{inventory:#?}");
    assert_eq!(inventory.graphics[0].memory, Memory::Unknown);
    assert_eq!(
        inventory.graphics[0].may_be_same_as,
        vec!["gpu1".to_owned(), "gpu2".to_owned()]
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    check_honesty(&inventory, &assessment);
}

#[test]
fn choosing_a_device_that_cannot_compute_keeps_the_choice_and_says_why_not() {
    use easylabs_devices::{Choice, SelectionWarning, select};
    let inventory = inventory_with_listings(
        Some(Os::Windows),
        vec![intel_integrated(Backend::Vulkan)],
        vec![listing(
            "Microsoft Basic Display Adapter",
            NVIDIA,
            0x2786,
            Some("01:00.0"),
            twelve_gib(),
            DeviceStatus::Working,
        )],
        vec![npu(DeviceStatus::Working)],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    for (device, reason) in [
        (gpu("gpu1"), Reason::NotReachedByInterface),
        (
            DeviceRef::Accelerator {
                id: "acc0".to_owned(),
            },
            Reason::NoComputePath,
        ),
    ] {
        let selection = select(
            &inventory,
            &assessment,
            Some(&Choice {
                device: device.clone(),
                backend: None,
            }),
        )
        .unwrap();
        assert_eq!(selection.device, device);
        assert_eq!(selection.backend, None);
        let not_usable = selection.warnings.iter().find_map(|warning| match warning {
            SelectionWarning::NotUsable { reasons } => Some(reasons),
            _ => None,
        });
        assert!(
            not_usable.is_some_and(|reasons| reasons.contains(&reason)),
            "{selection:#?}"
        );
        // No interface can be named for it.
        assert!(
            select(
                &inventory,
                &assessment,
                Some(&Choice {
                    device,
                    backend: Some(Backend::Vulkan),
                }),
            )
            .is_err()
        );
    }
}
