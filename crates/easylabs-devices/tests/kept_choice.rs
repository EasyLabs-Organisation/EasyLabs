//! A choice kept for later detections finds its device again by what it is, and says that
//! it is missing rather than taking another one.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{
    AdapterSighting, Backend, Choice, DeviceRef, DeviceStatus, Inventory, KeptChoice, Rules,
    SelectedBy, assess, select_kept,
};

const FIRST: &str = "0000:01:00.0";
const SECOND: &str = "0000:02:00.0";

fn cards(adapters: Vec<AdapterSighting>) -> Inventory {
    inventory(Some(Os::Windows), adapters, vec![])
}

fn choose(inventory: &Inventory, id: &str) -> KeptChoice {
    KeptChoice::new(
        inventory,
        Choice {
            device: DeviceRef::Graphics { id: id.to_owned() },
            backend: Some(Backend::Vulkan),
        },
    )
}

/// The id the kept choice has in `inventory`; the code of the error if it is missing.
fn found(kept: &KeptChoice, inventory: &Inventory) -> Result<String, &'static str> {
    match kept.find(inventory) {
        Ok(Choice {
            device: DeviceRef::Graphics { id },
            backend: Some(Backend::Vulkan),
        }) => Ok(id),
        Ok(other) => panic!("{other:?}"),
        Err(error) => Err(error.code()),
    }
}

const MISSING: Result<String, &str> = Err("EL-DEVICES-009");

fn at(id: &str) -> Result<String, &'static str> {
    Ok(id.to_owned())
}

#[test]
fn a_card_is_found_at_another_place_in_the_list() {
    let both = cards(vec![nvidia(Backend::Vulkan, None), amd(Backend::Vulkan)]);
    let kept = choose(&both, "gpu1");
    assert_eq!(found(&kept, &both), at("gpu1"));
    let one = cards(vec![amd(Backend::Vulkan)]);
    assert_eq!(found(&kept, &one), at("gpu0"));
    let selection =
        select_kept(&one, &assess(&one, &Rules::engine_defaults()), Some(&kept)).unwrap();
    assert_eq!(selection.by, SelectedBy::User);
    // The other one is missing, though a card has its id.
    assert_eq!(found(&choose(&both, "gpu0"), &one), MISSING);
}

#[test]
fn a_card_differs_by_each_of_maker_device_number_and_name() {
    let kept = choose(&cards(vec![nvidia(Backend::Vulkan, None)]), "gpu0");
    let mut maker = nvidia(Backend::Vulkan, None);
    maker.vendor_id = AMD;
    let mut number = nvidia(Backend::Vulkan, None);
    number.device_id += 1;
    let mut name = nvidia(Backend::Vulkan, None);
    name.name.push_str(" Ti");
    for other in [maker, number, name] {
        assert_eq!(found(&kept, &cards(vec![other])), MISSING);
    }
    assert_eq!(found(&kept, &cards(vec![])), MISSING);
}

/// The address of a single card may change when other cards come or go.
#[test]
fn a_single_card_is_found_whatever_its_bus_address() {
    let kept = choose(&cards(vec![nvidia(Backend::Vulkan, Some(FIRST))]), "gpu0");
    for bus in [Some(FIRST), Some(SECOND), None] {
        let now = cards(vec![nvidia(Backend::Vulkan, bus)]);
        assert_eq!(found(&kept, &now), at("gpu0"), "{bus:?}");
    }
}

#[test]
fn identical_cards_are_told_apart_by_the_bus_address() {
    let card = |bus| nvidia(Backend::Vulkan, Some(bus));
    let both = cards(vec![card(FIRST), card(SECOND)]);
    let kept = choose(&both, "gpu1");
    assert_eq!(found(&kept, &both), at("gpu1"));
    // Listed the other way round.
    let turned = cards(vec![card(SECOND), card(FIRST)]);
    assert_eq!(found(&kept, &turned), at("gpu0"));
    // Only one is left: the chosen one is found, the other one is not taken for it.
    assert_eq!(found(&kept, &cards(vec![card(SECOND)])), at("gpu0"));
    assert_eq!(found(&kept, &cards(vec![card(FIRST)])), MISSING);
    // A second card of the same model came later.
    let single = choose(&cards(vec![card(SECOND)]), "gpu0");
    assert_eq!(found(&single, &both), at("gpu1"));
}

#[test]
fn a_choice_without_what_the_device_was_is_missing() {
    let one = cards(vec![nvidia(Backend::Vulkan, None)]);
    let mut kept = choose(&one, "gpu0");
    kept.identity = None;
    assert_eq!(found(&kept, &one), MISSING);
    assert_eq!(found(&choose(&one, "gpu7"), &one), MISSING);
}

#[test]
fn the_processor_and_an_accelerator_are_kept_too() {
    let with = inventory(Some(Os::Windows), vec![], vec![npu(DeviceStatus::Working)]);
    let without = cards(vec![]);
    let processor = KeptChoice::new(
        &with,
        Choice {
            device: DeviceRef::Processor,
            backend: None,
        },
    );
    assert_eq!(processor.find(&without).unwrap(), processor.choice);
    let accelerator = KeptChoice::new(
        &with,
        Choice {
            device: DeviceRef::Accelerator {
                id: "acc0".to_owned(),
            },
            backend: None,
        },
    );
    assert_eq!(accelerator.find(&with).unwrap(), accelerator.choice);
    assert_eq!(
        accelerator.find(&without).unwrap_err().code(),
        "EL-DEVICES-009"
    );
}
