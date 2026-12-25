//! The free space of the disk, asked of the operating system.

use super::FreeSpace;
use std::{io, path::Path};

/// Asks the operating system how much the calling user can still write on a disk:
/// `GetDiskFreeSpaceExW` on Windows, `df -P -k` elsewhere (see
/// [`easylabs_caps::free_disk_bytes`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFreeSpace;

impl FreeSpace for SystemFreeSpace {
    fn available_bytes(&self, folder: &Path) -> io::Result<u64> {
        easylabs_caps::free_disk_bytes(folder)
    }
}
