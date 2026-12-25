//! Hand-built device lists for the tests. No test needs a graphics card.

#![allow(dead_code)]

use easylabs_components::{Arch, Os};
use easylabs_devices::{
    AcceleratorKind, AcceleratorSighting, AdapterSighting, Backend, Capabilities, DeviceStatus,
    Discovery, Findings, GraphicsKind, Inventory, ListedAdapter, Memory, ProbeKind, ProbeOutcome,
    ProbeReport, SystemMemory, assemble,
};

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;
pub const INTEL: u32 = 0x8086;
pub const MICROSOFT: u32 = 0x1414;
pub const MESA: u32 = 0x10005;

pub const GIB: u64 = 1024 * 1024 * 1024;

/// What a modern adapter offers through any interface.
pub fn full_capabilities() -> Capabilities {
    Capabilities {
        compute_shaders: true,
        shader_f16: true,
        shader_f64: false,
        shader_int64: true,
        subgroups: true,
        timestamp_query: true,
        max_storage_buffers_per_shader_stage: 8,
        max_storage_buffer_binding_size: 2 * GIB,
        max_buffer_size: 4 * GIB,
        max_compute_invocations_per_workgroup: 1024,
        max_compute_workgroup_storage_size: 32768,
    }
}

/// An adapter as seen through `backend`.
pub fn sighting(
    backend: Backend,
    name: &str,
    vendor_id: u32,
    device_id: u32,
    kind: GraphicsKind,
    bus: Option<&str>,
) -> AdapterSighting {
    AdapterSighting {
        backend,
        name: name.to_owned(),
        vendor_id,
        device_id,
        kind,
        pci_bus_id: bus.map(str::to_owned),
        driver: format!("{backend:?} driver"),
        driver_info: "1.0".to_owned(),
        capabilities: full_capabilities(),
        memory: Memory::Unknown,
    }
}

pub fn nvidia(backend: Backend, bus: Option<&str>) -> AdapterSighting {
    sighting(
        backend,
        "NVIDIA GeForce RTX 4070",
        NVIDIA,
        0x2786,
        GraphicsKind::Discrete,
        bus,
    )
}

pub fn amd(backend: Backend) -> AdapterSighting {
    sighting(
        backend,
        "AMD Radeon RX 7800 XT",
        AMD,
        0x747E,
        GraphicsKind::Discrete,
        None,
    )
}

pub fn intel_integrated(backend: Backend) -> AdapterSighting {
    sighting(
        backend,
        "Intel(R) Arc(TM) 140T GPU",
        INTEL,
        0x7D51,
        GraphicsKind::Integrated,
        None,
    )
}

pub fn warp() -> AdapterSighting {
    sighting(
        Backend::Dx12,
        "Microsoft Basic Render Driver",
        MICROSOFT,
        0x8C,
        GraphicsKind::Software,
        None,
    )
}

pub fn llvmpipe() -> AdapterSighting {
    sighting(
        Backend::Vulkan,
        "llvmpipe (LLVM 17.0.6, 256 bits)",
        MESA,
        0,
        GraphicsKind::Software,
        None,
    )
}

pub fn npu(status: DeviceStatus) -> AcceleratorSighting {
    AcceleratorSighting {
        kind: AcceleratorKind::ComputeAccelerator,
        name: "Intel(R) AI Boost".to_owned(),
        vendor_id: Some(INTEL),
        device_id: Some(0x7D1D),
        status,
        found_by: Discovery::WindowsDeviceClass,
    }
}

/// An inventory of `os` with 32 GiB of main memory (24 GiB free) and the given sightings.
pub fn inventory(
    os: Option<Os>,
    adapters: Vec<AdapterSighting>,
    accelerators: Vec<AcceleratorSighting>,
) -> Inventory {
    inventory_with_memory(
        os,
        SystemMemory {
            total: Memory::ReportedBySystem { bytes: 32 * GIB },
            available: Memory::ReportedBySystem { bytes: 24 * GIB },
        },
        adapters,
        accelerators,
    )
}

/// An inventory of `os` with the given main memory and sightings, and a completed report
/// for every probe.
pub fn inventory_with_memory(
    os: Option<Os>,
    memory: SystemMemory,
    adapters: Vec<AdapterSighting>,
    accelerators: Vec<AcceleratorSighting>,
) -> Inventory {
    let findings = Findings {
        cpu: None,
        memory: Some(memory),
        adapters,
        accelerators,
        ..Findings::default()
    };
    let report = ProbeReport {
        probe: ProbeKind::System,
        outcome: ProbeOutcome::Completed {
            found: u32::try_from(findings.device_count()).unwrap(),
        },
        elapsed_ms: 1,
    };
    assemble(
        os,
        Some(Arch::X86_64),
        vec![(ProbeKind::System, findings)],
        vec![report],
    )
}

/// A graphics adapter as the operating system lists it, without a graphics interface.
pub fn listing(
    name: &str,
    vendor_id: u32,
    device_id: u32,
    bus: Option<&str>,
    dedicated_memory: Memory,
    status: DeviceStatus,
) -> ListedAdapter {
    ListedAdapter {
        name: name.to_owned(),
        vendor_id,
        device_id,
        pci_bus_id: bus.map(str::to_owned),
        dedicated_memory,
        status,
        found_by: Discovery::WindowsDisplayClass,
    }
}

/// An inventory of `os` with 32 GiB of main memory (24 GiB free), the given sightings and
/// the given system listings of graphics adapters.
pub fn inventory_with_listings(
    os: Option<Os>,
    adapters: Vec<AdapterSighting>,
    listed: Vec<ListedAdapter>,
    accelerators: Vec<AcceleratorSighting>,
) -> Inventory {
    let findings = Findings {
        cpu: None,
        memory: Some(SystemMemory {
            total: Memory::ReportedBySystem { bytes: 32 * GIB },
            available: Memory::ReportedBySystem { bytes: 24 * GIB },
        }),
        adapters,
        accelerators,
        listed_adapters: listed,
        ..Findings::default()
    };
    let report = ProbeReport {
        probe: ProbeKind::System,
        outcome: ProbeOutcome::Completed {
            found: u32::try_from(findings.device_count()).unwrap(),
        },
        elapsed_ms: 1,
    };
    assemble(
        os,
        Some(Arch::X86_64),
        vec![(ProbeKind::System, findings)],
        vec![report],
    )
}
