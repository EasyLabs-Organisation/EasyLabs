//! The graphics adapters of one interface, through `wgpu`.
//!
//! Each interface gets a probe of its own, so that a driver that fails or hangs on one
//! interface does not hide the adapters of the others. The probe only lists adapters: it
//! opens no device and compiles no shader. `wgpu` reports no memory size for an adapter,
//! so the memory of every sighting is [`Memory::Unknown`]. Names and driver details lose
//! control characters and are cut, as every name a driver reports.

use crate::error::clean_name;
use crate::model::{Backend, Capabilities, GraphicsKind, Memory, ProbeKind};
use crate::{AdapterSighting, Findings, Probe, ProbeError};
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Instant;

/// Lists the graphics adapters reachable through one interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsProbe {
    pub(super) backend: Backend,
}

impl GraphicsProbe {
    /// A probe for `backend`.
    pub fn new(backend: Backend) -> Self {
        Self { backend }
    }

    /// One probe for each interface that this build of `wgpu` offers on this system.
    pub fn for_this_build() -> Vec<Self> {
        let compiled = wgpu::Instance::enabled_backend_features();
        [Backend::Vulkan, Backend::Metal, Backend::Dx12, Backend::Gl]
            .into_iter()
            .filter(|backend| compiled.contains(backends(*backend)))
            .map(Self::new)
            .collect()
    }
}

impl Probe for GraphicsProbe {
    fn kind(&self) -> ProbeKind {
        ProbeKind::Graphics {
            backend: self.backend,
        }
    }

    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        let wanted = backends(self.backend);
        if !wgpu::Instance::enabled_backend_features().contains(wanted) {
            return Err(ProbeError::Unsupported);
        }
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wanted;
        // No validation layers and no debug output, also in a debug build.
        descriptor.flags = wgpu::InstanceFlags::empty();
        let instance = wgpu::Instance::new(descriptor);
        let adapters = block_on(instance.enumerate_adapters(wanted));
        let adapters = adapters
            .iter()
            .filter_map(|adapter| sighting(adapter, self.backend))
            .collect();
        Ok(Findings {
            adapters,
            ..Findings::default()
        })
    }
}

/// The `wgpu` set of interfaces that holds only `backend`.
fn backends(backend: Backend) -> wgpu::Backends {
    match backend {
        Backend::Vulkan => wgpu::Backends::VULKAN,
        Backend::Dx12 => wgpu::Backends::DX12,
        Backend::Metal => wgpu::Backends::METAL,
        Backend::Gl => wgpu::Backends::GL,
    }
}

/// What `adapter` reports, if it was reached through `expected`.
fn sighting(adapter: &wgpu::Adapter, expected: Backend) -> Option<AdapterSighting> {
    let info = adapter.get_info();
    let backend = match info.backend {
        wgpu::Backend::Vulkan => Backend::Vulkan,
        wgpu::Backend::Dx12 => Backend::Dx12,
        wgpu::Backend::Metal => Backend::Metal,
        wgpu::Backend::Gl => Backend::Gl,
        _ => return None,
    };
    if backend != expected {
        return None;
    }
    let kind = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => GraphicsKind::Discrete,
        wgpu::DeviceType::IntegratedGpu => GraphicsKind::Integrated,
        wgpu::DeviceType::VirtualGpu => GraphicsKind::Virtual,
        wgpu::DeviceType::Cpu => GraphicsKind::Software,
        wgpu::DeviceType::Other => GraphicsKind::Other,
    };
    let features = adapter.features();
    let limits = adapter.limits();
    let downlevel = adapter.get_downlevel_capabilities();
    let capabilities = Capabilities {
        compute_shaders: downlevel
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS),
        shader_f16: features.contains(wgpu::Features::SHADER_F16),
        shader_f64: features.contains(wgpu::Features::SHADER_F64),
        shader_int64: features.contains(wgpu::Features::SHADER_INT64),
        subgroups: features.contains(wgpu::Features::SUBGROUP),
        timestamp_query: features.contains(wgpu::Features::TIMESTAMP_QUERY),
        max_storage_buffers_per_shader_stage: limits.max_storage_buffers_per_shader_stage,
        max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
        max_buffer_size: limits.max_buffer_size,
        max_compute_invocations_per_workgroup: limits.max_compute_invocations_per_workgroup,
        max_compute_workgroup_storage_size: limits.max_compute_workgroup_storage_size,
    };
    let pci_bus_id = Some(info.device_pci_bus_id.trim().to_owned()).filter(|bus| !bus.is_empty());
    Some(AdapterSighting {
        backend,
        name: clean_name(&info.name),
        vendor_id: info.vendor,
        device_id: info.device,
        kind,
        pci_bus_id,
        driver: clean_name(&info.driver),
        driver_info: clean_name(&info.driver_info),
        capabilities,
        memory: Memory::Unknown,
    })
}

/// Wakes the thread that waits in [`block_on`].
struct ThreadWaker(std::thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` to its end on this thread. Native `wgpu` answers at once; the loop only
/// guards against a future that is not ready on its first poll.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::park(),
        }
    }
}
