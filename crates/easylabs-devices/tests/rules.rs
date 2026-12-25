//! The verdicts and the standard device, against hand-built device lists.

mod common;

use common::*;
use easylabs_components::Os;
use easylabs_devices::{
    Backend, BlockReason, DeviceRef, DeviceStatus, GraphicsKind, LimitReason, Memory, Note,
    Preference, Reason, RecommendReason, RouteStatus, RuleChange, Rules, SoftwareRule, Usability,
    Vendor, assess,
};

fn gpu(id: &str) -> DeviceRef {
    DeviceRef::Graphics { id: id.to_owned() }
}

#[test]
fn nvidia_on_windows_computes_through_vulkan_and_not_through_direct3d() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None), nvidia(Backend::Dx12, None)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::Yes);
    assert_eq!(verdict.best_backend, Some(Backend::Vulkan));
    assert!(verdict.reasons.is_empty());

    let dx12 = verdict
        .routes
        .iter()
        .find(|route| route.backend == Backend::Dx12)
        .unwrap();
    assert_eq!(dx12.usability, Usability::No);
    assert_eq!(
        dx12.reasons,
        vec![Reason::RouteBlocked {
            backend: Backend::Dx12,
            os: Os::Windows,
            why: BlockReason::WrongResultsObserved,
        }]
    );
    assert_eq!(dx12.reasons[0].code(), "EL-DEVICES-201");

    // Nobody has checked an NVIDIA card yet; the note says so without lowering the verdict.
    let vulkan = &verdict.routes[0];
    assert_eq!(
        vulkan.notes,
        vec![Note::NotVerifiedOnSuchHardware {
            backend: Backend::Vulkan,
            vendor: Vendor::Nvidia,
            kind: GraphicsKind::Discrete,
        }]
    );
    assert_eq!(assessment.recommendation.device, gpu("gpu0"));
    assert_eq!(assessment.recommendation.backend, Some(Backend::Vulkan));
    assert_eq!(
        assessment.recommendation.because,
        RecommendReason::Preferred {
            preference: Preference::DiscreteGpu
        }
    );
}

#[test]
fn nvidia_reachable_only_through_direct3d_is_not_usable_and_says_why() {
    let inventory = inventory(Some(Os::Windows), vec![nvidia(Backend::Dx12, None)], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::No);
    assert_eq!(verdict.best_backend, None);
    assert_eq!(verdict.reasons[0].code(), "EL-DEVICES-201");
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
}

#[test]
fn amd_on_linux_computes_through_vulkan() {
    let inventory = inventory(
        Some(Os::Linux),
        vec![amd(Backend::Vulkan), amd(Backend::Gl)],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::Yes);
    assert_eq!(verdict.best_backend, Some(Backend::Vulkan));
    let gl = verdict
        .routes
        .iter()
        .find(|route| route.backend == Backend::Gl)
        .unwrap();
    assert_eq!(gl.usability, Usability::Limited);
    assert_eq!(
        gl.reasons,
        vec![Reason::RouteLimited {
            backend: Backend::Gl,
            why: LimitReason::Fallback
        }]
    );
}

#[test]
fn intel_integrated_on_windows_is_usable_and_verified() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![
            intel_integrated(Backend::Vulkan),
            intel_integrated(Backend::Dx12),
        ],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::Yes);
    assert!(
        verdict.routes[0].notes.is_empty(),
        "this combination was verified"
    );
    assert_eq!(
        assessment.recommendation.because,
        RecommendReason::Preferred {
            preference: Preference::IntegratedGpu
        }
    );
}

#[test]
fn a_discrete_card_is_preferred_over_built_in_graphics() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![
            intel_integrated(Backend::Vulkan),
            nvidia(Backend::Vulkan, None),
        ],
        vec![],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(assessment.recommendation.device, gpu("gpu1"));
}

#[test]
fn software_renderers_are_for_tests_only_and_never_the_standard_device() {
    let linux = inventory(Some(Os::Linux), vec![llvmpipe()], vec![]);
    let assessment = assess(&linux, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::Limited);
    assert_eq!(
        verdict.reasons,
        vec![Reason::SoftwareAdapter {
            rule: SoftwareRule::TestsOnly
        }]
    );
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);

    // On Windows the software renderer comes through Direct3D 12, which is blocked too.
    let windows = inventory(Some(Os::Windows), vec![warp()], vec![]);
    let assessment = assess(&windows, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::No);
    let codes: Vec<&str> = verdict.reasons.iter().map(Reason::code).collect();
    assert_eq!(codes, vec!["EL-DEVICES-201", "EL-DEVICES-204"]);

    let mut refusing = Rules::engine_defaults();
    refusing.software_adapters = SoftwareRule::Refused;
    let assessment = assess(&linux, &refusing);
    assert_eq!(
        assessment.verdict(&gpu("gpu0")).unwrap().usability,
        Usability::No
    );
}

#[test]
fn without_any_adapter_the_processor_is_the_standard_device() {
    let inventory = inventory(Some(Os::Windows), vec![], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    assert_eq!(assessment.verdicts.len(), 1);
    assert_eq!(assessment.verdicts[0].device, DeviceRef::Processor);
    assert_eq!(assessment.verdicts[0].usability, Usability::Yes);
    assert_eq!(
        assessment.recommendation.because,
        RecommendReason::Preferred {
            preference: Preference::Processor
        }
    );

    // Without the processor in the preference, it is still the fallback.
    let mut rules = Rules::engine_defaults();
    rules.preference = vec![Preference::DiscreteGpu];
    let assessment = assess(&inventory, &rules);
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
    assert_eq!(
        assessment.recommendation.because,
        RecommendReason::ProcessorFallback
    );
}

#[test]
fn of_two_identical_cards_the_one_with_more_known_memory_is_recommended() {
    let mut inventory = inventory(
        Some(Os::Windows),
        vec![
            nvidia(Backend::Vulkan, Some("0000:01:00.0")),
            nvidia(Backend::Vulkan, Some("0000:02:00.0")),
        ],
        vec![],
    );
    assert_eq!(
        assess(&inventory, &Rules::engine_defaults())
            .recommendation
            .device,
        gpu("gpu0")
    );
    inventory.graphics[1].memory = Memory::ReportedByDriver { bytes: 12 * GIB };
    assert_eq!(
        assess(&inventory, &Rules::engine_defaults())
            .recommendation
            .device,
        gpu("gpu1")
    );
}

#[test]
fn a_missing_capability_makes_a_route_unusable() {
    let mut no_compute = amd(Backend::Gl);
    no_compute.capabilities.compute_shaders = false;
    let mut few_buffers = nvidia(Backend::Vulkan, None);
    few_buffers
        .capabilities
        .max_storage_buffers_per_shader_stage = 1;
    let inventory = inventory(Some(Os::Linux), vec![few_buffers, no_compute], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());

    let nvidia_verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(nvidia_verdict.usability, Usability::No);
    assert_eq!(
        nvidia_verdict.reasons,
        vec![Reason::TooFewStorageBuffers {
            backend: Backend::Vulkan,
            found: 1,
            needed: 2
        }]
    );
    let amd_verdict = assessment.verdict(&gpu("gpu1")).unwrap();
    assert_eq!(amd_verdict.usability, Usability::No);
    assert!(amd_verdict.reasons.contains(&Reason::NoComputeShaders {
        backend: Backend::Gl
    }));
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
}

#[test]
fn an_interface_the_rules_do_not_list_is_not_used() {
    let inventory = inventory(Some(Os::Windows), vec![amd(Backend::Gl)], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(
        verdict.reasons,
        vec![Reason::RouteNotListed {
            backend: Backend::Gl,
            os: Os::Windows
        }]
    );
}

#[test]
fn an_unknown_system_judges_no_interface() {
    let inventory = inventory(None, vec![amd(Backend::Vulkan)], vec![]);
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let verdict = assessment.verdict(&gpu("gpu0")).unwrap();
    assert_eq!(verdict.usability, Usability::No);
    assert_eq!(verdict.reasons, vec![Reason::UnknownSystem]);
}

#[test]
fn an_npu_is_listed_as_its_own_kind_and_not_usable_yet() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![],
        vec![
            npu(DeviceStatus::Working),
            npu(DeviceStatus::Problem { code: 43 }),
        ],
    );
    let assessment = assess(&inventory, &Rules::engine_defaults());
    let working = assessment
        .verdict(&DeviceRef::Accelerator {
            id: "acc0".to_owned(),
        })
        .unwrap();
    assert_eq!(working.usability, Usability::No);
    assert_eq!(working.reasons, vec![Reason::NoComputePath]);
    let broken = assessment
        .verdict(&DeviceRef::Accelerator {
            id: "acc1".to_owned(),
        })
        .unwrap();
    assert_eq!(
        broken.reasons,
        vec![Reason::NoComputePath, Reason::DeviceProblem { code: 43 }]
    );
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
}

#[test]
fn the_user_can_unblock_an_interface_and_the_change_is_listed() {
    let inventory = inventory(Some(Os::Windows), vec![nvidia(Backend::Dx12, None)], vec![]);
    let defaults = Rules::engine_defaults();
    let mut rules = defaults.clone();
    for rule in &mut rules.routes {
        if rule.os == Os::Windows && rule.backend == Backend::Dx12 {
            rule.status = RouteStatus::Allowed;
        }
    }
    let assessment = assess(&inventory, &rules);
    assert_eq!(
        assessment.verdict(&gpu("gpu0")).unwrap().usability,
        Usability::Yes
    );
    assert_eq!(
        rules.changes_from(&defaults),
        vec![RuleChange::Route {
            os: Os::Windows,
            backend: Backend::Dx12,
            default: Some(RouteStatus::Blocked {
                why: BlockReason::WrongResultsObserved
            }),
            now: Some(RouteStatus::Allowed),
        }]
    );
    assert!(defaults.changes_from(&defaults).is_empty());
}

#[test]
fn the_user_can_put_the_processor_first() {
    let inventory = inventory(
        Some(Os::Windows),
        vec![nvidia(Backend::Vulkan, None)],
        vec![],
    );
    let mut rules = Rules::engine_defaults();
    rules.preference = vec![Preference::Processor, Preference::DiscreteGpu];
    let assessment = assess(&inventory, &rules);
    assert_eq!(assessment.recommendation.device, DeviceRef::Processor);
    assert!(matches!(
        rules.changes_from(&Rules::engine_defaults()).as_slice(),
        [RuleChange::Preference { .. }]
    ));
}

#[test]
fn rules_that_name_one_interface_twice_for_a_system_are_refused() {
    let mut rules = Rules::engine_defaults();
    rules.routes.push(easylabs_devices::RouteRule {
        os: Os::Windows,
        backend: Backend::Dx12,
        status: RouteStatus::Allowed,
    });
    let text = rules.to_json().unwrap();
    let error = Rules::from_json(&text).unwrap_err();
    assert_eq!(error.code(), "EL-DEVICES-001", "{error}");
    assert!(error.to_string().contains("twice"), "{error}");
}
