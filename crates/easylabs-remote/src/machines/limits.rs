//! The limits the programs of EasyLabs work with on a machine of the user.

use crate::{FollowSettings, RemoteLimits, RetryPolicy, SshSettings};
use std::{path::PathBuf, time::Duration};

/// The largest file that goes to a machine or comes from it.
const LARGEST_FILE_BYTES: u64 = 64 << 30;

/// How many broken connections in a row are repaired before a run is let go of: with the pauses
/// of [`limits`] about four minutes of a connection that does not come back.
pub(super) const MAX_RECONNECTS: u32 = 10;
/// How long a run that was asked to stop is followed on. It ends its step and saves a last
/// checkpoint first, which then has to come over the line.
pub(super) const CANCEL_GRACE: Duration = Duration::from_secs(15 * 60);
/// How often the worker says something.
pub(super) const FOLLOW: FollowSettings = FollowSettings {
    heartbeat: Duration::from_secs(5),
    resources_every: Duration::from_secs(2),
};

/// Limits that are generous for a slow line and a busy machine, and still end every wait.
pub(super) fn limits() -> RemoteLimits {
    let second = Duration::from_secs(1);
    RemoteLimits {
        connect_timeout: 20 * second,
        request_timeout: 60 * second,
        transfer_stall_timeout: 60 * second,
        output_idle_timeout: 30 * second,
        // The largest file from a disk that reads 20 MB per second.
        checksum_timeout: 3_600 * second,
        poll_interval: Duration::from_millis(50),
        sign_in_timeout: 300 * second,
        create_timeout: 600 * second,
        operation_wait: 30 * second,
        token_refresh_margin: 60 * second,
        max_response_bytes: 4 << 20,
        // An event is at most a million bytes; its frame adds a few.
        max_line_bytes: 1 << 20,
        upload_chunk_bytes: 8 << 20,
        max_transfer_bytes: LARGEST_FILE_BYTES,
        retry: RetryPolicy {
            attempts: 5,
            first_delay: second,
            max_delay: 30 * second,
        },
    }
}

/// How the SSH client `client` is run.
pub(super) fn settings(client: PathBuf) -> SshSettings {
    SshSettings {
        client,
        known_hosts_file: None,
        user_config: None,
        alive_interval: Duration::from_secs(10),
        alive_count: 3,
        diagnostic_bytes: 64 * 1024,
        io_step_bytes: 256 * 1024,
        max_transfer_bytes: LARGEST_FILE_BYTES,
    }
}

#[cfg(test)]
mod tests {
    use super::{FOLLOW, LARGEST_FILE_BYTES, limits, settings};
    use easylabs_ir::MAX_JSON_BYTES;

    #[test]
    fn the_limits_fit_together() {
        let limits = limits();
        limits.check().expect("limits");
        assert!(FOLLOW.heartbeat * 3 < limits.output_idle_timeout);
        assert!(limits.max_line_bytes > MAX_JSON_BYTES + 64);
        assert_eq!(limits.max_transfer_bytes, LARGEST_FILE_BYTES);
        let settings = settings("ssh".into());
        assert_eq!(settings.max_transfer_bytes, LARGEST_FILE_BYTES);
        assert_eq!(settings.user_config, None);
    }
}
