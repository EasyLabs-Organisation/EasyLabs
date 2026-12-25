//! What the operating system reports about memory, processor and accelerators.

#[cfg(target_os = "macos")]
use super::macos;
use super::{command, linux, windows};
use crate::model::ProbeKind;
use crate::{Findings, Probe, ProbeError};
use std::path::PathBuf;
use std::time::Instant;

/// Where a [`SystemProbe`] asks.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    /// The CIM service of Windows, through Windows PowerShell: the one in the Windows
    /// folder (`None`) or the program given.
    WindowsCim { powershell: Option<PathBuf> },
    /// The system files of Linux below this root folder.
    LinuxFiles { root: PathBuf },
    /// The kernel of macOS, by the names of `sysctl`.
    MacKernel,
    /// No source: this system has none this crate knows.
    Unsupported,
}

/// Asks the operating system for main memory, processor details, compute accelerators
/// (NPUs) and the graphics adapters it lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemProbe {
    source: Source,
}

impl SystemProbe {
    /// The probe for the system this program runs on. On Windows, Linux and macOS it asks the
    /// system; elsewhere (FreeBSD, for example) it fails with [`ProbeError::Unsupported`],
    /// so that the inventory says what was not looked at instead of finding nothing. Always
    /// `Some`; the `Option` is kept for callers of earlier versions.
    ///
    /// On Windows it runs the Windows PowerShell in the Windows folder as the kernel names
    /// it. The environment variables `SystemRoot` and `windir` are not consulted: whoever
    /// starts this program can set them to any folder. When the Windows folder cannot be
    /// found, the probe fails with [`ProbeError::Start`] and the failure is reported.
    pub fn for_this_system() -> Option<Self> {
        if cfg!(windows) {
            Some(Self {
                source: Source::WindowsCim { powershell: None },
            })
        } else if cfg!(target_os = "linux") {
            Some(Self::linux_files(PathBuf::from("/")))
        } else if cfg!(target_os = "macos") {
            Some(Self {
                source: Source::MacKernel,
            })
        } else {
            Some(Self::unsupported())
        }
    }

    /// Asks the CIM service of Windows through the Windows PowerShell at `powershell`.
    /// The program is stopped at the deadline of the probe. It gets an environment built
    /// from the Windows folder alone, as with [`Self::for_this_system`].
    pub fn windows_cim(powershell: PathBuf) -> Self {
        Self {
            source: Source::WindowsCim {
                powershell: Some(powershell),
            },
        }
    }

    /// Reads the Linux system files `proc/meminfo`, `proc/cpuinfo`, `sys/class/accel` and
    /// `sys/bus/pci/devices` below `root`, which is `/` on a real system.
    pub fn linux_files(root: PathBuf) -> Self {
        Self {
            source: Source::LinuxFiles { root },
        }
    }

    /// A probe for a system this crate cannot ask: it always fails with
    /// [`ProbeError::Unsupported`].
    pub fn unsupported() -> Self {
        Self {
            source: Source::Unsupported,
        }
    }
}

impl Probe for SystemProbe {
    fn kind(&self) -> ProbeKind {
        ProbeKind::System
    }

    fn run(&self, deadline: Instant) -> Result<Findings, ProbeError> {
        self.look(deadline).map_err(ProbeError::cleaned)
    }
}

impl SystemProbe {
    /// What [`Probe::run`] does, with errors not cleaned yet.
    fn look(&self, deadline: Instant) -> Result<Findings, ProbeError> {
        match &self.source {
            Source::WindowsCim { powershell } => {
                let folder = windows::folder().map_err(|detail| ProbeError::Start {
                    program: "powershell.exe".to_owned(),
                    detail,
                })?;
                let program = powershell
                    .clone()
                    .unwrap_or_else(|| windows::powershell(&folder));
                let answer = command::run(
                    &program,
                    &windows::ARGUMENTS,
                    &windows::environment(&folder),
                    deadline,
                )?;
                windows::parse(&answer)
            }
            Source::LinuxFiles { root } => linux::read(root),
            Source::MacKernel => ask_mac_kernel(),
            Source::Unsupported => Err(ProbeError::Unsupported),
        }
    }
}

/// What the kernel of macOS says about this machine.
#[cfg(target_os = "macos")]
fn ask_mac_kernel() -> Result<Findings, ProbeError> {
    use easylabs_caps::sysctl;
    macos::read(&macos::Kernel {
        number: &|name| sysctl::number(name).ok(),
        text: &|name| sysctl::text(name).ok(),
    })
}

/// No other system has that kernel.
#[cfg(not(target_os = "macos"))]
fn ask_mac_kernel() -> Result<Findings, ProbeError> {
    Err(ProbeError::Unsupported)
}
