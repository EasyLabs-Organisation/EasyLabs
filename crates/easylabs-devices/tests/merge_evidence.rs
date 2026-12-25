//! Only real evidence joins or separates sightings: a bus address is compared in one
//! spelling, and an unknown value (a vendor or device id of 0, a bus address of zeros or
//! an empty one) neither joins two sightings nor tells them apart. What a device may be is
//! judged on everything that was learned about it, not on what was known when it was seen
//! first.

mod common;

use common::*;
use easylabs_devices::{
    AdapterSighting, Backend, DeviceRef, GraphicsDevice, GraphicsKind, Pairing, Rules, Vendor,
    assess, group_adapters,
};

/// The routes of `device` as (interface, pairing).
fn routes(device: &GraphicsDevice) -> Vec<(Backend, Pairing)> {
    device
        .routes
        .iter()
        .map(|route| (route.backend, route.pairing))
        .collect()
}

/// The ids of `device` that it may be the same as.
fn maybe(device: &GraphicsDevice) -> Vec<&str> {
    device.may_be_same_as.iter().map(String::as_str).collect()
}

fn known(id: u32) -> Option<u32> {
    (id != 0).then_some(id)
}

/// What has to hold for every result of [`group_adapters`], whatever it was given.
fn check_invariants(devices: &[GraphicsDevice]) {
    for (index, device) in devices.iter().enumerate() {
        assert_eq!(device.id, format!("gpu{index}"));
        assert!(
            !device.may_be_same_as.contains(&device.id),
            "{} names itself",
            device.id
        );
        if let Some(bus) = &device.pci_bus_id {
            assert_eq!(bus, &bus.trim().to_ascii_lowercase(), "unnormalized bus");
            assert!(bus.chars().any(|c| c.is_ascii_hexdigit() && c != '0'));
        }
        if device.vendor_id != 0 {
            assert_eq!(device.vendor, Vendor::from_id(device.vendor_id));
        }
        let mut backends: Vec<Backend> = device.routes.iter().map(|r| r.backend).collect();
        backends.sort();
        backends.dedup();
        assert_eq!(
            backends.len(),
            device.routes.len(),
            "one route per interface"
        );
        for other_id in &device.may_be_same_as {
            let other = devices
                .iter()
                .find(|other| &other.id == other_id)
                .unwrap_or_else(|| panic!("{other_id} does not exist"));
            assert!(
                other.may_be_same_as.contains(&device.id),
                "{} names {} but not the other way round",
                device.id,
                other.id
            );
            let differ = |one: Option<u32>, two: Option<u32>| matches!((one, two), (Some(one), Some(two)) if one != two);
            assert!(
                !differ(known(device.vendor_id), known(other.vendor_id)),
                "{} and {} have different vendors",
                device.id,
                other.id
            );
            assert!(
                !differ(known(device.device_id), known(other.device_id)),
                "{} and {} have different device ids",
                device.id,
                other.id
            );
            assert!(
                !matches!((&device.pci_bus_id, &other.pci_bus_id), (Some(a), Some(b)) if a != b),
                "{} and {} sit on different buses",
                device.id,
                other.id
            );
        }
    }
}

/// Groups `sightings` in every rotation and checks the invariants each time; returns the
/// result of the order given.
fn grouped(sightings: Vec<AdapterSighting>) -> Vec<GraphicsDevice> {
    let mut answers = sightings.clone();
    for _ in 0..answers.len() {
        check_invariants(&group_adapters(answers.clone()));
        answers.rotate_left(1);
    }
    let devices = group_adapters(sightings);
    check_invariants(&devices);
    devices
}

#[test]
fn a_bus_address_is_compared_in_one_spelling() {
    for (one, other) in [
        ("0000:0a:00.0", "0000:0A:00.0"),
        ("0000:0A:00.0", " 0000:0a:00.0 "),
        ("0000:0a:00.0", "0a:00.0"),
        ("0000:0a:00.0", "0000:0a:00.0\n"),
        ("0001:0B:1F.7", "0001:0b:1f.7"),
    ] {
        // Through two interfaces.
        let devices = grouped(vec![
            nvidia(Backend::Vulkan, Some(one)),
            nvidia(Backend::Dx12, Some(other)),
        ]);
        assert_eq!(devices.len(), 1, "{one:?} {other:?}: {devices:#?}");
        assert_eq!(
            routes(&devices[0]),
            vec![
                (Backend::Vulkan, Pairing::First),
                (Backend::Dx12, Pairing::PciBus)
            ]
        );
        // Listed twice by one interface.
        let devices = grouped(vec![
            nvidia(Backend::Dx12, Some(one)),
            nvidia(Backend::Dx12, Some(other)),
        ]);
        assert_eq!(devices.len(), 1, "{one:?} {other:?}: {devices:#?}");
    }
    // Different addresses stay different whatever their spelling.
    let devices = grouped(vec![
        nvidia(Backend::Vulkan, Some("0000:0A:00.0")),
        nvidia(Backend::Vulkan, Some("0000:0b:00.0")),
        nvidia(Backend::Dx12, Some("0000:0a:00.0")),
        nvidia(Backend::Dx12, Some("0000:0B:00.0")),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert!(devices.iter().all(|device| maybe(device).is_empty()));
}

#[test]
fn a_bus_address_of_zeros_or_nothing_is_no_evidence() {
    for zero in ["0000:00:00.0", "00:00.0", "0000:00:00.00", "", "   ", "0"] {
        let virtio = |name: &str| {
            sighting(
                Backend::Vulkan,
                name,
                0x1AF4,
                0x1050,
                GraphicsKind::Virtual,
                Some(zero),
            )
        };
        let devices = grouped(vec![virtio("VirtIO GPU 1"), virtio("VirtIO GPU 2")]);
        assert_eq!(devices.len(), 2, "{zero:?}: {devices:#?}");
        assert_eq!(devices[1].name, "VirtIO GPU 2");
        assert!(devices.iter().all(|device| device.pci_bus_id.is_none()));
        // Nothing tells the two apart, so both say they may be the same.
        assert_eq!(maybe(&devices[0]), vec!["gpu1"]);
        assert_eq!(maybe(&devices[1]), vec!["gpu0"]);

        // A zero address does not join two different cards either.
        let devices = grouped(vec![
            nvidia(Backend::Vulkan, Some("0000:01:00.0")),
            sighting(
                Backend::Dx12,
                "NVIDIA GeForce RTX 4070",
                NVIDIA,
                0x2786,
                GraphicsKind::Discrete,
                Some(zero),
            ),
            nvidia(Backend::Dx12, Some("0000:01:00.0")),
        ]);
        assert_eq!(devices.len(), 2, "{zero:?}: {devices:#?}");
        assert_eq!(devices[0].pci_bus_id.as_deref(), Some("0000:01:00.0"));
    }
}

#[test]
fn a_vendor_id_of_zero_neither_joins_nor_separates() {
    // The same card through OpenGL without vendor and device id: kept apart, but marked.
    let devices = grouped(vec![
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        sighting(
            Backend::Gl,
            "NVIDIA GeForce RTX 4070",
            0,
            0,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(maybe(&devices[0]), vec!["gpu1"]);
    assert_eq!(maybe(&devices[1]), vec!["gpu0"]);

    // Two adapters without any id and of the same name are not one adapter on a guess.
    let devices = grouped(vec![
        sighting(
            Backend::Vulkan,
            "Generic GPU",
            0,
            0,
            GraphicsKind::Other,
            None,
        ),
        sighting(Backend::Gl, "Generic GPU", 0, 0, GraphicsKind::Other, None),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(maybe(&devices[0]), vec!["gpu1"]);

    // The same device id without a known vendor is not paired in order either.
    let devices = grouped(vec![
        sighting(
            Backend::Vulkan,
            "Card",
            0,
            0x1234,
            GraphicsKind::Discrete,
            None,
        ),
        sighting(
            Backend::Dx12,
            "Card",
            0,
            0x1234,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(maybe(&devices[0]), vec!["gpu1"]);

    // The bus address is evidence of its own: a sighting without vendor on the same bus
    // is the same card, and the vendor is filled in, in either order.
    for sightings in [
        vec![
            nvidia(Backend::Vulkan, Some("0000:01:00.0")),
            sighting(
                Backend::Dx12,
                "NVIDIA GeForce RTX 4070",
                0,
                0x2786,
                GraphicsKind::Discrete,
                Some("0000:01:00.0"),
            ),
        ],
        vec![
            sighting(
                Backend::Vulkan,
                "NVIDIA GeForce RTX 4070",
                0,
                0x2786,
                GraphicsKind::Discrete,
                Some("0000:01:00.0"),
            ),
            nvidia(Backend::Dx12, Some("0000:01:00.0")),
        ],
    ] {
        let devices = grouped(sightings);
        assert_eq!(devices.len(), 1, "{devices:#?}");
        assert_eq!(devices[0].vendor_id, NVIDIA);
        assert_eq!(devices[0].vendor, Vendor::Nvidia);
        assert_eq!(routes(&devices[0])[1].1, Pairing::PciBus);
    }

    // Known and different vendors are never the same adapter.
    let devices = grouped(vec![
        sighting(
            Backend::Vulkan,
            "Card",
            AMD,
            0x1234,
            GraphicsKind::Discrete,
            None,
        ),
        sighting(
            Backend::Dx12,
            "Card",
            NVIDIA,
            0x1234,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|device| maybe(device).is_empty()));
}

#[test]
fn what_a_device_may_be_is_judged_on_everything_learned_about_it() {
    // Two cards without bus addresses through Vulkan, whose addresses Direct3D 12 tells
    // later: they are two cards, not possibly one.
    let devices = grouped(vec![
        nvidia(Backend::Vulkan, None),
        nvidia(Backend::Vulkan, None),
        nvidia(Backend::Dx12, Some("0000:01:00.0")),
        nvidia(Backend::Dx12, Some("0000:02:00.0")),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_ne!(devices[0].pci_bus_id, devices[1].pci_bus_id);
    assert!(devices.iter().all(|device| maybe(device).is_empty()));

    // A device id learned later tells two cards apart.
    let devices = grouped(vec![
        sighting(
            Backend::Vulkan,
            "Card A",
            AMD,
            0,
            GraphicsKind::Discrete,
            Some("0000:01:00.0"),
        ),
        sighting(
            Backend::Vulkan,
            "Card B",
            AMD,
            0x9999,
            GraphicsKind::Discrete,
            None,
        ),
        sighting(
            Backend::Dx12,
            "Card A",
            AMD,
            0x1111,
            GraphicsKind::Discrete,
            Some("0000:01:00.0"),
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(devices[0].device_id, 0x1111);
    assert!(devices.iter().all(|device| maybe(device).is_empty()));
}

#[test]
fn the_same_name_without_a_device_id_is_marked_whatever_kind_the_driver_says() {
    // OpenGL drivers may give another kind than Vulkan for the same adapter.
    let devices = grouped(vec![
        sighting(
            Backend::Vulkan,
            "AMD Radeon(TM) Graphics",
            AMD,
            0x164E,
            GraphicsKind::Integrated,
            Some("0000:0c:00.0"),
        ),
        sighting(
            Backend::Gl,
            "AMD Radeon(TM) Graphics",
            AMD,
            0,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(maybe(&devices[0]), vec!["gpu1"]);
    assert_eq!(maybe(&devices[1]), vec!["gpu0"]);
}

#[test]
fn many_mixed_sightings_keep_the_invariants() {
    let mut gl_igpu = intel_integrated(Backend::Gl);
    gl_igpu.device_id = 0;
    let mut unknown_gl = nvidia(Backend::Gl, None);
    unknown_gl.vendor_id = 0;
    unknown_gl.device_id = 0;
    let devices = grouped(vec![
        intel_integrated(Backend::Vulkan),
        intel_integrated(Backend::Dx12),
        gl_igpu,
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        nvidia(Backend::Dx12, Some("0000:01:00.0")),
        nvidia(Backend::Vulkan, Some("0000:02:00.0")),
        nvidia(Backend::Dx12, Some("0000:02:00.0")),
        nvidia(Backend::Dx12, Some("0000:00:00.0")),
        unknown_gl,
        warp(),
        llvmpipe(),
        amd(Backend::Vulkan),
        amd(Backend::Metal),
    ]);
    // The Intel adapter, two NVIDIA cards, the zero-address and the OpenGL NVIDIA
    // sightings, WARP, llvmpipe and the AMD card.
    let intel = &devices[0];
    assert_eq!(routes(intel).len(), 3, "{devices:#?}");
    assert!(maybe(intel).is_empty());
}

#[test]
fn the_verdicts_say_which_devices_may_be_the_same_adapter() {
    let inventory = inventory(
        None,
        vec![
            arc(Backend::Vulkan),
            arc(Backend::Dx12),
            arc(Backend::Dx12),
            warp(),
        ],
        vec![],
    );
    assert_eq!(inventory.graphics.len(), 4, "{:#?}", inventory.graphics);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    for device in &inventory.graphics {
        let reference = DeviceRef::Graphics {
            id: device.id.clone(),
        };
        let verdict = assessment.verdict(&reference).unwrap();
        let expected: Vec<DeviceRef> = device
            .may_be_same_as
            .iter()
            .map(|id| DeviceRef::Graphics { id: id.clone() })
            .collect();
        assert_eq!(verdict.may_be_same_as, expected);
    }
    let first = assessment
        .verdict(&DeviceRef::Graphics {
            id: "gpu0".to_owned(),
        })
        .unwrap();
    assert_eq!(first.may_be_same_as.len(), 2);
    let processor = assessment.verdict(&DeviceRef::Processor).unwrap();
    assert!(processor.may_be_same_as.is_empty());
}

fn arc(backend: Backend) -> AdapterSighting {
    sighting(
        backend,
        "Intel(R) Arc(TM) 140T GPU",
        INTEL,
        0x7D51,
        GraphicsKind::Integrated,
        None,
    )
}
