//! Whatever order the interfaces and the system list their adapters in, the devices are the
//! same; and two adapters known to differ are never one device.
//!
//! The test walks every set of up to three sightings out of a pool and of up to two system
//! listings out of a pool, each set in every order. Each entry of a pool says which adapter
//! it stands for where that is known (in the driver info of a sighting, in the name of a
//! listing); an entry that may stand for any adapter of its ids says so with a label that
//! begins with `?`.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{
    AdapterSighting, Backend, DeviceStatus, GraphicsDevice, GraphicsKind, Inventory, ListedAdapter,
    Memory,
};
use std::collections::BTreeSet;

/// `sighting`, standing for the adapter `label`.
fn seen(label: &str, mut sighting: AdapterSighting) -> AdapterSighting {
    sighting.driver_info = label.to_owned();
    sighting
}

/// Sightings of known and unknown adapters: cards at bus addresses, identical cards
/// without one, a bus address in upper case, a repeat with other content, software
/// renderers, built-in graphics, interfaces without device ids, and unknown ids at a bus
/// address of zeros.
fn sighting_pool() -> Vec<AdapterSighting> {
    let mut repeat = seen("X", nvidia(Backend::Dx12, Some("0000:01:00.0")));
    repeat.driver = "another driver".to_owned();
    vec![
        seen("X", nvidia(Backend::Vulkan, Some("0000:01:00.0"))),
        seen("?nv", nvidia(Backend::Vulkan, None)),
        seen("?nv", nvidia(Backend::Vulkan, None)),
        seen("X", nvidia(Backend::Dx12, Some("0000:01:00.0"))),
        repeat,
        seen("Y", nvidia(Backend::Dx12, Some("0000:02:00.0"))),
        seen("?nv", nvidia(Backend::Dx12, None)),
        seen("Z", nvidia(Backend::Vulkan, Some("0000:0A:00.0"))),
        seen("Z", nvidia(Backend::Dx12, Some("0000:0a:00.0"))),
        seen("W", warp()),
        seen("M", llvmpipe()),
        seen(
            "I",
            sighting(
                Backend::Vulkan,
                "Intel(R) Arc(TM) Graphics",
                INTEL,
                0x7D51,
                GraphicsKind::Integrated,
                None,
            ),
        ),
        seen(
            "?arc",
            sighting(
                Backend::Gl,
                "Intel(R) Arc(TM) Graphics",
                INTEL,
                0,
                GraphicsKind::Discrete,
                None,
            ),
        ),
        seen(
            "?nv",
            sighting(
                Backend::Gl,
                "NVIDIA GeForce RTX 4070",
                NVIDIA,
                0,
                GraphicsKind::Discrete,
                None,
            ),
        ),
        seen(
            "?",
            sighting(
                Backend::Vulkan,
                "Card",
                0,
                0,
                GraphicsKind::Discrete,
                Some("0000:00:00.0"),
            ),
        ),
    ]
}

/// A listing standing for the adapter `label`, which is also its name.
fn listed(
    label: &str,
    vendor_id: u32,
    device_id: u32,
    slot: Option<&str>,
    memory: Memory,
) -> ListedAdapter {
    listing(
        label,
        vendor_id,
        device_id,
        slot,
        memory,
        DeviceStatus::Working,
    )
}

/// Listings of the system: cards in slots, identical cards without one, a slot of zeros, a
/// slot in upper case, unknown ids, built-in graphics.
fn listing_pool() -> Vec<ListedAdapter> {
    let gib = |count: u64| Memory::ReportedByDriver { bytes: count * GIB };
    vec![
        listed("X", NVIDIA, 0x2786, Some("01:00.0"), gib(12)),
        listed("Y", NVIDIA, 0x2786, Some("02:00.0"), gib(8)),
        listed("?nv", NVIDIA, 0x2786, None, gib(12)),
        listed("?nv", NVIDIA, 0x2786, None, gib(12)),
        listed("?0", NVIDIA, 0x2786, Some("00:00.0"), gib(8)),
        listed("Z", NVIDIA, 0x2786, Some("0000:0A:00.0"), gib(16)),
        listed("?", 0, 0, None, Memory::Unknown),
        listed(
            "I",
            INTEL,
            0x7D51,
            Some("00:02.0"),
            Memory::ReportedByDriver { bytes: 128 << 20 },
        ),
    ]
}

/// Every set of at most `most` of `count` entries, as their positions.
fn subsets(count: usize, most: usize) -> Vec<Vec<usize>> {
    let mut all = vec![Vec::new()];
    for position in 0..count {
        let longer: Vec<Vec<usize>> = all
            .iter()
            .filter(|set| set.len() < most)
            .map(|set| {
                let mut longer = set.clone();
                longer.push(position);
                longer
            })
            .collect();
        all.extend(longer);
    }
    all
}

/// Every order of `items`.
fn orders(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for (at, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(at);
        for mut order in orders(&rest) {
            order.insert(0, *first);
            all.push(order);
        }
    }
    all
}

/// The devices of `inventory` without their ids, in an order of their own.
fn shape(inventory: &Inventory) -> Vec<String> {
    let plain = |device: &GraphicsDevice| {
        let mut copy = device.clone();
        copy.id.clear();
        copy.may_be_same_as.clear();
        format!("{copy:?}")
    };
    let mut devices: Vec<String> = inventory
        .graphics
        .iter()
        .map(|device| {
            let mut twins: Vec<String> = device
                .may_be_same_as
                .iter()
                .filter_map(|id| inventory.graphics_device(id))
                .map(plain)
                .collect();
            twins.sort();
            format!("{} may be {twins:?}", plain(device))
        })
        .collect();
    devices.sort();
    devices
}

/// The labels of the entries that make up `device`.
fn labels(device: &GraphicsDevice) -> Vec<String> {
    let mut labels: Vec<String> = device
        .routes
        .iter()
        .map(|route| route.driver_info.clone())
        .collect();
    labels.extend(
        device
            .listed_by_system
            .iter()
            .map(|listed| listed.name.clone()),
    );
    labels
}

/// What holds for one inventory, whatever the order.
fn check(
    inventory: &Inventory,
    sightings: &[AdapterSighting],
    listings: &[ListedAdapter],
) -> Result<(), String> {
    let mut found = BTreeSet::new();
    for device in &inventory.graphics {
        let labels = labels(device);
        let known: BTreeSet<&String> = labels
            .iter()
            .filter(|label| !label.starts_with('?'))
            .collect();
        if known.len() > 1 {
            return Err(format!("{} joins the adapters {known:?}", device.id));
        }
        let mut backends: Vec<Backend> = device.routes.iter().map(|route| route.backend).collect();
        backends.sort();
        backends.dedup();
        if backends.len() != device.routes.len() {
            return Err(format!("{} has two routes of one interface", device.id));
        }
        if device.kind == GraphicsKind::Software {
            if device.listed_by_system.is_some() {
                return Err(format!("the software renderer {} is listed", device.id));
            }
            for twin in &device.may_be_same_as {
                let twin = inventory.graphics_device(twin).unwrap();
                if twin.kind != GraphicsKind::Software {
                    return Err(format!(
                        "the software renderer {} may be {}",
                        device.id, twin.id
                    ));
                }
            }
        }
        found.extend(labels);
    }
    let given: BTreeSet<String> = sightings
        .iter()
        .map(|sighting| sighting.driver_info.clone())
        .chain(listings.iter().map(|listed| listed.name.clone()))
        .collect();
    if found != given {
        return Err(format!("entries lost: given {given:?}, found {found:?}"));
    }
    Ok(())
}

/// The sets of entries are walked in this many parts, which the test harness runs side by
/// side.
const PARTS: usize = 6;

#[test]
fn the_devices_do_not_depend_on_the_order_part_1_of_6() {
    walk_part(0);
}

#[test]
fn the_devices_do_not_depend_on_the_order_part_2_of_6() {
    walk_part(1);
}

#[test]
fn the_devices_do_not_depend_on_the_order_part_3_of_6() {
    walk_part(2);
}

#[test]
fn the_devices_do_not_depend_on_the_order_part_4_of_6() {
    walk_part(3);
}

#[test]
fn the_devices_do_not_depend_on_the_order_part_5_of_6() {
    walk_part(4);
}

#[test]
fn the_devices_do_not_depend_on_the_order_part_6_of_6() {
    walk_part(5);
}

/// Walks every set of entries whose number leaves `part` when divided by [`PARTS`]: each
/// in every order, and known adapters never joined.
fn walk_part(part: usize) {
    let (sightings, listings) = (sighting_pool(), listing_pool());
    let mut scenarios = 0;
    let mut runs = 0;
    let mut failures = Vec::new();
    let sets = subsets(sightings.len(), 3)
        .into_iter()
        .flat_map(|chosen| {
            subsets(listings.len(), 2)
                .into_iter()
                .map(move |chosen_listings| (chosen.clone(), chosen_listings))
        })
        .enumerate()
        .filter(|(number, _)| number % PARTS == part);
    for (_, (chosen, chosen_listings)) in sets {
        {
            scenarios += 1;
            // The first inventory of the set and its shape.
            let mut first: Option<(Inventory, Vec<String>)> = None;
            // Every order of the sightings with the listings as given, and every order of
            // the listings with the sightings as given.
            let both: Vec<(Vec<usize>, Vec<usize>)> = orders(&chosen)
                .into_iter()
                .map(|order| (order, chosen_listings.clone()))
                .chain(
                    orders(&chosen_listings)
                        .into_iter()
                        .skip(1)
                        .map(|listing_order| (chosen.clone(), listing_order)),
                )
                .collect();
            'orders: for (order, listing_order) in both {
                {
                    runs += 1;
                    let given: Vec<AdapterSighting> =
                        order.iter().map(|&at| sightings[at].clone()).collect();
                    let given_listings: Vec<ListedAdapter> = listing_order
                        .iter()
                        .map(|&at| listings[at].clone())
                        .collect();
                    let inventory = inventory_with_listings(
                        Some(Os::Windows),
                        given.clone(),
                        given_listings.clone(),
                        vec![],
                    );
                    if let Err(error) = check(&inventory, &given, &given_listings) {
                        failures.push(format!("{order:?} {listing_order:?}: {error}"));
                        break 'orders;
                    }
                    match &first {
                        None => {
                            let shape = shape(&inventory);
                            first = Some((inventory, shape));
                        }
                        // An equal inventory has the same shape; only another one has to be
                        // taken apart, which costs far more than the comparison.
                        Some((same, _)) if *same == inventory => {}
                        Some((_, first)) => {
                            let shape = shape(&inventory);
                            if *first != shape {
                                failures.push(format!(
                                    "{order:?} {listing_order:?}: another result than the \
                                     first order:\n{first:#?}\n{shape:#?}"
                                ));
                                break 'orders;
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("{scenarios} sets of entries, {runs} orders");
    assert!(
        failures.is_empty(),
        "{} of {scenarios} sets fail; the first ten:\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
