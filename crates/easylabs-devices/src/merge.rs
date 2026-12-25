//! Putting the findings of all probes together into one [`Inventory`].
//!
//! The same graphics adapter is usually seen through several interfaces (Vulkan,
//! Direct3D 12 and OpenGL on Windows), one interface may list it more than once, and the
//! operating system lists it once more apart from the interfaces. Every value is checked
//! first ([`crate::plausible`]); then this module decides which entries are one adapter.
//!
//! # When two entries are the same adapter
//!
//! Evidence, strongest first:
//!
//! 1. **The bus address** (`domain:bus:device.function`, compared in one spelling, in lower
//!    case; a slot without a domain is compared on bus, device and function). Two entries
//!    at the same known address are one adapter if their vendor and device ids do not
//!    disagree. Two entries at different known addresses are two adapters, whatever else
//!    they share.
//! 2. **The vendor and device id**, both known: entries of one interface or of the system
//!    listing are paired with the devices of that id only where the counts agree and every
//!    way to pair them one to one gives the same result; else they stay apart.
//! 3. **The name**, only for an interface that reports no device id (OpenGL on Windows):
//!    the one device of the same vendor, name and kind, where exactly one device and one
//!    sighting carry that name. A name never decides what a device is.
//!
//! Unknown values are no evidence: a vendor or device id of 0, an empty bus address and
//! one of only zeros neither join two entries nor tell them apart. A software renderer is
//! never the same as a piece of hardware. Where the evidence disagrees, the entries stay
//! apart. Two different adapters are never merged: where the evidence does not settle it,
//! the entries stay apart and each names the others it may be
//! ([`GraphicsDevice::may_be_same_as`]); that is decided once everything is merged. The
//! result does not depend on the order in which the probes, the interfaces or the system
//! listed their entries; only the ids `gpu0`, `gpu1`, ... follow that order.
//!
//! An adapter that the system lists and no interface reached stays a device without
//! routes: found, and not usable.

use crate::model::{
    Backend, Capabilities, Cpu, DeviceStatus, GraphicsDevice, GraphicsKind,
    INVENTORY_SCHEMA_VERSION, Inventory, Memory, Pairing, ProbeKind, ProbeReport, Route,
    SystemListing, SystemMemory, SystemPart, Undetermined, Vendor,
};
use crate::plausible;
use crate::probe::{AdapterSighting, Findings, ListedAdapter};
use easylabs_components::{Arch, Os};
use std::collections::BTreeSet;

/// The order in which interfaces are merged, so that device ids do not depend on which
/// probe answered first.
const BACKEND_ORDER: [Backend; 4] = [Backend::Vulkan, Backend::Metal, Backend::Dx12, Backend::Gl];

/// Builds an inventory from the findings of each probe and the reports about the probes.
///
/// `findings` pairs each probe with what it found; the processor details and the memory
/// of earlier probes win over later ones, and empty fields are filled from later ones.
/// The graphics adapters the operating system lists join the adapters the interfaces
/// reached as [`add_listings`] describes.
pub fn assemble(
    os: Option<Os>,
    arch: Option<Arch>,
    findings: Vec<(ProbeKind, Findings)>,
    probes: Vec<ProbeReport>,
) -> Inventory {
    let mut cpu = Cpu::default();
    let mut memory = SystemMemory::default();
    let mut memory_from: Vec<ProbeKind> = Vec::new();
    let mut sightings = Vec::new();
    let mut accelerators = Vec::new();
    let mut listings = Vec::new();
    let mut undetermined: Vec<Undetermined> = Vec::new();
    let mark = |undetermined: &mut Vec<Undetermined>, probe, part| {
        let entry = Undetermined { probe, part };
        if !undetermined.contains(&entry) {
            undetermined.push(entry);
        }
    };
    for (probe, found) in findings {
        // Every value of a probe is checked before it counts.
        let found = plausible::findings(found);
        if let Some(found_cpu) = found.cpu {
            cpu.fill_from(found_cpu);
        }
        if let Some(found_memory) = found.memory {
            memory_from.push(probe);
            if memory.total == Memory::Unknown {
                memory.total = found_memory.total;
            }
            if memory.available == Memory::Unknown {
                memory.available = found_memory.available;
            }
        }
        sightings.extend(found.adapters);
        accelerators.extend(found.accelerators);
        listings.extend(found.listed_adapters);
        for part in found.undetermined {
            mark(&mut undetermined, probe, part);
        }
    }
    // What one probe could not tell another one may have told.
    if memory.total != Memory::Unknown {
        undetermined.retain(|entry| entry.part != SystemPart::MainMemory);
    }
    // Values of different probes may contradict each other too.
    let checked = plausible::memory(memory);
    if checked != memory {
        for &probe in &memory_from {
            mark(&mut undetermined, probe, SystemPart::MainMemory);
        }
    }
    let memory = checked;
    let mut cpu = plausible::cpu(cpu);
    cpu.instruction_sets.checked.sort();
    cpu.instruction_sets.present.sort();

    Inventory {
        schema_version: INVENTORY_SCHEMA_VERSION,
        os,
        arch,
        cpu,
        memory,
        graphics: group(sightings, listings),
        accelerators: accelerators
            .into_iter()
            .enumerate()
            .map(|(index, sighting)| sighting.into_accelerator(format!("acc{index}")))
            .collect(),
        probes,
        undetermined,
    }
}

/// Groups sightings of the same adapter into one device with one route per interface.
///
/// The interfaces are taken one after the other in a fixed order (Vulkan, Metal,
/// Direct3D 12, OpenGL), each in the order it listed its adapters. A sighting joins a
/// device only on evidence:
///
/// 1. Sightings of one interface with the same vendor, device id and known bus address
///    are the same adapter listed twice and are kept once, whichever came first; what
///    they say differently is unknown.
/// 2. The same known bus address, with vendor and device ids that do not disagree, where
///    the sighting has exactly one such device and the device exactly one such sighting:
///    the same adapter ([`Pairing::PciBus`]).
/// 3. The same known vendor and the same known device id: the devices of that id that
///    the interface has not reached yet are paired with its sightings of that id
///    ([`Pairing::Order`]), but only if the interface lists exactly as many and every way
///    to pair them one to one, without bus addresses that disagree, gives the same pairs
///    of a device and a sighting; then it does not matter which goes with which.
/// 4. A device id of 0 on one side (OpenGL on Windows): the one device of the same known
///    vendor and name ([`Pairing::Name`]), but only if exactly one device and exactly one
///    sighting of the interface carry that name, the kinds agree and the bus addresses do
///    not disagree.
///
/// Every other sighting becomes a device of its own. Where two devices may still be the
/// same adapter, judged on everything learned about them once all interfaces are merged,
/// both name each other in [`GraphicsDevice::may_be_same_as`]: in doubt a device is listed
/// twice and marked, never merged with another adapter.
pub fn group_adapters(sightings: Vec<AdapterSighting>) -> Vec<GraphicsDevice> {
    group(sightings, Vec::new())
}

/// [`group_adapters`], then [`add_listings`], then the marks of devices that may be one.
/// Every sighting and listing is checked first ([`plausible`]).
fn group(sightings: Vec<AdapterSighting>, listings: Vec<ListedAdapter>) -> Vec<GraphicsDevice> {
    let sightings: Vec<AdapterSighting> = sightings.into_iter().map(plausible::sighting).collect();
    let listings: Vec<ListedAdapter> = listings.into_iter().map(plausible::listing).collect();
    let mut devices: Vec<GraphicsDevice> = Vec::new();
    for backend in BACKEND_ORDER {
        let listed: Vec<AdapterSighting> = sightings
            .iter()
            .filter(|sighting| sighting.backend == backend)
            .cloned()
            .collect();
        add_interface(&mut devices, without_repeats(listed));
    }
    add_listings(&mut devices, listings);
    mark_possible_twins(&mut devices);
    devices
}

/// Adds the graphics adapters the operating system lists to the devices the interfaces
/// reached. A listing joins a device only on evidence, and each device takes at most one
/// listing. The rule does not depend on the order of the listings or of the devices:
///
/// 1. A listing that repeats another (same kind of list, ids and known slot) is the same
///    adapter listed twice and is kept once, whichever came first; what they say
///    differently (name, state, memory) is unknown.
/// 2. **The slot.** The same PCI slot as the bus address of a device, with vendor and
///    device ids that do not disagree. A slot without a domain (Windows) is compared on
///    bus, device and function. It joins only where the listing has exactly one such
///    device and the device exactly one such listing.
/// 3. **The ids.** The same known vendor and device id, where the listings of that id and
///    the devices of that id without a listing are equally many and every way to pair
///    them one to one, without a slot that disagrees with a bus address, gives the same
///    pairs of a device and a listing, compared on everything they hold: then it does not
///    matter which goes with which. Groups of more than [`MAX_PAIRED`] are not paired.
///
/// A software renderer is never an adapter the system lists: no listing joins one.
///
/// Every other listing becomes a device of its own without routes: the system has it,
/// and no interface reached it. Such a device is of kind [`GraphicsKind::Other`] and has
/// unknown memory: nothing reported whether it has memory of its own. Where it may be
/// a device an interface reached, both say so ([`GraphicsDevice::may_be_same_as`]).
///
/// A listing gives a device what it did not know: slot, vendor and device id. Its
/// dedicated memory becomes the memory of the device only for a card of its own
/// ([`GraphicsKind::Discrete`]): built-in graphics report a share of the main memory there.
fn add_listings(devices: &mut Vec<GraphicsDevice>, listings: Vec<ListedAdapter>) {
    let listings = once_each(
        listings,
        |one, other| {
            one.pci_bus_id.is_some()
                && one.found_by == other.found_by
                && one.vendor_id == other.vendor_id
                && one.device_id == other.device_id
                && one.pci_bus_id == other.pci_bus_id
        },
        |one, other| ListedAdapter {
            name: same_or(one.name, other.name, String::new()),
            status: same_or(one.status, other.status, DeviceStatus::Unknown),
            dedicated_memory: same_or(
                one.dedicated_memory,
                other.dedicated_memory,
                Memory::Unknown,
            ),
            ..one
        },
    );
    let mut target: Vec<Option<usize>> = vec![None; listings.len()];
    let hardware = |index: usize| devices[index].kind != GraphicsKind::Software;

    // 2. The slot, where listing and device name only each other.
    let slot_candidates: Vec<Vec<usize>> = listings
        .iter()
        .map(|listing| match &listing.pci_bus_id {
            None => Vec::new(),
            Some(slot) => (0..devices.len())
                .filter(|&index| {
                    let device = &devices[index];
                    hardware(index)
                        && device.listed_by_system.is_none()
                        && device
                            .pci_bus_id
                            .as_deref()
                            .is_some_and(|bus| same_slot(slot, bus) == Some(true))
                        && ids_may_agree(device.vendor_id, listing.vendor_id)
                        && ids_may_agree(device.device_id, listing.device_id)
                })
                .collect(),
        })
        .collect();
    for (position, candidates) in slot_candidates.iter().enumerate() {
        if let [index] = candidates[..] {
            let rivals = slot_candidates
                .iter()
                .filter(|others| others.contains(&index))
                .count();
            if rivals == 1 {
                target[position] = Some(index);
            }
        }
    }

    // 3. The ids, where it cannot matter which listing goes with which device.
    let keys: BTreeSet<(u32, u32)> = listings
        .iter()
        .enumerate()
        .filter(|&(position, listing)| {
            target[position].is_none() && listing.vendor_id != 0 && listing.device_id != 0
        })
        .map(|(_, listing)| (listing.vendor_id, listing.device_id))
        .collect();
    for (vendor_id, device_id) in keys {
        let group: Vec<usize> = (0..listings.len())
            .filter(|&position| {
                target[position].is_none()
                    && listings[position].vendor_id == vendor_id
                    && listings[position].device_id == device_id
            })
            .collect();
        let candidates: Vec<usize> = (0..devices.len())
            .filter(|&index| {
                hardware(index)
                    && devices[index].vendor_id == vendor_id
                    && devices[index].device_id == device_id
                    && devices[index].listed_by_system.is_none()
                    && !target.contains(&Some(index))
            })
            .collect();
        let fits = |position: usize, index: usize| match (
            &listings[position].pci_bus_id,
            &devices[index].pci_bus_id,
        ) {
            (Some(slot), Some(bus)) => same_slot(slot, bus) != Some(false),
            _ => true,
        };
        let entry = |position: usize| format!("{:?}", listings[position]);
        let device = |index: usize| written(&devices[index]);
        if let Some(pairs) = only_pairing(&group, &candidates, fits, entry, device) {
            for (position, index) in pairs {
                target[position] = Some(index);
            }
        }
    }

    for (listing, chosen) in listings.into_iter().zip(target) {
        let full_bus = listing
            .pci_bus_id
            .as_deref()
            .filter(|slot| slot.matches(':').count() >= 2)
            .and_then(bus_address);
        let listed = SystemListing {
            name: listing.name.clone(),
            status: listing.status,
            dedicated_memory: listing.dedicated_memory,
            found_by: listing.found_by,
            pci_slot: listing.pci_bus_id.clone(),
        };
        match chosen.and_then(|index| devices.get_mut(index)) {
            Some(device) => {
                if device.pci_bus_id.is_none() {
                    device.pci_bus_id = full_bus;
                }
                if device.vendor_id == 0 {
                    device.vendor_id = listing.vendor_id;
                    device.vendor = Vendor::from_id(listing.vendor_id);
                }
                if device.device_id == 0 {
                    device.device_id = listing.device_id;
                }
                if device.memory == Memory::Unknown && device.kind == GraphicsKind::Discrete {
                    device.memory = listing.dedicated_memory;
                }
                device.listed_by_system = Some(listed);
            }
            None => devices.push(GraphicsDevice {
                id: format!("gpu{}", devices.len()),
                name: listing.name,
                vendor: Vendor::from_id(listing.vendor_id),
                vendor_id: listing.vendor_id,
                device_id: listing.device_id,
                kind: GraphicsKind::Other,
                pci_bus_id: full_bus,
                memory: Memory::Unknown,
                routes: Vec::new(),
                may_be_same_as: Vec::new(),
                listed_by_system: Some(listed),
            }),
        }
    }
}

/// The most listings of one id that [`add_listings`] pairs with devices; a larger group is
/// left apart, so that the work stays small (6! ways to pair).
const MAX_PAIRED: usize = 6;

/// The pairing of each entry of `group` with one device of `candidates`, where `fits`
/// holds for every pair, if it does not matter which goes with which: every such pairing
/// gives the same pairs of a device and an entry, compared on everything they hold
/// (`entry` and `device` write that down). Of those pairings the one is taken that gives
/// the devices, in their order, entries in the order of what they hold, so that the answer
/// does not depend on the order of `group` or `candidates`.
///
/// `None` where the counts differ, no such pairing exists, two pairings give different
/// pairs, or the group is larger than [`MAX_PAIRED`].
fn only_pairing(
    group: &[usize],
    candidates: &[usize],
    fits: impl Fn(usize, usize) -> bool,
    entry: impl Fn(usize) -> String,
    device: impl Fn(usize) -> String,
) -> Option<Vec<(usize, usize)>> {
    let count = group.len();
    if count == 0 || count != candidates.len() || count > MAX_PAIRED {
        return None;
    }
    let entries: Vec<String> = group.iter().map(|&position| entry(position)).collect();
    let devices: Vec<String> = candidates.iter().map(|&index| device(index)).collect();
    // Each pairing: for the device `candidates[k]`, the entry `group[order[k]]`.
    let mut outcome: Option<Vec<(&str, &str)>> = None;
    let mut chosen: Option<Vec<usize>> = None;
    let mut differs = false;
    let mut each = |order: &[usize]| {
        let valid = order
            .iter()
            .enumerate()
            .all(|(k, &at)| fits(group[at], candidates[k]));
        if differs || !valid {
            return;
        }
        let mut pairs: Vec<(&str, &str)> = order
            .iter()
            .enumerate()
            .map(|(k, &at)| (devices[k].as_str(), entries[at].as_str()))
            .collect();
        pairs.sort_unstable();
        match &outcome {
            None => outcome = Some(pairs),
            Some(first) if *first != pairs => {
                differs = true;
                return;
            }
            Some(_) => {}
        }
        let held = |order: &[usize]| {
            order
                .iter()
                .map(|&at| entries[at].as_str())
                .collect::<Vec<_>>()
        };
        if chosen
            .as_deref()
            .is_none_or(|best| held(order) < held(best))
        {
            chosen = Some(order.to_vec());
        }
    };
    permutations(&mut (0..count).collect::<Vec<_>>(), 0, &mut each);
    if differs {
        return None;
    }
    chosen.map(|order| {
        order
            .iter()
            .enumerate()
            .map(|(k, &at)| (group[at], candidates[k]))
            .collect()
    })
}

/// Everything a device holds, written down, without its id and its marks of possible
/// twins: two devices written the same are interchangeable for [`only_pairing`].
fn written(device: &GraphicsDevice) -> String {
    let mut copy = device.clone();
    copy.id.clear();
    copy.may_be_same_as.clear();
    format!("{copy:?}")
}

/// Calls `each` with every order of `items[from..]` after `items[..from]`.
fn permutations(items: &mut Vec<usize>, from: usize, each: &mut impl FnMut(&[usize])) {
    if from + 1 >= items.len() {
        each(items);
        return;
    }
    for at in from..items.len() {
        items.swap(from, at);
        permutations(items, from + 1, each);
        items.swap(from, at);
    }
}

/// Whether the slot `listed` of a system listing names the bus address `seen`: `None`
/// where one of them is no bus address that can be compared. A slot without a domain is
/// compared on bus, device and function.
fn same_slot(listed: &str, seen: &str) -> Option<bool> {
    let with_domain = listed.matches(':').count() >= 2;
    let listed = bus_address(listed).filter(|bus| is_canonical(bus))?;
    let seen = bus_address(seen).filter(|bus| is_canonical(bus))?;
    Some(if with_domain {
        listed == seen
    } else {
        listed.get(5..) == seen.get(5..)
    })
}

/// Whether `bus` is a bus address that [`bus_address`] understood and wrote as
/// `0000:00:00.0`. A text it kept as it was is none, even if it looks like one.
pub(crate) fn is_canonical(bus: &str) -> bool {
    understood(bus).as_deref() == Some(bus)
}

/// `text` as a bus address in lower case. `domain:bus:device.function` in hexadecimal
/// (the domain may be left out and is then 0) is written as `0000:00:00.0`; any other
/// spelling is kept, trimmed and in lower case. An empty address and one without any digit
/// other than 0 name no adapter and give `None`.
pub(crate) fn bus_address(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    if !text.chars().any(|c| c.is_ascii_hexdigit() && c != '0') {
        return None;
    }
    Some(understood(&text).unwrap_or(text))
}

/// `text` written as `0000:00:00.0`, if it is `domain:bus:device.function` or
/// `bus:device.function` in hexadecimal, each number in its range.
fn understood(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let number = |part: &str, max: u32| {
        (!part.is_empty() && part.len() <= 8)
            .then(|| u32::from_str_radix(part, 16).ok())
            .flatten()
            .filter(|value| *value <= max)
    };
    let (rest, function) = text.rsplit_once('.')?;
    let parts: Vec<&str> = rest.split(':').collect();
    let (domain, bus, device) = match parts[..] {
        [domain, bus, device] => (number(domain, 0xFFFF)?, bus, device),
        [bus, device] => (0, bus, device),
        _ => return None,
    };
    Some(format!(
        "{domain:04x}:{:02x}:{:02x}.{:x}",
        number(bus, 0xFF)?,
        number(device, 0x1F)?,
        number(function, 0x7)?
    ))
}

/// `listed` without sightings that repeat another: same vendor, device id and known bus
/// address. A bus address names one adapter, so the repeat is the same adapter; what the
/// repeats say differently is unknown (a name, a driver, the kind, the memory), and of
/// what it offers each value is the lesser one.
fn without_repeats(listed: Vec<AdapterSighting>) -> Vec<AdapterSighting> {
    once_each(
        listed,
        |one, other| {
            one.pci_bus_id.is_some()
                && one.vendor_id == other.vendor_id
                && one.device_id == other.device_id
                && one.pci_bus_id == other.pci_bus_id
        },
        |one, other| AdapterSighting {
            name: same_or(one.name, other.name, String::new()),
            kind: same_or(one.kind, other.kind, GraphicsKind::Other),
            driver: same_or(one.driver, other.driver, String::new()),
            driver_info: same_or(one.driver_info, other.driver_info, String::new()),
            capabilities: lesser(one.capabilities, other.capabilities),
            memory: same_or(one.memory, other.memory, Memory::Unknown),
            ..one
        },
    )
}

/// `entries` with each set of entries that `repeats` holds for made one by `merge`, at the
/// place of the first. `merge` keeps what both say alike and makes unknown what they say
/// differently, so that it does not matter which came first: entries that hold the same
/// are one, entries that contradict each other are one with the contradicting values
/// unknown.
fn once_each<T>(
    entries: Vec<T>,
    repeats: impl Fn(&T, &T) -> bool,
    merge: impl Fn(T, T) -> T,
) -> Vec<T> {
    let mut kept: Vec<T> = Vec::with_capacity(entries.len());
    for entry in entries {
        match kept.iter().position(|earlier| repeats(&entry, earlier)) {
            Some(at) => {
                let earlier = kept.remove(at);
                kept.insert(at, merge(earlier, entry));
            }
            None => kept.push(entry),
        }
    }
    kept
}

/// `one` where both are the same, `unknown` where they differ.
fn same_or<T: PartialEq>(one: T, other: T, unknown: T) -> T {
    if one == other { one } else { unknown }
}

/// What two reports of one adapter's offer agree on: each switch only where both say it
/// is on, each bound the lesser.
fn lesser(one: Capabilities, other: Capabilities) -> Capabilities {
    Capabilities {
        compute_shaders: one.compute_shaders && other.compute_shaders,
        shader_f16: one.shader_f16 && other.shader_f16,
        shader_f64: one.shader_f64 && other.shader_f64,
        shader_int64: one.shader_int64 && other.shader_int64,
        subgroups: one.subgroups && other.subgroups,
        timestamp_query: one.timestamp_query && other.timestamp_query,
        max_storage_buffers_per_shader_stage: one
            .max_storage_buffers_per_shader_stage
            .min(other.max_storage_buffers_per_shader_stage),
        max_storage_buffer_binding_size: one
            .max_storage_buffer_binding_size
            .min(other.max_storage_buffer_binding_size),
        max_buffer_size: one.max_buffer_size.min(other.max_buffer_size),
        max_compute_invocations_per_workgroup: one
            .max_compute_invocations_per_workgroup
            .min(other.max_compute_invocations_per_workgroup),
        max_compute_workgroup_storage_size: one
            .max_compute_workgroup_storage_size
            .min(other.max_compute_workgroup_storage_size),
    }
}

/// Adds the sightings of one interface to `devices`.
fn add_interface(devices: &mut Vec<GraphicsDevice>, listed: Vec<AdapterSighting>) {
    let mut target: Vec<Option<(usize, Pairing)>> = vec![None; listed.len()];
    let free = |devices: &[GraphicsDevice], index: usize, backend: Backend| {
        devices
            .get(index)
            .is_some_and(|device| device.route(backend).is_none())
    };
    let taken = |target: &[Option<(usize, Pairing)>], index: usize| {
        target
            .iter()
            .any(|chosen| chosen.is_some_and(|(device, _)| device == index))
    };

    // 2. The bus address, where sighting and device name only each other.
    let bus_candidates: Vec<Vec<usize>> = listed
        .iter()
        .map(|sighting| match &sighting.pci_bus_id {
            None => Vec::new(),
            Some(bus) => (0..devices.len())
                .filter(|&index| {
                    let device = &devices[index];
                    device.pci_bus_id.as_ref() == Some(bus)
                        && both_software_or_neither(device.kind, sighting.kind)
                        && ids_may_agree(device.vendor_id, sighting.vendor_id)
                        && ids_may_agree(device.device_id, sighting.device_id)
                        && free(devices, index, sighting.backend)
                })
                .collect(),
        })
        .collect();
    for (position, candidates) in bus_candidates.iter().enumerate() {
        if let [index] = candidates[..] {
            let rivals = bus_candidates
                .iter()
                .filter(|others| others.contains(&index))
                .count();
            if rivals == 1 {
                target[position] = Some((index, Pairing::PciBus));
            }
        }
    }

    // 3. The device id, where the counts agree and it does not matter which goes with
    //    which.
    let keys: BTreeSet<(u32, u32)> = listed
        .iter()
        .enumerate()
        .filter(|&(position, sighting)| {
            target[position].is_none() && sighting.vendor_id != 0 && sighting.device_id != 0
        })
        .map(|(_, sighting)| (sighting.vendor_id, sighting.device_id))
        .collect();
    for (vendor_id, device_id) in keys {
        let group: Vec<usize> = (0..listed.len())
            .filter(|&position| {
                target[position].is_none()
                    && listed[position].vendor_id == vendor_id
                    && listed[position].device_id == device_id
            })
            .collect();
        let backend = listed[group[0]].backend;
        let candidates: Vec<usize> = (0..devices.len())
            .filter(|&index| {
                devices[index].vendor_id == vendor_id
                    && devices[index].device_id == device_id
                    && free(devices, index, backend)
                    && !taken(&target, index)
            })
            .collect();
        let fits = |position: usize, index: usize| {
            let sighting = &listed[position];
            both_software_or_neither(devices[index].kind, sighting.kind)
                && !buses_disagree(&devices[index].pci_bus_id, &sighting.pci_bus_id)
        };
        let entry = |position: usize| format!("{:?}", listed[position]);
        let device = |index: usize| written(&devices[index]);
        if let Some(pairs) = only_pairing(&group, &candidates, fits, entry, device) {
            for (position, index) in pairs {
                target[position] = Some((index, Pairing::Order));
            }
        }
    }

    // 4. The name, where the device id is unknown on one side.
    for (position, sighting) in listed.iter().enumerate() {
        // A vendor id of 0 is unknown: it is no maker that two sightings could share.
        if target[position].is_some() || sighting.vendor_id == 0 {
            continue;
        }
        let same_name =
            |vendor_id: u32, name: &str| vendor_id == sighting.vendor_id && name == sighting.name;
        let named: Vec<usize> = (0..devices.len())
            .filter(|&index| same_name(devices[index].vendor_id, &devices[index].name))
            .collect();
        let rivals = listed
            .iter()
            .filter(|other| same_name(other.vendor_id, &other.name))
            .count();
        let [index] = named[..] else {
            continue;
        };
        let device = &devices[index];
        let one_id_unknown = device.device_id == 0 || sighting.device_id == 0;
        if rivals == 1
            && one_id_unknown
            && device.kind == sighting.kind
            && !buses_disagree(&device.pci_bus_id, &sighting.pci_bus_id)
            && free(devices, index, sighting.backend)
            && !taken(&target, index)
        {
            target[position] = Some((index, Pairing::Name));
        }
    }

    for (sighting, chosen) in listed.into_iter().zip(target) {
        match chosen.and_then(|(index, pairing)| Some((devices.get_mut(index)?, pairing))) {
            Some((device, pairing)) => {
                if device.pci_bus_id.is_none() {
                    device.pci_bus_id.clone_from(&sighting.pci_bus_id);
                }
                if device.vendor_id == 0 {
                    device.vendor_id = sighting.vendor_id;
                    device.vendor = Vendor::from_id(sighting.vendor_id);
                }
                if device.device_id == 0 {
                    device.device_id = sighting.device_id;
                }
                if device.memory == Memory::Unknown {
                    device.memory = sighting.memory;
                }
                device.routes.push(route(&sighting, pairing));
            }
            None => add_device(devices, &sighting),
        }
    }
}

/// Adds `sighting` as a device of its own.
fn add_device(devices: &mut Vec<GraphicsDevice>, sighting: &AdapterSighting) {
    devices.push(GraphicsDevice {
        id: format!("gpu{}", devices.len()),
        name: sighting.name.clone(),
        vendor: Vendor::from_id(sighting.vendor_id),
        vendor_id: sighting.vendor_id,
        device_id: sighting.device_id,
        kind: sighting.kind,
        pci_bus_id: sighting.pci_bus_id.clone(),
        memory: sighting.memory,
        routes: vec![route(sighting, Pairing::First)],
        may_be_same_as: Vec::new(),
        listed_by_system: None,
    });
}

/// Fills [`GraphicsDevice::may_be_same_as`] of every device from what is known about the
/// devices once all interfaces are merged, so that an address or id learned through a
/// later interface counts.
fn mark_possible_twins(devices: &mut [GraphicsDevice]) {
    let twins: Vec<Vec<String>> = devices
        .iter()
        .map(|device| {
            devices
                .iter()
                .filter(|other| other.id != device.id && may_be_same(device, other))
                .map(|other| other.id.clone())
                .collect()
        })
        .collect();
    for (device, twins) in devices.iter_mut().zip(twins) {
        device.may_be_same_as = twins;
    }
}

/// Whether the devices `one` and `other` may show the same adapter although they were not
/// merged: nothing known about both tells them apart. Two devices that the operating
/// system lists each on its own are two adapters, and a software renderer is never the
/// same as an adapter that is not one.
fn may_be_same(one: &GraphicsDevice, other: &GraphicsDevice) -> bool {
    if !both_software_or_neither(one.kind, other.kind)
        || !ids_may_agree(one.vendor_id, other.vendor_id)
        || buses_disagree(&one.pci_bus_id, &other.pci_bus_id)
        || (one.listed_by_system.is_some() && other.listed_by_system.is_some())
        || slot_disagrees(one, other)
        || slot_disagrees(other, one)
    {
        return false;
    }
    if one.device_id != 0 && other.device_id != 0 {
        return one.device_id == other.device_id;
    }
    // Without a device id on one side, the kind tells them apart, unless the names are the
    // same: drivers of different interfaces may give the same adapter different kinds.
    one.kind == other.kind
        || one.kind == GraphicsKind::Other
        || other.kind == GraphicsKind::Other
        || one.name == other.name
}

/// Whether the system lists `listed` in a slot that is known and is not the known bus
/// address of `other`.
fn slot_disagrees(listed: &GraphicsDevice, other: &GraphicsDevice) -> bool {
    let slot = listed
        .listed_by_system
        .as_ref()
        .and_then(|listing| listing.pci_slot.as_deref());
    match (slot, other.pci_bus_id.as_deref()) {
        (Some(slot), Some(bus)) => same_slot(slot, bus) == Some(false),
        _ => false,
    }
}

/// Whether two vendor or device ids may belong to the same adapter: equal, or unknown (0)
/// on one side.
fn ids_may_agree(one: u32, other: u32) -> bool {
    one == other || one == 0 || other == 0
}

/// Whether two bus addresses are both known and differ: then the adapters differ.
fn buses_disagree(one: &Option<String>, other: &Option<String>) -> bool {
    matches!((one, other), (Some(one), Some(other)) if one != other)
}

/// The route a sighting stands for.
fn route(sighting: &AdapterSighting, pairing: Pairing) -> Route {
    Route {
        backend: sighting.backend,
        driver: sighting.driver.clone(),
        driver_info: sighting.driver_info.clone(),
        capabilities: sighting.capabilities,
        pairing,
    }
}

/// Whether two kinds may belong to one adapter: a software renderer is never a piece of
/// hardware, and hardware is never a software renderer.
fn both_software_or_neither(one: GraphicsKind, other: GraphicsKind) -> bool {
    (one == GraphicsKind::Software) == (other == GraphicsKind::Software)
}
