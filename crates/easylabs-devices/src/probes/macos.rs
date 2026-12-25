//! What the kernel of macOS reports, asked by name as the program `sysctl` does.
//!
//! - `hw.memsize`: the main memory. Free for a new program are the pages nobody uses, those
//!   that only repeat a file and those their program can do without (`vm.page_free_count`,
//!   `vm.page_pageable_external_count`, `vm.page_purgeable_count`), each of `hw.pagesize`
//!   bytes.
//! - `machdep.cpu.brand_string`, `hw.physicalcpu_max`, `hw.logicalcpu_max`: the name of the
//!   processor and its cores. It reports no maker apart from its name.
//! - Graphics adapters are listed only where they are on PCI, and a Mac with an Apple chip has
//!   none there: its graphics are part of the chip, and Metal reaches them.
//! - Compute accelerators (the Neural Engine) are listed nowhere a program may ask, so that
//!   part stays unknown.
//!
//! A name the kernel does not answer leaves its part unknown; the others still count.

use crate::error::clean_name;
use crate::model::{Cpu, Memory, SystemMemory, SystemPart};
use crate::{Findings, ProbeError};
use std::ffi::CStr;

/// The kernel as the probe asks it: for a number and for a text, none where it keeps no such
/// thing under a name.
pub(crate) struct Kernel<'a> {
    pub(crate) number: &'a dyn Fn(&CStr) -> Option<u64>,
    pub(crate) text: &'a dyn Fn(&CStr) -> Option<String>,
}

/// Reads memory and processor from `kernel`.
///
/// # Errors
///
/// [`ProbeError::Unsupported`] if the kernel answers for neither of them.
pub(crate) fn read(kernel: &Kernel<'_>) -> Result<Findings, ProbeError> {
    let number = |name: &CStr| (kernel.number)(name).filter(|number| *number > 0);
    let count = |name: &CStr| number(name).and_then(|number| u32::try_from(number).ok());
    let memory = number(c"hw.memsize").map(|bytes| SystemMemory {
        total: Memory::ReportedBySystem { bytes },
        available: free_bytes(kernel).map_or(Memory::Unknown, |free| Memory::ReportedBySystem {
            bytes: free.min(bytes),
        }),
    });
    let cpu = Cpu {
        name: (kernel.text)(c"machdep.cpu.brand_string")
            .map(|name| clean_name(&name))
            .filter(|name| !name.is_empty()),
        physical_cores: count(c"hw.physicalcpu_max"),
        logical_processors: count(c"hw.logicalcpu_max"),
        ..Cpu::default()
    };
    let cpu = Some(cpu).filter(|cpu| *cpu != Cpu::default());
    let mut undetermined = Vec::new();
    if memory.is_none() {
        undetermined.push(SystemPart::MainMemory);
    }
    if cpu.is_none() {
        undetermined.push(SystemPart::Processor);
    }
    if undetermined.len() == 2 {
        return Err(ProbeError::Unsupported);
    }
    undetermined.push(SystemPart::Accelerators);
    Ok(Findings {
        cpu,
        memory,
        undetermined,
        ..Findings::default()
    })
}

/// The memory a new program could have without another one losing any, in bytes.
fn free_bytes(kernel: &Kernel<'_>) -> Option<u64> {
    let pages = [
        c"vm.page_free_count",
        c"vm.page_pageable_external_count",
        c"vm.page_purgeable_count",
    ];
    let pages = pages
        .into_iter()
        .try_fold(0_u64, |sum, name| sum.checked_add((kernel.number)(name)?))?;
    pages.checked_mul((kernel.number)(c"hw.pagesize")?)
}

#[cfg(test)]
mod tests {
    use super::{Kernel, read};
    use crate::model::{Memory, SystemPart};
    use crate::{Findings, ProbeError};

    /// What the kernel of a small Mac answers.
    const NUMBERS: [(&str, u64); 7] = [
        ("hw.memsize", 8 << 30),
        ("hw.pagesize", 16_384),
        ("hw.physicalcpu_max", 8),
        ("hw.logicalcpu_max", 8),
        ("vm.page_free_count", 1_000),
        ("vm.page_pageable_external_count", 100_000),
        ("vm.page_purgeable_count", 0),
    ];

    /// The findings of a kernel that keeps `NUMBERS` and the name of the processor, but
    /// nothing under the names in `without`.
    fn findings(without: &[&str]) -> Result<Findings, ProbeError> {
        let known = |name: &std::ffi::CStr| {
            let name = name.to_str().unwrap().to_owned();
            (!without.contains(&name.as_str())).then_some(name)
        };
        read(&Kernel {
            number: &|name| {
                let name = known(name)?;
                NUMBERS
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, number)| *number)
            },
            text: &|name| {
                (known(name)? == "machdep.cpu.brand_string").then(|| "Apple M2\n".to_owned())
            },
        })
    }

    #[test]
    fn memory_and_processor_are_read_and_accelerators_stay_unknown() {
        let found = findings(&[]).unwrap();
        let memory = found.memory.unwrap();
        assert_eq!(memory.total, Memory::ReportedBySystem { bytes: 8 << 30 });
        assert_eq!(
            memory.available,
            Memory::ReportedBySystem {
                bytes: 101_000 * 16_384
            }
        );
        let cpu = found.cpu.unwrap();
        assert_eq!(cpu.name.as_deref(), Some("Apple M2"));
        assert_eq!(cpu.physical_cores, Some(8));
        assert_eq!(cpu.logical_processors, Some(8));
        assert_eq!(found.undetermined, [SystemPart::Accelerators]);
        assert!(found.listed_adapters.is_empty());
    }

    #[test]
    fn what_the_kernel_does_not_answer_is_unknown_and_the_rest_counts() {
        let found = findings(&["vm.page_purgeable_count", "hw.physicalcpu_max"]).unwrap();
        assert_eq!(found.memory.unwrap().available, Memory::Unknown);
        assert_eq!(found.cpu.unwrap().physical_cores, None);

        let found = findings(&["hw.memsize"]).unwrap();
        assert!(found.memory.is_none());
        assert_eq!(
            found.undetermined,
            [SystemPart::MainMemory, SystemPart::Accelerators]
        );

        let error = findings(&[
            "hw.memsize",
            "machdep.cpu.brand_string",
            "hw.physicalcpu_max",
            "hw.logicalcpu_max",
        ])
        .unwrap_err();
        assert_eq!(error.code(), "EL-DEVICES-101");
    }
}
