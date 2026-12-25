//! One adapter seen through several interfaces is one device.

mod common;

use common::*;
use easylabs_devices::{AdapterSighting, Backend, GraphicsKind, Pairing, Vendor, group_adapters};

#[test]
fn one_adapter_through_two_interfaces_is_one_device_with_two_routes() {
    let devices = group_adapters(vec![
        intel_integrated(Backend::Dx12),
        intel_integrated(Backend::Vulkan),
    ]);
    assert_eq!(devices.len(), 1);
    let device = &devices[0];
    assert_eq!(device.id, "gpu0");
    assert_eq!(device.vendor, Vendor::Intel);
    assert_eq!(device.kind, GraphicsKind::Integrated);
    let backends: Vec<Backend> = device.routes.iter().map(|route| route.backend).collect();
    // Vulkan comes first whatever order the probes answered in.
    assert_eq!(backends, vec![Backend::Vulkan, Backend::Dx12]);
    assert_eq!(device.routes[0].pairing, Pairing::First);
    assert_eq!(device.routes[1].pairing, Pairing::Order);
}

#[test]
fn two_identical_cards_with_bus_addresses_stay_two_devices() {
    let devices = group_adapters(vec![
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        nvidia(Backend::Vulkan, Some("0000:02:00.0")),
        nvidia(Backend::Dx12, Some("0000:02:00.0")),
        nvidia(Backend::Dx12, Some("0000:01:00.0")),
    ]);
    assert_eq!(devices.len(), 2);
    for device in &devices {
        assert_eq!(device.routes.len(), 2);
        assert_eq!(device.routes[1].pairing, Pairing::PciBus);
    }
    assert_eq!(devices[0].pci_bus_id.as_deref(), Some("0000:01:00.0"));
    assert_eq!(devices[1].pci_bus_id.as_deref(), Some("0000:02:00.0"));
}

#[test]
fn two_identical_cards_without_bus_addresses_are_paired_by_order_and_say_so() {
    let devices = group_adapters(vec![
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        nvidia(Backend::Vulkan, Some("0000:02:00.0")),
        nvidia(Backend::Dx12, None),
        nvidia(Backend::Dx12, None),
    ]);
    assert_eq!(devices.len(), 2);
    for device in &devices {
        let dx12 = device.route(Backend::Dx12).unwrap();
        assert_eq!(dx12.pairing, Pairing::Order);
    }
}

#[test]
fn different_adapters_stay_apart() {
    let devices = group_adapters(vec![
        nvidia(Backend::Vulkan, None),
        intel_integrated(Backend::Vulkan),
        amd(Backend::Vulkan),
    ]);
    let names: Vec<(&str, Vendor)> = devices
        .iter()
        .map(|device| (device.id.as_str(), device.vendor))
        .collect();
    assert_eq!(
        names,
        vec![
            ("gpu0", Vendor::Nvidia),
            ("gpu1", Vendor::Intel),
            ("gpu2", Vendor::Amd)
        ]
    );
}

#[test]
fn interfaces_are_merged_in_a_fixed_order_whatever_probe_answered_first() {
    let first = group_adapters(vec![
        nvidia(Backend::Vulkan, None),
        intel_integrated(Backend::Vulkan),
        warp(),
    ]);
    let second = group_adapters(vec![
        warp(),
        intel_integrated(Backend::Vulkan),
        nvidia(Backend::Vulkan, None),
    ]);
    let ids = |devices: &[easylabs_devices::GraphicsDevice]| {
        devices
            .iter()
            .map(|device| (device.id.clone(), device.name.clone()))
            .collect::<Vec<_>>()
    };
    // The Vulkan adapters keep their listed order; the Direct3D adapter comes after them.
    assert_eq!(ids(&first)[2].1, "Microsoft Basic Render Driver");
    assert_eq!(ids(&second)[2].1, "Microsoft Basic Render Driver");
}

/// OpenGL on Windows reports the vendor but device id 0, as seen on one computer.
fn intel_through_gl() -> easylabs_devices::AdapterSighting {
    let mut gl = intel_integrated(Backend::Gl);
    gl.device_id = 0;
    gl
}

#[test]
fn a_route_without_device_id_joins_the_one_adapter_of_that_maker_and_name() {
    let devices = group_adapters(vec![
        intel_through_gl(),
        intel_integrated(Backend::Vulkan),
        intel_integrated(Backend::Dx12),
    ]);
    assert_eq!(devices.len(), 1);
    let gl = devices[0].route(Backend::Gl).unwrap();
    assert_eq!(gl.pairing, Pairing::Name);
    assert_eq!(devices[0].device_id, 0x7D51);
}

#[test]
fn a_route_without_device_id_stays_apart_when_the_name_is_ambiguous() {
    let devices = group_adapters(vec![
        sighting(
            Backend::Vulkan,
            "Same Card",
            INTEL,
            0x1,
            GraphicsKind::Discrete,
            Some("0000:01:00.0"),
        ),
        sighting(
            Backend::Vulkan,
            "Same Card",
            INTEL,
            0x1,
            GraphicsKind::Discrete,
            Some("0000:02:00.0"),
        ),
        sighting(
            Backend::Gl,
            "Same Card",
            INTEL,
            0,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 3);
    assert_eq!(
        devices[2].route(Backend::Gl).unwrap().pairing,
        Pairing::First
    );
}

#[test]
fn an_adapter_without_memory_information_keeps_it_unknown() {
    let devices = group_adapters(vec![amd(Backend::Vulkan)]);
    assert_eq!(devices[0].memory, easylabs_devices::Memory::Unknown);
}

#[test]
fn no_adapter_gives_no_device() {
    assert!(group_adapters(Vec::new()).is_empty());
}

/// The routes of `device` as (interface, pairing).
fn routes(device: &easylabs_devices::GraphicsDevice) -> Vec<(Backend, Pairing)> {
    device
        .routes
        .iter()
        .map(|route| (route.backend, route.pairing))
        .collect()
}

/// The ids of `device` that it may be the same as.
fn maybe(device: &easylabs_devices::GraphicsDevice) -> Vec<&str> {
    device.may_be_same_as.iter().map(String::as_str).collect()
}

/// The built-in Intel Arc 140T of one computer as `backend` reported it.
fn arc_140t(backend: Backend, bus: Option<&str>) -> AdapterSighting {
    sighting(
        backend,
        "Intel(R) Arc(TM) 140T GPU (16GB)",
        INTEL,
        0x7D51,
        GraphicsKind::Integrated,
        bus,
    )
}

/// What the four interfaces reported for that one card: Vulkan without a bus address,
/// Direct3D 12 twice with the bus address (and its software renderer), OpenGL without a
/// device id and without a bus address.
fn one_card_four_reports() -> Vec<AdapterSighting> {
    let bus = Some("0000:00:02.0");
    let mut gl = arc_140t(Backend::Gl, None);
    gl.device_id = 0;
    vec![
        arc_140t(Backend::Vulkan, None),
        arc_140t(Backend::Dx12, bus),
        arc_140t(Backend::Dx12, bus),
        warp(),
        gl,
    ]
}

#[test]
fn one_card_that_direct3d_lists_twice_is_one_device() {
    let mut answers = one_card_four_reports();
    for _ in 0..answers.len() {
        let devices = group_adapters(answers.clone());
        assert_eq!(devices.len(), 2, "{devices:#?}");
        let card = &devices[0];
        assert_eq!(card.name, "Intel(R) Arc(TM) 140T GPU (16GB)");
        assert_eq!(card.device_id, 0x7D51);
        assert_eq!(card.pci_bus_id.as_deref(), Some("0000:00:02.0"));
        assert_eq!(
            routes(card),
            vec![
                (Backend::Vulkan, Pairing::First),
                (Backend::Dx12, Pairing::Order),
                (Backend::Gl, Pairing::Name),
            ]
        );
        assert!(card.may_be_same_as.is_empty());
        assert_eq!(devices[1].kind, GraphicsKind::Software);
        assert!(devices[1].may_be_same_as.is_empty());
        // The probes may answer in any order.
        answers.rotate_left(1);
    }
}

#[test]
fn one_card_listed_twice_with_its_bus_address_by_every_interface_is_one_device() {
    let bus = Some("0000:00:02.0");
    let devices = group_adapters(vec![
        arc_140t(Backend::Vulkan, bus),
        arc_140t(Backend::Vulkan, bus),
        arc_140t(Backend::Dx12, bus),
        arc_140t(Backend::Dx12, bus),
    ]);
    assert_eq!(devices.len(), 1, "{devices:#?}");
    assert_eq!(
        routes(&devices[0]),
        vec![
            (Backend::Vulkan, Pairing::First),
            (Backend::Dx12, Pairing::PciBus)
        ]
    );
}

/// An NVIDIA GeForce RTX 4090 as `backend` reports it.
fn rtx_4090(backend: Backend, device_id: u32, bus: Option<&str>) -> AdapterSighting {
    sighting(
        backend,
        "NVIDIA GeForce RTX 4090",
        NVIDIA,
        device_id,
        GraphicsKind::Discrete,
        bus,
    )
}

#[test]
fn two_identical_cards_are_two_devices_and_an_opengl_route_that_fits_both_is_marked() {
    let devices = group_adapters(vec![
        rtx_4090(Backend::Vulkan, 0x2684, Some("0000:01:00.0")),
        rtx_4090(Backend::Vulkan, 0x2684, Some("0000:02:00.0")),
        rtx_4090(Backend::Dx12, 0x2684, Some("0000:02:00.0")),
        rtx_4090(Backend::Dx12, 0x2684, Some("0000:01:00.0")),
        rtx_4090(Backend::Gl, 0, None),
    ]);
    assert_eq!(devices.len(), 3, "{devices:#?}");
    for (card, bus) in devices.iter().zip(["0000:01:00.0", "0000:02:00.0"]) {
        assert_eq!(card.pci_bus_id.as_deref(), Some(bus));
        assert_eq!(
            routes(card),
            vec![
                (Backend::Vulkan, Pairing::First),
                (Backend::Dx12, Pairing::PciBus)
            ]
        );
        assert_eq!(maybe(card), vec!["gpu2"]);
    }
    // OpenGL names neither a device id nor a bus address: it is one of the two cards,
    // but which one cannot be told. It stays apart and says so.
    assert_eq!(routes(&devices[2]), vec![(Backend::Gl, Pairing::First)]);
    assert_eq!(maybe(&devices[2]), vec!["gpu0", "gpu1"]);
}

#[test]
fn two_identical_cards_are_never_one_device_whatever_the_interfaces_leave_out() {
    let devices = group_adapters(vec![
        rtx_4090(Backend::Vulkan, 0x2684, Some("0000:01:00.0")),
        rtx_4090(Backend::Vulkan, 0x2684, Some("0000:02:00.0")),
        rtx_4090(Backend::Dx12, 0x2684, None),
        rtx_4090(Backend::Dx12, 0x2684, None),
        rtx_4090(Backend::Gl, 0, None),
        rtx_4090(Backend::Gl, 0, None),
    ]);
    // The two cards keep their own bus addresses and never name each other.
    let cards: Vec<_> = devices
        .iter()
        .filter(|device| device.route(Backend::Vulkan).is_some())
        .collect();
    assert_eq!(cards.len(), 2);
    assert_ne!(cards[0].pci_bus_id, cards[1].pci_bus_id);
    for card in &cards {
        assert_eq!(
            routes(card),
            vec![
                (Backend::Vulkan, Pairing::First),
                (Backend::Dx12, Pairing::Order)
            ]
        );
    }
    assert!(!maybe(&devices[0]).contains(&"gpu1"));
    assert!(!maybe(&devices[1]).contains(&"gpu0"));
    // Every other device is an OpenGL route that may belong to either card, and says so.
    for extra in &devices[2..] {
        assert_eq!(routes(extra), vec![(Backend::Gl, Pairing::First)]);
        assert!(maybe(extra).contains(&"gpu0") && maybe(extra).contains(&"gpu1"));
    }
}

#[test]
fn built_in_and_own_graphics_without_device_ids_stay_two_devices() {
    let devices = group_adapters(vec![
        sighting(
            Backend::Dx12,
            "Intel(R) Arc(TM) A770 Graphics",
            INTEL,
            0,
            GraphicsKind::Discrete,
            None,
        ),
        sighting(
            Backend::Gl,
            "Intel(R) UHD Graphics 770",
            INTEL,
            0,
            GraphicsKind::Integrated,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert!(
        devices
            .iter()
            .all(|device| device.may_be_same_as.is_empty())
    );
    assert_eq!(devices[1].kind, GraphicsKind::Integrated);
}

#[test]
fn same_name_with_other_bus_address_or_kind_is_another_device() {
    let devices = group_adapters(vec![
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
            Some("0000:01:00.0"),
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert!(
        devices
            .iter()
            .all(|device| device.may_be_same_as.is_empty())
    );
}

#[test]
fn built_in_graphics_and_an_own_card_with_opengl_on_the_card() {
    let devices = group_adapters(vec![
        sighting(
            Backend::Vulkan,
            "Intel(R) UHD Graphics 770",
            INTEL,
            0xA780,
            GraphicsKind::Integrated,
            Some("0000:00:02.0"),
        ),
        nvidia(Backend::Vulkan, Some("0000:01:00.0")),
        nvidia(Backend::Dx12, Some("0000:01:00.0")),
        sighting(
            Backend::Dx12,
            "Intel(R) UHD Graphics 770",
            INTEL,
            0xA780,
            GraphicsKind::Integrated,
            Some("0000:00:02.0"),
        ),
        sighting(
            Backend::Gl,
            "NVIDIA GeForce RTX 4070",
            NVIDIA,
            0,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2, "{devices:#?}");
    assert_eq!(devices[0].vendor, Vendor::Intel);
    assert_eq!(
        routes(&devices[0]),
        vec![
            (Backend::Vulkan, Pairing::First),
            (Backend::Dx12, Pairing::PciBus)
        ]
    );
    assert_eq!(
        routes(&devices[1]),
        vec![
            (Backend::Vulkan, Pairing::First),
            (Backend::Dx12, Pairing::PciBus),
            (Backend::Gl, Pairing::Name)
        ]
    );
    assert!(
        devices
            .iter()
            .all(|device| device.may_be_same_as.is_empty())
    );
}

#[test]
fn one_interface_listing_an_adapter_twice_without_bus_address_is_kept_apart_and_marked() {
    let devices = group_adapters(vec![
        arc_140t(Backend::Vulkan, None),
        arc_140t(Backend::Dx12, None),
        arc_140t(Backend::Dx12, None),
    ]);
    // Two listings or two cards cannot be told apart here: nothing is merged on a guess,
    // and every device names the others.
    assert_eq!(devices.len(), 3, "{devices:#?}");
    assert_eq!(maybe(&devices[0]), vec!["gpu1", "gpu2"]);
    assert_eq!(maybe(&devices[1]), vec!["gpu0", "gpu2"]);
    assert_eq!(maybe(&devices[2]), vec!["gpu0", "gpu1"]);
}

#[test]
fn different_device_ids_are_different_adapters_even_with_the_same_name() {
    let devices = group_adapters(vec![
        sighting(
            Backend::Vulkan,
            "Card",
            AMD,
            0x1,
            GraphicsKind::Discrete,
            None,
        ),
        sighting(
            Backend::Dx12,
            "Card",
            AMD,
            0x2,
            GraphicsKind::Discrete,
            None,
        ),
    ]);
    assert_eq!(devices.len(), 2);
    assert!(
        devices
            .iter()
            .all(|device| device.may_be_same_as.is_empty())
    );
}
