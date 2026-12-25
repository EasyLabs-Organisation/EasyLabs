//! The processor as the standard library sees it, and the size of the main memory of Windows.

use crate::model::{Cpu, InstructionSets, ProbeKind, SystemMemory};
use crate::{Findings, Probe, ProbeError};
use std::time::Instant;

/// Reports the threads this process may use and the instruction set extensions that
/// matter for computing on the processor. Works on every system; never fails. On Windows it
/// tells the size of the main memory too: the kernel names it at once, while the helper program
/// of [`SystemProbe`](super::SystemProbe) can take long on a slow computer or be forbidden.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessorProbe;

impl Probe for ProcessorProbe {
    fn kind(&self) -> ProbeKind {
        ProbeKind::Processor
    }

    fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
        let available_threads = std::thread::available_parallelism()
            .ok()
            .and_then(|threads| u32::try_from(threads.get()).ok());
        let checked = instruction_sets();
        let instruction_sets = InstructionSets {
            checked: checked.iter().map(|(name, _)| (*name).to_owned()).collect(),
            present: checked
                .iter()
                .filter(|(_, present)| *present)
                .map(|(name, _)| (*name).to_owned())
                .collect(),
        };
        Ok(Findings {
            cpu: Some(Cpu {
                available_threads,
                instruction_sets,
                ..Cpu::default()
            }),
            memory: memory(),
            ..Findings::default()
        })
    }
}

/// The size of the main memory as the kernel of Windows names it, in whole MiB. How much of it is
/// free is left to the probe of the operating system.
#[cfg(windows)]
fn memory() -> Option<SystemMemory> {
    const BYTES_PER_MIB: u64 = 1024 * 1024;
    let total = easylabs_caps::machine_memory_mib().ok()?;
    Some(SystemMemory {
        total: crate::Memory::ReportedBySystem {
            bytes: total.checked_mul(BYTES_PER_MIB)?,
        },
        ..SystemMemory::default()
    })
}

/// The other systems answer the probe of the operating system without a helper program.
#[cfg(not(windows))]
fn memory() -> Option<SystemMemory> {
    None
}

/// The checked extensions of a 64-bit x86 processor and whether each is present.
#[cfg(target_arch = "x86_64")]
fn instruction_sets() -> Vec<(&'static str, bool)> {
    vec![
        ("sse4.2", std::arch::is_x86_feature_detected!("sse4.2")),
        ("avx", std::arch::is_x86_feature_detected!("avx")),
        ("avx2", std::arch::is_x86_feature_detected!("avx2")),
        ("fma", std::arch::is_x86_feature_detected!("fma")),
        ("f16c", std::arch::is_x86_feature_detected!("f16c")),
        ("avx512f", std::arch::is_x86_feature_detected!("avx512f")),
        ("avx512bw", std::arch::is_x86_feature_detected!("avx512bw")),
        (
            "avx512vnni",
            std::arch::is_x86_feature_detected!("avx512vnni"),
        ),
        (
            "avx512bf16",
            std::arch::is_x86_feature_detected!("avx512bf16"),
        ),
        (
            "avx512fp16",
            std::arch::is_x86_feature_detected!("avx512fp16"),
        ),
        ("avxvnni", std::arch::is_x86_feature_detected!("avxvnni")),
    ]
}

/// The checked extensions of a 64-bit ARM processor and whether each is present.
#[cfg(target_arch = "aarch64")]
fn instruction_sets() -> Vec<(&'static str, bool)> {
    vec![
        ("neon", std::arch::is_aarch64_feature_detected!("neon")),
        ("fp16", std::arch::is_aarch64_feature_detected!("fp16")),
        (
            "dotprod",
            std::arch::is_aarch64_feature_detected!("dotprod"),
        ),
        ("i8mm", std::arch::is_aarch64_feature_detected!("i8mm")),
        ("bf16", std::arch::is_aarch64_feature_detected!("bf16")),
        ("sve", std::arch::is_aarch64_feature_detected!("sve")),
    ]
}

/// No extension is checked on other processors.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn instruction_sets() -> Vec<(&'static str, bool)> {
    Vec::new()
}
