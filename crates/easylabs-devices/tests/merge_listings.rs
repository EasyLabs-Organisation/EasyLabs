//! The adapters the system lists join the devices the interfaces reached only on evidence,
//! in any order; values that cannot be true count as unknown, and names stay clean.

mod common;

use common::*;
use easylabs_components::{Arch, Os};
use easylabs_devices::{
    AcceleratorSighting, AdapterSighting, Backend, Cpu, DType, DeviceRef, DeviceStatus, Findings,
    FitOutcome, FitPolicy, GraphicsDevice, GraphicsKind, Inventory, ListedAdapter, Memory, Mode,
    ProbeKind, ProbeOutcome, ProbeReport, Rules, RunPlan, SystemMemory, SystemPart, assemble,
    assess, check_fit,
};

fn twelve_gib() -> Memory {
    Memory::ReportedByDriver { bytes: 12 * GIB }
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

fn maybe(device: &GraphicsDevice) -> Vec<&str> {
    device.may_be_same_as.iter().map(String::as_str).collect()
}

fn windows(adapters: Vec<AdapterSighting>, listed: Vec<ListedAdapter>) -> Inventory {
    inventory_with_listings(Some(Os::Windows), adapters, listed, vec![])
}

#[test]
fn a_slot_of_zeros_is_no_slot_and_drops_no_adapter() {
    // What a system writes where it knows nothing; the host bridge, never a graphics
    // adapter. Two listings there are two adapters, not one listed twice.
    for zeros in ["00:00.0", "0000:00:00.0"] {
        let inventory = windows(
            vec![],
            vec![
                rtx_listed(Some(zeros), Memory::ReportedByDriver { bytes: 8 * GIB }),
                rtx_listed(Some(zeros), twelve_gib()),
            ],
        );
        assert_eq!(inventory.graphics.len(), 2, "{zeros}: {inventory:#?}");
        for device in &inventory.graphics {
            assert_eq!(device.pci_bus_id, None);
            assert_eq!(device.listed_by_system.as_ref().unwrap().pci_slot, None);
        }
    }
}

#[test]
fn a_slot_is_compared_in_one_spelling() {
    for (bus, slot) in [
        ("0000:0a:00.0", "0000:0A:00.0"),
        ("0000:0A:00.0", "0000:0a:00.0"),
        ("0000:0a:00.0", "0A:00.0"),
    ] {
        let inventory = windows(
            vec![nvidia(Backend::Vulkan, Some(bus))],
            vec![rtx_listed(Some(slot), twelve_gib())],
        );
        assert_eq!(inventory.graphics.len(), 1, "{bus} {slot}: {inventory:#?}");
        let device = &inventory.graphics[0];
        assert_eq!(device.routes.len(), 1);
        assert!(device.listed_by_system.is_some());
        assert_eq!(device.memory, twelve_gib());
        assert!(maybe(device).is_empty());
    }
}

#[test]
fn listings_join_the_same_devices_in_any_order() {
    // Two identical cards, one with a bus address; two identical listings, one without a
    // slot and one in another slot than that bus address. Only one pairing fits.
    let adapters = vec![
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        nvidia(Backend::Vulkan, None),
    ];
    let listed = vec![
        rtx_listed(None, twelve_gib()),
        rtx_listed(Some("02:00.0"), twelve_gib()),
    ];
    let mut reversed = listed.clone();
    reversed.reverse();
    let one = windows(adapters.clone(), listed);
    let other = windows(adapters, reversed);
    assert_eq!(one, other);
    assert_eq!(one.graphics.len(), 2, "{one:#?}");
    for device in &one.graphics {
        assert!(device.listed_by_system.is_some(), "{device:#?}");
        assert_eq!(device.memory, twelve_gib());
    }
    let slots: Vec<Option<&str>> = one
        .graphics
        .iter()
        .map(|device| {
            device
                .listed_by_system
                .as_ref()
                .unwrap()
                .pci_slot
                .as_deref()
        })
        .collect();
    assert_eq!(slots, [None, Some("02:00.0")]);
    // A slot without its domain is no full bus address: the card does not learn one.
    assert_eq!(one.graphics[1].pci_bus_id, None);
}

#[test]
fn a_software_renderer_is_never_an_adapter_the_system_lists() {
    let unknown = listing(
        "Unknown adapter",
        0,
        0,
        None,
        Memory::Unknown,
        DeviceStatus::Working,
    );
    for adapters in [vec![warp()], vec![llvmpipe()]] {
        let inventory = windows(adapters, vec![unknown.clone()]);
        assert_eq!(inventory.graphics.len(), 2, "{inventory:#?}");
        assert_eq!(inventory.graphics[0].kind, GraphicsKind::Software);
        assert!(inventory.graphics[0].listed_by_system.is_none());
        for device in &inventory.graphics {
            assert!(maybe(device).is_empty(), "{device:#?}");
        }
    }
}

#[test]
fn built_in_and_own_graphics_of_one_name_stay_apart_and_are_marked() {
    // OpenGL reports no device id, and drivers may give an adapter another kind there:
    // with two adapters of the name, the sighting joins neither, and it may be either.
    let name = "Intel(R) Arc(TM) Graphics";
    let inventory = windows(
        vec![
            sighting(
                Backend::Vulkan,
                name,
                INTEL,
                0x7D51,
                GraphicsKind::Integrated,
                None,
            ),
            sighting(
                Backend::Vulkan,
                name,
                INTEL,
                0x56A0,
                GraphicsKind::Discrete,
                None,
            ),
            sighting(Backend::Gl, name, INTEL, 0, GraphicsKind::Discrete, None),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 3, "{inventory:#?}");
    assert_eq!(maybe(&inventory.graphics[0]), vec!["gpu2"]);
    assert_eq!(maybe(&inventory.graphics[1]), vec!["gpu2"]);
    assert_eq!(maybe(&inventory.graphics[2]), vec!["gpu0", "gpu1"]);
}

#[test]
fn a_card_missing_from_one_interface_is_never_joined_with_another() {
    // Vulkan sees two identical cards without bus addresses, Direct3D 12 only one of them
    // at its address, and the system lists both in their slots. Which Vulkan card is the
    // one Direct3D 12 sees is unknown: nothing joins on a guess, and the doubt is marked.
    let inventory = windows(
        vec![
            nvidia(Backend::Vulkan, None),
            nvidia(Backend::Vulkan, None),
            nvidia(Backend::Dx12, Some("0000:01:00.0")),
        ],
        vec![
            rtx_listed(Some("01:00.0"), twelve_gib()),
            rtx_listed(Some("02:00.0"), twelve_gib()),
        ],
    );
    assert_eq!(inventory.graphics.len(), 4, "{inventory:#?}");
    let through_dx12 = &inventory.graphics[2];
    assert_eq!(through_dx12.pci_bus_id.as_deref(), Some("0000:01:00.0"));
    assert!(through_dx12.listed_by_system.is_some());
    assert!(inventory.graphics[3].routes.is_empty());
    assert_eq!(maybe(&inventory.graphics[0]), vec!["gpu1", "gpu2", "gpu3"]);
    assert_eq!(maybe(&inventory.graphics[1]), vec!["gpu0", "gpu2", "gpu3"]);
    assert_eq!(maybe(&inventory.graphics[2]), vec!["gpu0", "gpu1"]);
    assert_eq!(maybe(&inventory.graphics[3]), vec!["gpu0", "gpu1"]);
}

/// One probe could not tell the size of the main memory, but another one did: it is known.
#[test]
fn a_memory_one_probe_knows_is_not_undetermined_for_another() {
    let total = Memory::ReportedBySystem { bytes: 16 * GIB };
    let told = |memory, undetermined| Findings {
        memory: Some(memory),
        undetermined,
        ..Findings::default()
    };
    let known = SystemMemory {
        total,
        ..SystemMemory::default()
    };
    let unread = vec![SystemPart::MainMemory, SystemPart::Accelerators];
    let inventory = assemble(
        Some(Os::Windows),
        Some(Arch::X86_64),
        vec![
            (ProbeKind::Processor, told(known, Vec::new())),
            (ProbeKind::System, told(SystemMemory::default(), unread)),
        ],
        Vec::new(),
    );
    assert_eq!(inventory.memory, known);
    let parts = inventory.undetermined.iter().map(|entry| entry.part);
    assert_eq!(parts.collect::<Vec<_>>(), [SystemPart::Accelerators]);
}

#[test]
fn free_memory_above_the_total_fits_nothing() {
    let inventory = inventory_with_memory(
        Some(Os::Windows),
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: 1 << 20 },
            available: Memory::ReportedBySystem { bytes: 512 * GIB },
        },
        vec![],
        vec![],
    );
    assert_eq!(inventory.memory.total, Memory::Unknown);
    assert_eq!(inventory.memory.available, Memory::Unknown);
    assert!(
        inventory
            .undetermined
            .iter()
            .any(|entry| entry.part == SystemPart::MainMemory)
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let six_gib = RunPlan {
        parameters: 1_500_000_000,
        dtype: DType::F32,
        batch: 1,
        context: 1,
        mode: Mode::Inference,
        shape: None,
    };
    let report = check_fit(
        &inventory,
        &assessment,
        &six_gib,
        &DeviceRef::Processor,
        FitPolicy {
            comfortable_percent: 80,
        },
    )
    .unwrap();
    assert_eq!(report.outcome, FitOutcome::Unknown, "{report:#?}");
}

/// Characters that show nothing or turn the text around.
const HIDDEN: [char; 8] = [
    '\u{202e}', '\u{202a}', '\u{2066}', '\u{2069}', '\u{200b}', '\u{200d}', '\u{2060}', '\u{feff}',
];

#[test]
fn invisible_and_turning_characters_never_reach_a_name() {
    let spoil = |name: &str| format!("\u{202e}{name}\u{200b}\u{feff}\u{2066}x\u{2069}");
    let mut adapter = nvidia(Backend::Vulkan, None);
    adapter.name = spoil(&adapter.name);
    adapter.driver = spoil(&adapter.driver);
    let accelerator = AcceleratorSighting {
        name: spoil("Example NPU"),
        ..npu(DeviceStatus::Working)
    };
    let found = Findings {
        cpu: Some(Cpu {
            name: Some(spoil("Example CPU")),
            vendor: Some(spoil("ExampleMaker")),
            ..Cpu::default()
        }),
        adapters: vec![adapter],
        accelerators: vec![accelerator],
        listed_adapters: vec![listing(
            &spoil("Listed"),
            AMD,
            0x747E,
            None,
            Memory::Unknown,
            DeviceStatus::Working,
        )],
        ..Findings::default()
    };
    let inventory = assemble(
        Some(Os::Windows),
        Some(Arch::X86_64),
        vec![(ProbeKind::System, found)],
        vec![ProbeReport {
            probe: ProbeKind::System,
            outcome: ProbeOutcome::Completed { found: 3 },
            elapsed_ms: 1,
        }],
    );
    let mut names: Vec<&str> = vec![
        inventory.cpu.name.as_deref().unwrap(),
        inventory.cpu.vendor.as_deref().unwrap(),
        inventory.accelerators[0].name.as_str(),
    ];
    for device in &inventory.graphics {
        names.push(&device.name);
        names.extend(device.routes.iter().map(|route| route.driver.as_str()));
        names.extend(
            device
                .listed_by_system
                .iter()
                .map(|listed| listed.name.as_str()),
        );
    }
    assert_eq!(names.len(), 7);
    for name in names {
        assert!(!name.contains(HIDDEN), "{name:?}");
    }
    assert_eq!(inventory.cpu.name.as_deref(), Some("Example CPUx"));
}

/// Every order of `items`.
fn every_order<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for at in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(at);
        for mut order in every_order(&rest) {
            order.insert(0, first.clone());
            all.push(order);
        }
    }
    all
}

/// One adapter listed twice by the system, or seen twice through one interface, at one bus
/// address: alike it is one entry; with values that contradict each other it is one entry
/// whose contradicting values are unknown, and of what it offers each value is the lesser.
/// In every order the same.
#[test]
fn a_repeat_with_other_values_is_one_entry_with_those_values_unknown_in_every_order() {
    let card = rtx_listed(Some("01:00.0"), twelve_gib());
    let mut renamed = card.clone();
    renamed.name = "NVIDIA GeForce RTX 4070 SUPER".to_owned();
    renamed.status = DeviceStatus::Problem { code: 43 };
    renamed.dedicated_memory = Memory::ReportedByDriver { bytes: 8 * GIB };
    let listings = [card.clone(), renamed, card.clone()];
    let mut first: Option<GraphicsDevice> = None;
    for order in every_order(&listings) {
        let inventory = windows(Vec::new(), order.clone());
        assert_eq!(inventory.graphics.len(), 1, "{order:#?}");
        let device = inventory.graphics[0].clone();
        let listed = device.listed_by_system.as_ref().unwrap();
        assert_eq!(listed.name, "", "{order:#?}");
        assert_eq!(listed.status, DeviceStatus::Unknown);
        assert_eq!(listed.dedicated_memory, Memory::Unknown);
        assert_eq!(listed.pci_slot.as_deref(), Some("01:00.0"));
        match &first {
            None => first = Some(device),
            Some(first) => assert_eq!(*first, device, "{order:#?}"),
        }
    }
    // Alike, two are one, with every value.
    let inventory = windows(Vec::new(), vec![card.clone(), card]);
    let listed = inventory.graphics[0].listed_by_system.clone().unwrap();
    assert_eq!(listed.name, "NVIDIA GeForce RTX 4070");
    assert_eq!(listed.dedicated_memory, twelve_gib());

    let seen = nvidia(Backend::Vulkan, Some("0000:01:00.0"));
    let mut other = seen.clone();
    other.driver = "another driver".to_owned();
    other.kind = GraphicsKind::Integrated;
    other.capabilities.shader_f16 = false;
    other.capabilities.max_buffer_size = GIB;
    other.memory = Memory::ReportedByDriver { bytes: 4 * GIB };
    let sightings = [seen.clone(), other, seen.clone()];
    let mut first: Option<GraphicsDevice> = None;
    for order in every_order(&sightings) {
        let inventory = windows(order.clone(), Vec::new());
        assert_eq!(inventory.graphics.len(), 1, "{order:#?}");
        let device = inventory.graphics[0].clone();
        assert_eq!(device.routes.len(), 1);
        let route = &device.routes[0];
        assert_eq!(route.driver, "", "{order:#?}");
        assert_eq!(device.kind, GraphicsKind::Other);
        assert_eq!(device.memory, Memory::Unknown);
        assert!(!route.capabilities.shader_f16);
        assert_eq!(route.capabilities.max_buffer_size, GIB);
        assert!(route.capabilities.compute_shaders);
        match &first {
            None => first = Some(device),
            Some(first) => assert_eq!(*first, device, "{order:#?}"),
        }
    }
    let inventory = windows(vec![seen.clone(), seen], Vec::new());
    assert_eq!(inventory.graphics[0].routes[0].driver, "Vulkan driver");
    assert_eq!(inventory.graphics[0].kind, GraphicsKind::Discrete);
}
