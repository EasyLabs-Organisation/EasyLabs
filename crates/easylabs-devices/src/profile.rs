//! Filling the [`HardwareProfile`] that `easylabs-components` checks catalog entries
//! against.

use crate::DevicesError;
use crate::model::{GraphicsKind, Inventory, Vendor};
use easylabs_components::{GpuVendor, HardwareProfile};

/// The hardware profile of `inventory`.
///
/// The graphics makers are those of every real adapter found (a card of its own, built-in
/// or virtual graphics), whatever the verdict of the engine rules: a compute component of
/// a maker brings its own way to the card, so an NVIDIA card whose Vulkan driver fails
/// still makes the NVIDIA component fit, and so does one that the operating system lists
/// without the driver of its maker. Software renderers do not count. The graphics memory is
/// the most memory one real adapter reported; `None` if none reported any.
///
/// # Errors
///
/// [`DevicesError::ProfileIncomplete`] if the system, the architecture or the total main
/// memory is unknown.
pub fn hardware_profile(inventory: &Inventory) -> Result<HardwareProfile, DevicesError> {
    let os = inventory.os.ok_or(DevicesError::ProfileIncomplete {
        missing: "operating system",
    })?;
    let arch = inventory.arch.ok_or(DevicesError::ProfileIncomplete {
        missing: "processor architecture",
    })?;
    let memory = inventory
        .memory
        .total
        .bytes()
        .ok_or(DevicesError::ProfileIncomplete {
            missing: "main memory",
        })?;
    let mut gpu_vendors = Vec::new();
    let mut gpu_memory: Option<u64> = None;
    for device in &inventory.graphics {
        // The operating system lists only real adapters on PCI, also those that no
        // interface reaches because the driver of their maker is missing.
        let real = matches!(
            device.kind,
            GraphicsKind::Discrete | GraphicsKind::Integrated | GraphicsKind::Virtual
        ) || (device.listed_by_system.is_some()
            && device.kind != GraphicsKind::Software);
        let vendor = match device.vendor {
            Vendor::Nvidia => Some(GpuVendor::Nvidia),
            Vendor::Amd => Some(GpuVendor::Amd),
            Vendor::Intel => Some(GpuVendor::Intel),
            _ => None,
        };
        if real && let Some(bytes) = device.memory.bytes() {
            gpu_memory = Some(gpu_memory.map_or(bytes, |most| most.max(bytes)));
        }
        if let Some(vendor) = vendor.filter(|_| real)
            && !gpu_vendors.contains(&vendor)
        {
            gpu_vendors.push(vendor);
        }
    }
    gpu_vendors.sort();
    Ok(HardwareProfile {
        os,
        arch,
        gpu_vendors,
        memory_mib: memory / (1024 * 1024),
        gpu_memory_mib: gpu_memory.map(|bytes| bytes / (1024 * 1024)),
        // The free space belongs to the folder something is written to; the caller who
        // knows the folder measures it.
        free_disk_mib: None,
    })
}
