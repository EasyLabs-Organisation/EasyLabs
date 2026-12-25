//! Whether an entry fits the computer: a pure function of what the entry needs and what the
//! computer has, with every reason as data so that the interface can show and translate it.

use serde::{Deserialize, Serialize};
use std::fmt;

/// An operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    /// Microsoft Windows.
    Windows,
    /// Linux.
    Linux,
    /// Apple macOS.
    Macos,
}

impl Os {
    /// The system this program was built for, if it is one of the known ones.
    pub fn current() -> Option<Self> {
        match std::env::consts::OS {
            "windows" => Some(Self::Windows),
            "linux" => Some(Self::Linux),
            "macos" => Some(Self::Macos),
            _ => None,
        }
    }
}

impl fmt::Display for Os {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
        })
    }
}

/// A processor architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Arch {
    /// 64-bit x86, also called AMD64.
    #[serde(rename = "x86_64")]
    X86_64,
    /// 64-bit ARM, also called ARM64.
    #[serde(rename = "aarch64")]
    Aarch64,
}

impl Arch {
    /// The architecture this program was built for, if it is one of the known ones.
    pub fn current() -> Option<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Some(Self::X86_64),
            "aarch64" => Some(Self::Aarch64),
            _ => None,
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::X86_64 => "x86-64",
            Self::Aarch64 => "ARM64",
        })
    }
}

/// The maker of a graphics card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuVendor {
    /// NVIDIA.
    Nvidia,
    /// AMD.
    Amd,
    /// Intel.
    Intel,
}

impl fmt::Display for GpuVendor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
        })
    }
}

/// What an entry needs from the computer. An empty list means "any".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirements {
    /// The systems the entry runs on.
    pub os: Vec<Os>,
    /// The architectures the entry runs on.
    pub arch: Vec<Arch>,
    /// The entry needs a graphics card from one of these makers.
    pub gpu_vendor: Vec<GpuVendor>,
    /// The least main memory the entry needs, in MiB; 0 for no need.
    pub min_memory_mib: u64,
    /// The least memory of its own a graphics card needs for the entry, in MiB; 0 for no
    /// need. Catalogs written before it existed leave it out.
    #[serde(default)]
    pub min_gpu_memory_mib: u64,
}

/// What the computer has. The caller fills it from what it detected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareProfile {
    /// The operating system.
    pub os: Os,
    /// The processor architecture.
    pub arch: Arch,
    /// The makers of the graphics adapters found: every real adapter (a card of its own,
    /// built-in or virtual graphics), also one that is not usable or that only the
    /// operating system lists without a graphics interface reaching it, for a component of
    /// its maker brings its own way to the card. Software renderers do not count. Empty
    /// where no such adapter was found.
    pub gpu_vendors: Vec<GpuVendor>,
    /// The main memory, in MiB.
    pub memory_mib: u64,
    /// The most memory one graphics card has, in MiB; `None` if no card reported it. An
    /// amount nobody reported never counts as enough.
    #[serde(default)]
    pub gpu_memory_mib: Option<u64>,
    /// The free space of the disk the components are written to, in MiB; `None` if it was
    /// not measured. The state of an entry does not hold an unmeasured space against it;
    /// an install measures it itself where the build can, and installs nothing while it is
    /// unknown (see [`Components::install`](crate::Components::install)).
    #[serde(default)]
    pub free_disk_mib: Option<u64>,
}

/// One reason why an entry does not fit the computer.
///
/// [`fmt::Display`] gives an English sentence fragment such as "needs an NVIDIA graphics
/// card"; an interface in another language words it from the fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mismatch {
    /// The entry does not run on this operating system.
    OperatingSystem {
        /// The systems it runs on.
        needed: Vec<Os>,
        /// The system of the computer.
        found: Os,
    },
    /// The entry does not run on this processor.
    Architecture {
        /// The architectures it runs on.
        needed: Vec<Arch>,
        /// The architecture of the computer.
        found: Arch,
    },
    /// The entry needs a graphics card the computer does not have.
    GraphicsCard {
        /// The makers of which one card is needed.
        needed: Vec<GpuVendor>,
    },
    /// The graphics card has too little memory of its own, or nobody reported how much.
    GraphicsMemory {
        /// What the entry needs, in MiB.
        needed_mib: u64,
        /// What the largest card has, in MiB; `None` if no card reported it.
        found_mib: Option<u64>,
    },
    /// The computer has too little main memory.
    Memory {
        /// What the entry needs, in MiB.
        needed_mib: u64,
        /// What the computer has, in MiB.
        found_mib: u64,
    },
    /// The disk has too little free space for what is still to be loaded.
    DiskSpace {
        /// What the entry and the entries it still needs take, in MiB, rounded up.
        needed_mib: u64,
        /// What the disk has free, in MiB.
        free_mib: u64,
    },
}

/// Writes `items` as `a`, `a or b`, `a, b or c`.
fn either<T: fmt::Display>(formatter: &mut fmt::Formatter<'_>, items: &[T]) -> fmt::Result {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            let last = index + 1 == items.len();
            formatter.write_str(if last { " or " } else { ", " })?;
        }
        write!(formatter, "{item}")?;
    }
    Ok(())
}

/// The article before a word in English: "an" before a vowel sound.
fn article(word: &str) -> &'static str {
    match word.chars().next() {
        Some('A' | 'E' | 'I' | 'O' | 'U' | 'N' | 'x') => "an",
        _ => "a",
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OperatingSystem { needed, .. } => {
                formatter.write_str("runs only on ")?;
                either(formatter, needed)
            }
            Self::Architecture { needed, .. } => {
                let first = needed.first().map(ToString::to_string).unwrap_or_default();
                write!(formatter, "needs {} ", article(&first))?;
                either(formatter, needed)?;
                formatter.write_str(" processor")
            }
            Self::GraphicsCard { needed } => match needed.as_slice() {
                [one] => {
                    let name = one.to_string();
                    write!(formatter, "needs {} {name} graphics card", article(&name))
                }
                _ => {
                    formatter.write_str("needs a graphics card from ")?;
                    either(formatter, needed)
                }
            },
            Self::GraphicsMemory {
                needed_mib,
                found_mib,
            } => {
                write!(
                    formatter,
                    "needs at least {needed_mib} MiB of graphics memory; "
                )?;
                match found_mib {
                    Some(found_mib) => write!(formatter, "this computer has {found_mib} MiB"),
                    None => formatter.write_str("how much this computer has is unknown"),
                }
            }
            Self::Memory {
                needed_mib,
                found_mib,
            } => write!(
                formatter,
                "needs at least {needed_mib} MiB of memory; this computer has {found_mib} MiB"
            ),
            Self::DiskSpace {
                needed_mib,
                free_mib,
            } => write!(
                formatter,
                "needs {needed_mib} MiB of free disk space; this computer has {free_mib} MiB free"
            ),
        }
    }
}

/// How an entry fits the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    /// Every reason why it does not fit, in the order system, architecture, graphics card,
    /// graphics memory, memory, disk space; empty if it fits.
    pub mismatches: Vec<Mismatch>,
}

impl Fit {
    /// Whether the entry fits the computer.
    pub fn is_suitable(&self) -> bool {
        self.mismatches.is_empty()
    }
}

/// Holds what an entry needs against what the computer has.
pub fn assess(requirements: &Requirements, profile: &HardwareProfile) -> Fit {
    let mut mismatches = Vec::new();
    if !requirements.os.is_empty() && !requirements.os.contains(&profile.os) {
        mismatches.push(Mismatch::OperatingSystem {
            needed: requirements.os.clone(),
            found: profile.os,
        });
    }
    if !requirements.arch.is_empty() && !requirements.arch.contains(&profile.arch) {
        mismatches.push(Mismatch::Architecture {
            needed: requirements.arch.clone(),
            found: profile.arch,
        });
    }
    let has_card = requirements
        .gpu_vendor
        .iter()
        .any(|vendor| profile.gpu_vendors.contains(vendor));
    if !requirements.gpu_vendor.is_empty() && !has_card {
        mismatches.push(Mismatch::GraphicsCard {
            needed: requirements.gpu_vendor.clone(),
        });
    }
    let needed_gpu = requirements.min_gpu_memory_mib;
    if needed_gpu > 0
        && profile
            .gpu_memory_mib
            .is_none_or(|found| found < needed_gpu)
    {
        mismatches.push(Mismatch::GraphicsMemory {
            needed_mib: needed_gpu,
            found_mib: profile.gpu_memory_mib,
        });
    }
    if profile.memory_mib < requirements.min_memory_mib {
        mismatches.push(Mismatch::Memory {
            needed_mib: requirements.min_memory_mib,
            found_mib: profile.memory_mib,
        });
    }
    Fit { mismatches }
}

/// Holds `needed_bytes`, what is still to be written, against the free space of the disk.
/// A free space that was not measured is not held against it.
pub fn assess_space(needed_bytes: u64, profile: &HardwareProfile) -> Fit {
    const MIB: u64 = 1024 * 1024;
    let mut mismatches = Vec::new();
    if let Some(free_mib) = profile.free_disk_mib
        && u128::from(needed_bytes) > u128::from(free_mib) * u128::from(MIB)
    {
        mismatches.push(Mismatch::DiskSpace {
            needed_mib: needed_bytes.div_ceil(MIB),
            free_mib,
        });
    }
    Fit { mismatches }
}

/// Holds what an entry and everything it depends on need against what the computer has:
/// the entry fits only if all of them fit, and only if the disk has room for `needed_bytes`,
/// what is still to be written. Each reason is named once.
pub(crate) fn assess_all<'a>(
    requirements: impl IntoIterator<Item = &'a Requirements>,
    needed_bytes: u64,
    profile: &HardwareProfile,
) -> Fit {
    let mut mismatches: Vec<Mismatch> = Vec::new();
    for needed in requirements {
        for mismatch in assess(needed, profile).mismatches {
            if !mismatches.contains(&mismatch) {
                mismatches.push(mismatch);
            }
        }
    }
    mismatches.extend(assess_space(needed_bytes, profile).mismatches);
    Fit { mismatches }
}
