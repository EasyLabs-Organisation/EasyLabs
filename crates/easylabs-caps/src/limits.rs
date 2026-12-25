//! The two bounds of a resource cap and their validation.

use crate::CapError;

/// Number of bytes in one MiB.
pub(crate) const BYTES_PER_MIB: usize = 1024 * 1024;

/// The largest memory bound a cap accepts, in MiB (1 TiB).
///
/// It is a bound on what the request can mean, not a safety budget: budgets come from the
/// caller.
pub const MAX_MEMORY_MIB: u32 = 1_048_576;

/// The bounds of a resource cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapLimits {
    /// Share of the whole machine's processor time, in percent (1 to 100). It is a hard
    /// ceiling on processor time across all cores, not a number of cores; on Linux and macOS it
    /// is that share of the cores, rounded down to whole ones, at least one.
    pub cpu_percent: u8,
    /// Committed memory of all capped processes together (on Linux: of each one), in MiB (1
    /// to [`MAX_MEMORY_MIB`]). Committed memory is what the processes have reserved for use,
    /// not what currently sits in physical memory. On macOS it is what they hold together, as the
    /// system counts it for them: with what is compressed and what the graphics uses.
    pub memory_mib: u32,
}

/// Why a cap ended the processes under it by itself; see [`Caps::ended`](crate::Caps::ended).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Together they held more memory than the cap allows.
    OverMemory {
        /// What they held, in MiB.
        held_mib: u64,
        /// The bound, in MiB.
        allowed_mib: u32,
    },
    /// The system did not say any more what they hold, so nothing bounded them.
    Unmeasured,
}

/// [`CapLimits`] in the units of the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeLimits {
    /// Processor share in hundredths of a percent (100 to 10 000).
    pub(crate) cpu_rate: u32,
    /// Memory bound in bytes.
    pub(crate) memory_bytes: usize,
}

impl CapLimits {
    /// Checks both bounds and converts them to the units of the operating system.
    pub(crate) fn to_native(self) -> Result<NativeLimits, CapError> {
        if !(1..=100).contains(&self.cpu_percent) {
            return Err(CapError::CpuPercentOutOfRange {
                value: self.cpu_percent,
            });
        }
        let out_of_range = CapError::MemoryOutOfRange {
            value: self.memory_mib,
            maximum: MAX_MEMORY_MIB,
        };
        if !(1..=MAX_MEMORY_MIB).contains(&self.memory_mib) {
            return Err(out_of_range);
        }
        let memory_bytes = usize::try_from(self.memory_mib)
            .ok()
            .and_then(|mib| mib.checked_mul(BYTES_PER_MIB))
            .ok_or(out_of_range)?;
        Ok(NativeLimits {
            cpu_rate: u32::from(self.cpu_percent) * 100,
            memory_bytes,
        })
    }
}
