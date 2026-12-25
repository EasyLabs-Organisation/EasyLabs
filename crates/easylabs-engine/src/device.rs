//! The devices the engine computes on: the processor, and a graphics card if one is found.

use crate::error::DeviceError;
use burn::tensor::{
    Device, DeviceKind,
    wgpu::{WgpuBackend, wgpu},
};
use easylabs_api::{DeviceInfo, EngineError};
use easylabs_ir::DeviceChoice;
use std::{
    collections::BTreeMap,
    panic::catch_unwind,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// Which graphics card a request for the graphics card means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum GpuPreference {
    /// The card the graphics interface prefers.
    #[default]
    Preferred,
    /// The discrete card with this number, counted from 0.
    Discrete(usize),
    /// The card built into the processor with this number, counted from 0.
    Integrated(usize),
}

/// The name of the processor as a device.
const CPU_NAME: &str = "CPU (Burn Flex)";

/// The graphics interface the engine reaches a card through.
///
/// On Windows this is Vulkan and nothing else: through DirectX 12 some runs ended with
/// losses that were not a number, so it is not offered. Elsewhere the interface is left to
/// the library.
fn graphics_interface() -> WgpuBackend {
    if cfg!(windows) {
        WgpuBackend::Vulkan
    } else {
        WgpuBackend::Auto
    }
}

/// An opened graphics card: the device and its name for people.
type Gpu = (Device, String);

/// The outcome of opening each card that was asked for. The graphics runtime can be set up
/// once per card and process, so the outcome is kept, also a failure.
static OPENED: OnceLock<Mutex<BTreeMap<GpuPreference, Result<Gpu, DeviceError>>>> = OnceLock::new();

/// Whether this process has asked for a graphics card.
static GPU_ASKED: AtomicBool = AtomicBool::new(false);

/// Whether this process has asked for a graphics card yet, and so may have set up the
/// graphics runtime and its driver.
pub(crate) fn gpu_asked() -> bool {
    GPU_ASKED.load(Ordering::SeqCst)
}

/// The graphics card `preference` names, or why there is none to use.
fn gpu(preference: GpuPreference) -> Result<Gpu, DeviceError> {
    GPU_ASKED.store(true, Ordering::SeqCst);
    let opened = OPENED.get_or_init(Mutex::default);
    let mut opened = opened.lock().map_err(|_| DeviceError::Unavailable)?;
    opened
        .entry(preference)
        .or_insert_with(|| {
            // A driver that panics while it is probed must not take the program down.
            catch_unwind(|| open_gpu(preference)).unwrap_or(Err(DeviceError::DriverFailed))
        })
        .clone()
}

fn open_gpu(preference: GpuPreference) -> Result<Gpu, DeviceError> {
    let options = Device::wgpu_options().graphics_api(graphics_interface());
    let options = match preference {
        GpuPreference::Preferred => options,
        GpuPreference::Discrete(index) => options.device_kind(DeviceKind::DiscreteGpu(index)),
        GpuPreference::Integrated(index) => options.device_kind(DeviceKind::IntegratedGpu(index)),
    };
    let (device, setup) = options
        .init_with_setup()
        .map_err(|error| DeviceError::NotFound {
            reason: error.to_string(),
        })?;
    let adapter = setup.adapter.get_info();
    let name = format!(
        "{} ({:?}, driver {} {})",
        adapter.name, adapter.backend, adapter.driver, adapter.driver_info
    );
    if draws_in_software(&adapter) {
        return Err(DeviceError::SoftwareOnly { name });
    }
    Ok((device, name))
}

/// What the names of programs that draw on the processor hold, in small letters. The graphics
/// library knows such a program over OpenGL by its name, but not these.
const SOFTWARE_NAMES: [&str; 2] = ["softpipe", "software"];

/// Whether `adapter` is a program that draws on the processor. It answers like a card.
fn draws_in_software(adapter: &wgpu::AdapterInfo) -> bool {
    let name = adapter.name.to_lowercase();
    adapter.device_type == wgpu::DeviceType::Cpu
        || SOFTWARE_NAMES.iter().any(|known| name.contains(known))
}

/// The processor as a device.
fn processor() -> DeviceInfo {
    DeviceInfo {
        kind: DeviceChoice::Cpu,
        name: CPU_NAME.to_owned(),
        // Also on processors with two kinds of cores: every matrix product splits its sums
        // itself, so the block sizes the library takes from the cache of a core change no
        // bit (see `ops::product`).
        repeats_exactly: true,
    }
}

/// The devices the engine can compute on: the processor, then the graphics card if
/// `preference` names one that can be used.
pub(crate) fn list(preference: GpuPreference) -> Vec<DeviceInfo> {
    let mut devices = vec![processor()];
    if let Ok((_, name)) = gpu(preference) {
        devices.push(DeviceInfo {
            kind: DeviceChoice::Gpu,
            name,
            repeats_exactly: false,
        });
    }
    devices
}

/// The device of kind `kind`, as [`list`] names it, or none if there is no such device to
/// use. Only a request for the graphics card looks for one.
pub(crate) fn find(kind: DeviceChoice, preference: GpuPreference) -> Option<DeviceInfo> {
    match kind {
        DeviceChoice::Cpu => Some(processor()),
        DeviceChoice::Gpu => list(preference)
            .into_iter()
            .find(|device| device.kind == DeviceChoice::Gpu),
    }
}

/// Opens the device a request asks for. A graphics card that is missing or cannot be used
/// is an [`EngineError::DeviceUnavailable`].
pub(crate) fn open(choice: DeviceChoice, preference: GpuPreference) -> Result<Device, EngineError> {
    match choice {
        DeviceChoice::Cpu => Ok(Device::flex()),
        DeviceChoice::Gpu => gpu(preference)
            .map(|(device, _)| device)
            .map_err(|error| error.unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::DeviceType;

    #[test]
    fn a_program_that_draws_on_the_processor_is_no_graphics_card() {
        // OpenGL does not say of what kind an adapter is. The library guesses it from the name,
        // and it does not know every such program.
        for (kind, name, software) in [
            (DeviceType::Cpu, "llvmpipe (LLVM 20.1.2, 256 bits)", true),
            (DeviceType::Other, "softpipe", true),
            (DeviceType::Other, "Software Rasterizer", true),
            (
                DeviceType::Other,
                "NVIDIA GeForce RTX 3060/PCIe/SSE2",
                false,
            ),
            (DeviceType::DiscreteGpu, "NVIDIA GeForce RTX 3060", false),
        ] {
            let adapter = wgpu::AdapterInfo {
                name: name.to_owned(),
                ..wgpu::AdapterInfo::new(kind, wgpu::Backend::Gl)
            };
            assert_eq!(draws_in_software(&adapter), software, "{name}");
        }
    }
}
