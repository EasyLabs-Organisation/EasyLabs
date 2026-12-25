//! The probes this crate ships.
//!
//! - [`ProcessorProbe`]: threads and instruction sets through the standard library, and on
//!   Windows the size of the main memory.
//! - [`GraphicsProbe`]: the graphics adapters of one interface through `wgpu`, in this
//!   process or, for [`isolated_probes`], in one of its own.
//! - [`SystemProbe`]: what the operating system reports about memory, processor, compute
//!   accelerators (NPUs) and the graphics adapters it lists, also those no graphics
//!   interface reaches. On Windows it asks the CIM service through Windows
//!   PowerShell; on Linux it reads `/proc` and `/sys`; on macOS it asks the kernel; elsewhere
//!   it reports that it does not work there.

#[cfg(test)]
mod answers;
mod command;
mod graphics;
mod isolated;
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
mod processor;
mod system;
mod windows;

pub use graphics::GraphicsProbe;
pub use isolated::answer_as_helper;
pub use processor::ProcessorProbe;
pub use system::SystemProbe;

use crate::Probe;

/// Every probe that applies to this build and operating system: the processor, each
/// graphics interface compiled in, and the operating system query where there is one.
pub fn default_probes() -> Vec<Box<dyn Probe>> {
    with_graphics(GraphicsProbe::for_this_build())
}

/// The same probes, but each graphics interface is asked in a process of its own: a driver
/// that crashes is a probe that failed and does not end this program. That process is this
/// program once more, so its `main` has to begin with [`answer_as_helper`].
pub fn isolated_probes() -> Vec<Box<dyn Probe>> {
    let graphics = GraphicsProbe::for_this_build().into_iter();
    with_graphics(graphics.map(|probe| isolated::IsolatedGraphicsProbe {
        backend: probe.backend,
        helper: None,
    }))
}

/// The processor, the operating system query where there is one, and `graphics`.
fn with_graphics(graphics: impl IntoIterator<Item = impl Probe>) -> Vec<Box<dyn Probe>> {
    let mut probes: Vec<Box<dyn Probe>> = vec![Box::new(ProcessorProbe)];
    if let Some(system) = SystemProbe::for_this_system() {
        probes.push(Box::new(system));
    }
    for probe in graphics {
        probes.push(Box::new(probe));
    }
    probes
}
