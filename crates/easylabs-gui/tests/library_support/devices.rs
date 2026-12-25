//! A fixed computer for the tests: the device list the detection would find, and a
//! detector that hands it out and records the time limits it was given.

use easylabs_components::{Arch, Os};
use easylabs_devices::{
    Accelerator, AcceleratorKind, Backend, Capabilities, Cpu, DeviceStatus, Discovery,
    GraphicsDevice, GraphicsKind, InstructionSets, Inventory, Memory, Pairing, ProbeKind,
    ProbeOutcome, ProbeReport, Route, SystemMemory, Vendor,
};
use easylabs_gui::areas::Detector;
use easylabs_workbench::TaskContext;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// A computer with Windows on x86-64, 16 GiB of memory, built-in Intel graphics reached
/// through Vulkan and DirectX 12 (memory unknown), and an Intel NPU. The OpenGL probe ran
/// out of time.
pub fn fixed_inventory() -> Inventory {
    let capabilities = Capabilities {
        compute_shaders: true,
        max_storage_buffers_per_shader_stage: 8,
        max_compute_invocations_per_workgroup: 1024,
        ..Capabilities::default()
    };
    let route = |backend, pairing| Route {
        backend,
        driver: "Test driver".to_owned(),
        driver_info: "1.2.3".to_owned(),
        capabilities,
        pairing,
    };
    Inventory {
        schema_version: easylabs_devices::INVENTORY_SCHEMA_VERSION,
        os: Some(Os::Windows),
        arch: Some(Arch::X86_64),
        cpu: Cpu {
            name: Some("Test CPU".to_owned()),
            vendor: Some("GenuineTest".to_owned()),
            physical_cores: Some(8),
            logical_processors: Some(16),
            available_threads: Some(16),
            instruction_sets: InstructionSets {
                checked: vec!["avx2".to_owned(), "avx512f".to_owned()],
                present: vec!["avx2".to_owned()],
            },
        },
        memory: SystemMemory {
            total: Memory::ReportedBySystem {
                bytes: 16 * 1024 * 1024 * 1024,
            },
            available: Memory::ReportedBySystem {
                bytes: 8 * 1024 * 1024 * 1024,
            },
        },
        graphics: vec![GraphicsDevice {
            id: "gpu0".to_owned(),
            name: "Test Graphics".to_owned(),
            vendor: Vendor::Intel,
            vendor_id: 0x8086,
            device_id: 1,
            kind: GraphicsKind::Integrated,
            pci_bus_id: None,
            memory: Memory::Unknown,
            routes: vec![
                route(Backend::Vulkan, Pairing::First),
                route(Backend::Dx12, Pairing::Order),
            ],
            may_be_same_as: Vec::new(),
            listed_by_system: None,
        }],
        accelerators: vec![Accelerator {
            id: "acc0".to_owned(),
            kind: AcceleratorKind::ComputeAccelerator,
            name: "Test NPU".to_owned(),
            vendor: Vendor::Intel,
            vendor_id: Some(0x8086),
            device_id: Some(2),
            status: DeviceStatus::Working,
            found_by: Discovery::WindowsDeviceClass,
        }],
        probes: vec![
            ProbeReport {
                probe: ProbeKind::Processor,
                outcome: ProbeOutcome::Completed { found: 0 },
                elapsed_ms: 0,
            },
            ProbeReport {
                probe: ProbeKind::Graphics {
                    backend: Backend::Gl,
                },
                outcome: ProbeOutcome::TimedOut { limit_ms: 20_000 },
                elapsed_ms: 20_000,
            },
        ],
        undetermined: Vec::new(),
    }
}

/// A detection that always finds `inventory` and records the time limits it was given.
pub struct FixedDetector {
    pub inventory: Inventory,
    pub limits: Mutex<Vec<Duration>>,
}

impl FixedDetector {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inventory: fixed_inventory(),
            limits: Mutex::new(Vec::new()),
        })
    }
}

impl Detector for FixedDetector {
    fn detect(&self, limit: Duration, _task: &TaskContext) -> Option<Inventory> {
        self.limits.lock().unwrap().push(limit);
        Some(self.inventory.clone())
    }
}
