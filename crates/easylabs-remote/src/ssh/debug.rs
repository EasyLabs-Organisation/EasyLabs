//! The debug output of the SSH types: numbers, switches and whether a value is set; never
//! a name of the machine or the account, a folder, a file or the argument list of the
//! client.

use super::{
    SshRuntime,
    target::{SshSettings, SshTarget},
};
use std::fmt;

/// Stands for a value that is set but not shown.
const HIDDEN: &str = "<hidden>";

fn set<T>(value: Option<&T>) -> Option<&'static str> {
    value.map(|_| HIDDEN)
}

impl fmt::Debug for SshTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshTarget")
            .field("host", &HIDDEN)
            .field("port", &self.port)
            .field("user", &HIDDEN)
            .field("key_file", &set(self.key_file.as_ref()))
            .field("work_dir", &HIDDEN)
            .finish()
    }
}

impl fmt::Debug for SshSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshSettings")
            .field("client", &HIDDEN)
            .field("known_hosts_file", &set(self.known_hosts_file.as_ref()))
            .field("user_config", &set(self.user_config.as_ref()))
            .field("alive_interval", &self.alive_interval)
            .field("alive_count", &self.alive_count)
            .field("diagnostic_bytes", &self.diagnostic_bytes)
            .field("io_step_bytes", &self.io_step_bytes)
            .field("max_transfer_bytes", &self.max_transfer_bytes)
            .finish()
    }
}

impl fmt::Debug for SshRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshRuntime")
            .field("target", &self.target)
            .field("settings", &self.settings)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}
