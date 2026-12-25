//! A device the user chose has to stay that device when the list of devices changes.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{Backend, Choice, DeviceRef, KeptChoice, Rules, assess, select_kept};

/// A stored choice names a device by its place in the list, so it silently means another
/// card once a card in front of it is gone or its driver does not answer.
#[test]
fn a_stored_choice_never_means_another_card_without_a_warning() {
    let rules = Rules::engine_defaults();
    let both = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None), amd(Backend::Vulkan)],
        vec![],
    );
    let choice = Choice {
        device: DeviceRef::Graphics {
            id: both.graphics[0].id.clone(),
        },
        backend: Some(Backend::Vulkan),
    };
    let stored = KeptChoice::new(&both, choice.clone());
    let first = select_kept(&both, &assess(&both, &rules), Some(&stored)).unwrap();
    assert_eq!(first.device, choice.device);
    assert!(both.graphics[0].name.contains("NVIDIA"));

    // The next start: the NVIDIA card was taken out, only the AMD card is left.
    let one = inventory(Some(Os::Windows), vec![amd(Backend::Vulkan)], vec![]);
    let again = select_kept(&one, &assess(&one, &rules), Some(&stored));
    if let Ok(selection) = again {
        let DeviceRef::Graphics { id } = &selection.device else {
            panic!("{selection:?}");
        };
        let name = &one.graphics_device(id).unwrap().name;
        assert!(
            name.contains("NVIDIA") || !selection.warnings.is_empty(),
            "the choice of the NVIDIA card now means \"{name}\", by {:?} and without a warning",
            selection.by
        );
    }
}
