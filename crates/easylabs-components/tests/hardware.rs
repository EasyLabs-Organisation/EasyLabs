//! Whether an entry fits the computer, with the reasons as data.

use easylabs_components::{
    Arch, Fit, GpuVendor, HardwareProfile, Mismatch, Os, Requirements, assess, assess_space,
};

fn any() -> Requirements {
    Requirements {
        os: vec![],
        arch: vec![],
        gpu_vendor: vec![],
        min_memory_mib: 0,
        min_gpu_memory_mib: 0,
    }
}

fn intel_laptop() -> HardwareProfile {
    HardwareProfile {
        os: Os::Windows,
        arch: Arch::X86_64,
        gpu_vendors: vec![GpuVendor::Intel],
        memory_mib: 8_192,
        gpu_memory_mib: Some(2_048),
        free_disk_mib: Some(100_000),
    }
}

#[test]
fn no_requirements_fit_every_computer() {
    let fit = assess(&any(), &intel_laptop());
    assert!(fit.is_suitable());
    assert_eq!(fit, Fit { mismatches: vec![] });
}

#[test]
fn a_missing_graphics_card_is_named() {
    let needs_nvidia = Requirements {
        gpu_vendor: vec![GpuVendor::Nvidia],
        ..any()
    };
    let fit = assess(&needs_nvidia, &intel_laptop());
    assert!(!fit.is_suitable());
    assert_eq!(
        fit.mismatches,
        [Mismatch::GraphicsCard {
            needed: vec![GpuVendor::Nvidia]
        }]
    );
    assert_eq!(
        fit.mismatches[0].to_string(),
        "needs an NVIDIA graphics card"
    );

    let either = Requirements {
        gpu_vendor: vec![GpuVendor::Nvidia, GpuVendor::Amd],
        ..any()
    };
    let fit = assess(&either, &intel_laptop());
    assert_eq!(
        fit.mismatches[0].to_string(),
        "needs a graphics card from NVIDIA or AMD"
    );
    let with_amd = HardwareProfile {
        gpu_vendors: vec![GpuVendor::Intel, GpuVendor::Amd],
        ..intel_laptop()
    };
    assert!(assess(&either, &with_amd).is_suitable());
}

#[test]
fn every_mismatch_is_listed_in_a_fixed_order() {
    let demanding = Requirements {
        os: vec![Os::Linux, Os::Macos],
        arch: vec![Arch::Aarch64],
        gpu_vendor: vec![GpuVendor::Intel],
        min_memory_mib: 16_384,
        min_gpu_memory_mib: 0,
    };
    let fit = assess(&demanding, &intel_laptop());
    assert_eq!(
        fit.mismatches,
        [
            Mismatch::OperatingSystem {
                needed: vec![Os::Linux, Os::Macos],
                found: Os::Windows
            },
            Mismatch::Architecture {
                needed: vec![Arch::Aarch64],
                found: Arch::X86_64
            },
            Mismatch::Memory {
                needed_mib: 16_384,
                found_mib: 8_192
            },
        ]
    );
    let texts: Vec<String> = fit.mismatches.iter().map(ToString::to_string).collect();
    assert_eq!(
        texts,
        [
            "runs only on Linux or macOS",
            "needs an ARM64 processor",
            "needs at least 16384 MiB of memory; this computer has 8192 MiB",
        ]
    );
}

#[test]
fn the_reasons_are_data_for_the_interface() {
    let needs_nvidia = Requirements {
        gpu_vendor: vec![GpuVendor::Nvidia],
        ..any()
    };
    let fit = assess(&needs_nvidia, &intel_laptop());
    let value = serde_json::to_value(&fit).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"mismatches": [{"kind": "graphics_card", "needed": ["nvidia"]}]})
    );
}

#[test]
fn a_computer_without_a_graphics_card_has_an_empty_list() {
    let plain = HardwareProfile {
        gpu_vendors: vec![],
        ..intel_laptop()
    };
    let needs_intel = Requirements {
        gpu_vendor: vec![GpuVendor::Intel],
        ..any()
    };
    assert!(!assess(&needs_intel, &plain).is_suitable());
    assert!(assess(&any(), &plain).is_suitable());
}

#[test]
fn too_little_graphics_memory_is_named() {
    let needs_memory = Requirements {
        min_gpu_memory_mib: 6_144,
        ..any()
    };
    let fit = assess(&needs_memory, &intel_laptop());
    assert_eq!(
        fit.mismatches,
        [Mismatch::GraphicsMemory {
            needed_mib: 6_144,
            found_mib: Some(2_048)
        }]
    );
    assert_eq!(
        fit.mismatches[0].to_string(),
        "needs at least 6144 MiB of graphics memory; this computer has 2048 MiB"
    );
    let roomy = HardwareProfile {
        gpu_memory_mib: Some(8_192),
        ..intel_laptop()
    };
    assert!(assess(&needs_memory, &roomy).is_suitable());
    // No requirement, no question about the graphics memory.
    assert!(
        assess(
            &any(),
            &HardwareProfile {
                gpu_memory_mib: None,
                ..intel_laptop()
            }
        )
        .is_suitable()
    );
}

#[test]
fn graphics_memory_nobody_reported_never_counts_as_enough() {
    let needs_memory = Requirements {
        min_gpu_memory_mib: 1_024,
        ..any()
    };
    let unknown = HardwareProfile {
        gpu_memory_mib: None,
        ..intel_laptop()
    };
    let fit = assess(&needs_memory, &unknown);
    assert_eq!(
        fit.mismatches,
        [Mismatch::GraphicsMemory {
            needed_mib: 1_024,
            found_mib: None
        }]
    );
    assert_eq!(
        fit.mismatches[0].to_string(),
        "needs at least 1024 MiB of graphics memory; how much this computer has is unknown"
    );
    let value = serde_json::to_value(&fit).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"mismatches": [
            {"kind": "graphics_memory", "needed_mib": 1024, "found_mib": null}
        ]})
    );
}

#[test]
fn too_little_free_disk_space_is_named() {
    let fit = assess_space(3 * 1024 * 1024 * 1024 + 1, &intel_laptop());
    assert!(fit.is_suitable(), "{fit:?}");
    let small_disk = HardwareProfile {
        free_disk_mib: Some(1_000),
        ..intel_laptop()
    };
    let fit = assess_space(1_000 * 1024 * 1024 + 1, &small_disk);
    assert_eq!(
        fit.mismatches,
        [Mismatch::DiskSpace {
            needed_mib: 1_001,
            free_mib: 1_000
        }]
    );
    assert_eq!(
        fit.mismatches[0].to_string(),
        "needs 1001 MiB of free disk space; this computer has 1000 MiB free"
    );
    assert!(assess_space(1_000 * 1024 * 1024, &small_disk).is_suitable());
    // A free space nobody measured is not held against the entry here; the install checks
    // the disk again when it writes.
    let unmeasured = HardwareProfile {
        free_disk_mib: None,
        ..intel_laptop()
    };
    assert!(assess_space(u64::MAX, &unmeasured).is_suitable());
}

#[test]
fn a_profile_and_requirements_without_the_new_fields_still_read() {
    let profile: HardwareProfile = serde_json::from_value(serde_json::json!({
        "os": "windows", "arch": "x86_64", "gpu_vendors": [], "memory_mib": 4096
    }))
    .unwrap();
    assert_eq!(profile.gpu_memory_mib, None);
    assert_eq!(profile.free_disk_mib, None);
    let needs: Requirements = serde_json::from_value(serde_json::json!({
        "os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0
    }))
    .unwrap();
    assert_eq!(needs.min_gpu_memory_mib, 0);
}
