//! The one place where what a probe reports is checked before it counts.
//!
//! **Rule.** Every number and every text a probe reports goes through this module before
//! it reaches an inventory: its range, its agreement with the other fields (free memory
//! above the total, more physical cores than logical processors), its characters. A value
//! that does not pass is unknown, and unknown is never enough and never fits. A list
//! longer than any computer holds is not trusted at all: its entries are dropped and its
//! part is undetermined, so that the result does not depend on which entries came first.
//! Every text goes through the one cleaning of this crate ([`clean_name`]).
//!
//! **Lists.** Every list of a probe answer (the lists of the Windows answer, the folders
//! and devices of the Linux system files, the lists of any findings) is read by one bounded
//! reader, [`read_list`]. It gives a [`Listed`], whose entries cannot be had without its
//! verdict: whole, in part, unknown or overfull. A list that is not whole leaves its part
//! undetermined; nothing of an overfull list is read.
//!
//! **Repeats.** The result never depends on the order of the entries or lines of an
//! answer. An entry or a line given twice with the same content is one; given twice with
//! contradicting content, each contradicting value is unknown ([`agreed`]).
//!
//! [`crate::assemble`] runs the findings of every probe through [`findings`], and
//! [`crate::group_adapters`] runs its sightings through [`sighting`], so no value of a probe
//! reaches an inventory unchecked, whichever probe gave it.

use crate::error::clean_name;
use crate::merge::bus_address;
use crate::model::{Cpu, Memory, SystemMemory, SystemPart};
use crate::probe::{AcceleratorSighting, AdapterSighting, Findings, ListedAdapter};
use std::convert::Infallible;

/// The most entries of one kind a probe may list. No computer has that many graphics
/// adapters, accelerators or processor sockets; a probe that lists more is not trusted
/// for that list.
pub(crate) const MAX_LISTED: usize = 64;

/// A list of a probe answer as the one bounded reader, [`read_list`], read it.
///
/// Its entries cannot be had without its verdict: a `match` names every case, and
/// [`Listed::entries`] marks a list it could not read whole as undetermined. There is no
/// other way to its entries.
#[must_use = "a list says whether it was read whole; that verdict must be handled"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Listed<T> {
    /// Every entry of the list.
    Whole(Vec<T>),
    /// The entries that could be read. The list holds others that could not, so what it
    /// names is not known whole.
    Part(Vec<T>),
    /// Nothing: the list is missing, or could not be looked at.
    Unknown,
    /// Nothing: the list holds more entries than it may, and none of them is trusted.
    Overfull,
}

impl<T> Listed<T> {
    /// The entries read. Unless the list was read whole, `part` is undetermined.
    pub(crate) fn entries(self, part: SystemPart, undetermined: &mut Vec<SystemPart>) -> Vec<T> {
        match self {
            Self::Whole(entries) => entries,
            Self::Part(entries) => {
                undetermined.push(part);
                entries
            }
            Self::Unknown | Self::Overfull => {
                undetermined.push(part);
                Vec::new()
            }
        }
    }

    /// The list `read` makes of the entries of this one; never more whole than this one.
    pub(crate) fn and_then<U>(self, read: impl FnOnce(Vec<T>) -> Listed<U>) -> Listed<U> {
        match self {
            Self::Whole(entries) => read(entries),
            Self::Part(entries) => match read(entries) {
                Listed::Whole(entries) | Listed::Part(entries) => Listed::Part(entries),
                other => other,
            },
            Self::Unknown => Listed::Unknown,
            Self::Overfull => Listed::Overfull,
        }
    }
}

/// The one bounded reader of the lists of a probe answer: the entries of `items`, of which
/// an `Err` is one that could not be read. At most `most` entries are taken, and one more
/// is looked at: a list of more than `most` entries is [`Listed::Overfull`], whatever its
/// entries hold. Nothing past that one entry is read.
pub(crate) fn read_list<T, E>(
    items: impl IntoIterator<Item = Result<T, E>>,
    most: usize,
) -> Listed<T> {
    let mut entries = Vec::new();
    let mut whole = true;
    for (count, item) in items.into_iter().enumerate() {
        if count == most {
            return Listed::Overfull;
        }
        match item {
            Ok(entry) => entries.push(entry),
            Err(_) => whole = false,
        }
    }
    if whole {
        Listed::Whole(entries)
    } else {
        Listed::Part(entries)
    }
}

/// The value all of `values` agree on: `None` where there is none, or where two of them
/// differ, for then the order in which they came would decide.
pub(crate) fn agreed<T: PartialEq>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.all(|other| other == first).then_some(first)
}

/// The most bytes of memory a device or a computer is believed to have: one PiB. The
/// largest computers hold a few dozen TiB.
pub(crate) const MAX_BYTES: u64 = 1 << 50;

/// The most processors (cores or logical processors) a computer is believed to have.
pub(crate) const MAX_PROCESSORS: u32 = 1 << 16;

/// The findings of one probe with every value checked.
pub(crate) fn findings(found: Findings) -> Findings {
    let mut undetermined = found.undetermined;
    let memory = found.memory.map(memory);
    if memory.is_some_and(|memory| memory.total == Memory::Unknown) {
        undetermined.push(SystemPart::MainMemory);
    }
    let adapters = bounded(
        found.adapters,
        SystemPart::GraphicsListing,
        &mut undetermined,
    )
    .into_iter()
    .map(sighting)
    .collect();
    let accelerators = bounded(
        found.accelerators,
        SystemPart::Accelerators,
        &mut undetermined,
    )
    .into_iter()
    .map(accelerator)
    .collect();
    let listed_adapters = bounded(
        found.listed_adapters,
        SystemPart::GraphicsListing,
        &mut undetermined,
    )
    .into_iter()
    .map(listing)
    .collect();
    undetermined.sort();
    undetermined.dedup();
    Findings {
        cpu: found.cpu.map(cpu),
        memory,
        adapters,
        accelerators,
        listed_adapters,
        undetermined,
    }
}

/// `list` through the bounded reader: nothing and `part` undetermined if it holds more
/// than [`MAX_LISTED`] entries.
fn bounded<T>(list: Vec<T>, part: SystemPart, undetermined: &mut Vec<SystemPart>) -> Vec<T> {
    read_list(list.into_iter().map(Ok::<T, Infallible>), MAX_LISTED).entries(part, undetermined)
}

/// A text of a probe as a name: cleaned, and `None` where nothing is left.
pub(crate) fn text(value: Option<String>) -> Option<String> {
    value
        .map(|value| clean_name(&value))
        .filter(|value| !value.is_empty())
}

/// An amount of memory: unknown where it is 0 or more than [`MAX_BYTES`].
pub(crate) fn amount(memory: Memory) -> Memory {
    match memory.bytes() {
        Some(bytes) if bytes == 0 || bytes > MAX_BYTES => Memory::Unknown,
        _ => memory,
    }
}

/// The main memory: each amount checked, and both unknown where the free memory is more
/// than the total, for then one of them is wrong and nothing says which.
pub(crate) fn memory(memory: SystemMemory) -> SystemMemory {
    let (total, available) = (amount(memory.total), amount(memory.available));
    match (total.bytes(), available.bytes()) {
        (Some(total), Some(available)) if available > total => SystemMemory {
            total: Memory::Unknown,
            available: Memory::Unknown,
        },
        _ => SystemMemory { total, available },
    }
}

/// A count of processors: unknown where it is 0 or more than [`MAX_PROCESSORS`].
pub(crate) fn count(value: Option<u32>) -> Option<u32> {
    value.filter(|count| (1..=MAX_PROCESSORS).contains(count))
}

/// The processor: names cleaned, counts checked, and both counts unknown where there are
/// more physical cores than logical processors.
pub(crate) fn cpu(cpu: Cpu) -> Cpu {
    let physical = count(cpu.physical_cores);
    let logical = count(cpu.logical_processors);
    let (physical_cores, logical_processors) = match (physical, logical) {
        (Some(physical), Some(logical)) if physical > logical => (None, None),
        counts => counts,
    };
    Cpu {
        name: text(cpu.name),
        vendor: text(cpu.vendor),
        physical_cores,
        logical_processors,
        available_threads: count(cpu.available_threads),
        instruction_sets: cpu.instruction_sets,
    }
}

/// A PCI vendor or device id: 0 (unknown) where it is `0xFFFF`, which PCI reads where no
/// device answers.
fn pci_id(id: u32) -> u32 {
    if id == 0xFFFF { 0 } else { id }
}

/// An optional PCI id: `None` where it is 0 or `0xFFFF`.
fn optional_pci_id(id: Option<u32>) -> Option<u32> {
    id.map(pci_id).filter(|id| *id != 0)
}

/// A graphics adapter as an interface saw it: texts cleaned, ids and memory checked, the
/// bus address in the one spelling of [`bus_address`] or none.
pub(crate) fn sighting(sighting: AdapterSighting) -> AdapterSighting {
    AdapterSighting {
        name: text(Some(sighting.name)).unwrap_or_default(),
        vendor_id: pci_id(sighting.vendor_id),
        device_id: pci_id(sighting.device_id),
        pci_bus_id: text(sighting.pci_bus_id).as_deref().and_then(bus_address),
        driver: text(Some(sighting.driver)).unwrap_or_default(),
        driver_info: text(Some(sighting.driver_info)).unwrap_or_default(),
        memory: amount(sighting.memory),
        ..sighting
    }
}

/// A compute accelerator: its name cleaned, its ids checked.
fn accelerator(sighting: AcceleratorSighting) -> AcceleratorSighting {
    AcceleratorSighting {
        name: text(Some(sighting.name)).unwrap_or_default(),
        vendor_id: optional_pci_id(sighting.vendor_id),
        device_id: optional_pci_id(sighting.device_id),
        ..sighting
    }
}

/// A graphics adapter the system lists: name cleaned, ids and memory checked, the slot in
/// one spelling ([`slot`]).
pub(crate) fn listing(listing: ListedAdapter) -> ListedAdapter {
    ListedAdapter {
        name: text(Some(listing.name)).unwrap_or_default(),
        vendor_id: pci_id(listing.vendor_id),
        device_id: pci_id(listing.device_id),
        pci_bus_id: text(listing.pci_bus_id).as_deref().and_then(slot),
        dedicated_memory: amount(listing.dedicated_memory),
        ..listing
    }
}

/// A PCI slot in one spelling: `dddd:bb:dd.f` with the domain, `bb:dd.f` without it, in
/// lower case. A slot that is not written so, or whose numbers are all 0 (the host bridge,
/// never a graphics adapter, and what a system writes where it knows nothing), is none.
pub(crate) fn slot(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let with_domain = text.matches(':').count() == 2;
    let canonical = bus_address(&text).filter(|bus| crate::merge::is_canonical(bus))?;
    if with_domain {
        Some(canonical)
    } else if text.matches(':').count() == 1 {
        canonical.get(5..).map(str::to_owned)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_written_one_way_and_zeros_are_none() {
        assert_eq!(slot("0000:0A:00.0").as_deref(), Some("0000:0a:00.0"));
        assert_eq!(slot(" 0A:00.0 ").as_deref(), Some("0a:00.0"));
        assert_eq!(slot("1:0.0").as_deref(), Some("01:00.0"));
        for nothing in [
            "00:00.0",
            "0000:00:00.0",
            "",
            "x",
            "01:00",
            "100:00.0",
            "01:20.0",
        ] {
            assert_eq!(slot(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn amounts_of_nothing_or_more_than_any_computer_are_unknown() {
        for bytes in [0, MAX_BYTES + 1, u64::MAX] {
            assert_eq!(amount(Memory::ReportedBySystem { bytes }), Memory::Unknown);
        }
        let real = Memory::ReportedByDriver { bytes: 8 << 30 };
        assert_eq!(amount(real), real);
    }

    #[test]
    fn free_memory_above_the_total_leaves_both_unknown() {
        let checked = memory(SystemMemory {
            total: Memory::ReportedBySystem { bytes: 1 << 20 },
            available: Memory::ReportedBySystem { bytes: 512 << 30 },
        });
        assert_eq!(checked.total, Memory::Unknown);
        assert_eq!(checked.available, Memory::Unknown);
    }

    #[test]
    fn more_cores_than_logical_processors_leaves_both_unknown() {
        let checked = cpu(Cpu {
            physical_cores: Some(16),
            logical_processors: Some(8),
            ..Cpu::default()
        });
        assert_eq!(checked.physical_cores, None);
        assert_eq!(checked.logical_processors, None);
        let zero = cpu(Cpu {
            physical_cores: Some(0),
            logical_processors: Some(0),
            ..Cpu::default()
        });
        assert_eq!(zero.physical_cores, None);
        assert_eq!(zero.logical_processors, None);
    }
}
