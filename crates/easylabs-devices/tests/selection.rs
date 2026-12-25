//! The choice of the user, probe problems and the hardware profile, against hand-built
//! device lists.

mod common;

use common::*;
use easylabs_components::{GpuVendor, Os};
use easylabs_devices::{
    Backend, Choice, DeviceRef, DevicesError, Reason, Rules, SelectedBy, SelectionWarning,
    SoftwareRule, SystemMemory, assess, hardware_profile, select,
};

fn gpu(id: &str) -> DeviceRef {
    DeviceRef::Graphics { id: id.to_owned() }
}

#[test]
fn without_a_choice_the_recommendation_is_selected_without_warnings() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let selection = select(&inventory, &assessment, None).unwrap();
    assert_eq!(selection.device, gpu("gpu0"));
    assert_eq!(selection.backend, Some(Backend::Vulkan));
    assert_eq!(selection.by, SelectedBy::Recommendation);
    assert!(selection.warnings.is_empty());
}

#[test]
fn the_user_may_choose_a_blocked_route_and_gets_warnings_as_data() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None), nvidia(Backend::Dx12, None)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let choice = Choice {
        device: gpu("gpu0"),
        backend: Some(Backend::Dx12),
    };
    let selection = select(&inventory, &assessment, Some(&choice)).unwrap();
    assert_eq!(selection.by, SelectedBy::User);
    assert_eq!(selection.backend, Some(Backend::Dx12));
    let codes: Vec<&str> = selection
        .warnings
        .iter()
        .map(SelectionWarning::code)
        .collect();
    assert_eq!(codes, vec!["EL-DEVICES-301", "EL-DEVICES-303"]);
}

#[test]
fn the_user_may_choose_the_processor_over_a_card() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let choice = Choice {
        device: DeviceRef::Processor,
        backend: None,
    };
    let selection = select(&inventory, &assessment, Some(&choice)).unwrap();
    assert_eq!(
        selection.warnings,
        vec![SelectionWarning::NotRecommended {
            recommended: gpu("gpu0"),
            backend: Some(Backend::Vulkan),
        }]
    );
}

#[test]
fn the_user_may_choose_a_software_renderer_with_a_warning() {
    let inventory = inventory(Some(Os::Linux), vec![llvmpipe()], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let choice = Choice {
        device: gpu("gpu0"),
        backend: None,
    };
    let selection = select(&inventory, &assessment, Some(&choice)).unwrap();
    assert_eq!(selection.backend, Some(Backend::Vulkan));
    assert!(selection.warnings.contains(&SelectionWarning::Limited {
        reasons: vec![Reason::SoftwareAdapter {
            rule: SoftwareRule::TestsOnly
        }]
    }));
}

#[test]
fn a_device_or_route_that_does_not_exist_cannot_be_chosen() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let missing = Choice {
        device: gpu("gpu7"),
        backend: None,
    };
    let error = select(&inventory, &assessment, Some(&missing)).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-004");
    let wrong_route = Choice {
        device: gpu("gpu0"),
        backend: Some(Backend::Metal),
    };
    let error = select(&inventory, &assessment, Some(&wrong_route)).unwrap_err();
    assert_eq!(
        error,
        DevicesError::UnknownRoute {
            device: "gpu0".to_owned(),
            backend: Backend::Metal
        }
    );
}

#[test]
fn a_failed_probe_is_listed_as_a_problem() {
    let mut inventory = inventory(Some(Os::Windows), vec![], vec![]);
    inventory.probes.push(easylabs_devices::ProbeReport {
        probe: easylabs_devices::ProbeKind::Graphics {
            backend: Backend::Vulkan,
        },
        outcome: easylabs_devices::ProbeOutcome::TimedOut { limit_ms: 500 },
        elapsed_ms: 500,
    });
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(assessment.problems.len(), 1);
    assert_eq!(assessment.problems[0].code(), "EL-DEVICES-211");
}

#[test]
fn the_hardware_profile_names_the_makers_of_real_adapters() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![
            intel_integrated(Backend::Vulkan),
            nvidia(Backend::Dx12, None),
            warp(),
        ],
        vec![],
    );
    let profile = hardware_profile(&inventory).unwrap();
    assert_eq!(profile.os, Os::Windows);
    assert_eq!(
        profile.gpu_vendors,
        vec![GpuVendor::Nvidia, GpuVendor::Intel]
    );
    assert_eq!(profile.memory_mib, 32 * 1024);

    let unknown = inventory_with_memory(Some(Os::Windows), SystemMemory::default(), vec![], vec![]);
    assert_eq!(
        hardware_profile(&unknown).unwrap_err(),
        DevicesError::ProfileIncomplete {
            missing: "main memory"
        }
    );
}

#[test]
fn an_interface_named_for_the_processor_or_an_accelerator_is_refused() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![],
        vec![npu(easylabs_devices::DeviceStatus::Working)],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    for device in [
        DeviceRef::Processor,
        DeviceRef::Accelerator {
            id: "acc0".to_owned(),
        },
    ] {
        let choice = Choice {
            device: device.clone(),
            backend: Some(Backend::Vulkan),
        };
        let error = select(&inventory, &assessment, Some(&choice)).unwrap_err();
        assert_eq!(
            error,
            DevicesError::UnknownRoute {
                device: device.to_string(),
                backend: Backend::Vulkan
            }
        );
    }
}

#[test]
fn the_hardware_profile_names_the_largest_graphics_memory_of_a_real_adapter() {
    const GIB: u64 = 1024 * 1024 * 1024;
    let mut card = nvidia(Backend::Dx12, None);
    card.memory = easylabs_devices::Memory::ReportedByDriver { bytes: 12 * GIB };
    let mut built_in = intel_integrated(Backend::Vulkan);
    built_in.memory = easylabs_devices::Memory::ReportedBySystem { bytes: 2 * GIB };
    // A software renderer is no graphics card, whatever memory it names.
    let mut software = warp();
    software.memory = easylabs_devices::Memory::ReportedBySystem { bytes: 64 * GIB };
    let found = inventory(Some(Os::Windows), vec![built_in, card, software], vec![]);
    let profile = hardware_profile(&found).unwrap();
    assert_eq!(profile.gpu_memory_mib, Some(12 * 1024));
    // The free disk space belongs to a folder, not to the computer; the caller measures it.
    assert_eq!(profile.free_disk_mib, None);

    let silent = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Dx12, None), warp()],
        vec![],
    );
    assert_eq!(hardware_profile(&silent).unwrap().gpu_memory_mib, None);
}
