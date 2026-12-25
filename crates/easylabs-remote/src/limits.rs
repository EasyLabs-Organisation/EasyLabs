//! Every bound of this crate, in one place.
//!
//! The time limits, sizes and repetitions are the caller's ([`RemoteLimits`]); the caller
//! fills them, for example from the safety profile. A few counts that a remote could
//! otherwise drive without end are fixed here: the pages and entries of a list, the
//! checkpoints a follow remembers, the times one transfer is continued, the length of a
//! name of a remote (the length of a free text of a remote is
//! [`RemoteText::MAX_BYTES`](crate::RemoteText::MAX_BYTES)). Every loop that a remote can
//! keep going ends at one of these bounds or at one of the caller's.

use crate::{OutputLine, RemoteError};
use std::time::Duration;

/// The most pages of one list of the API (the machines of the account).
pub(crate) const MAX_LIST_PAGES: usize = 64;

/// The most machines one list may hold, all its pages together.
pub(crate) const MAX_LISTED_MACHINES: usize = 1024;

/// How many of the latest checkpoints a follow remembers: for a start that resumes from
/// one, and in the outcome. A resume from an older one counts as a contradiction.
pub(crate) const REMEMBERED_CHECKPOINTS: usize = 1024;

/// The most times one transfer is continued after a break, with or without progress.
pub(crate) const MAX_TRANSFER_RESUMES: u32 = 1024;

/// How many times [`RemoteLimits::request_timeout`] a short command of a run may take in
/// all, whatever it prints: once for the way to the machine (a kernel of its own, or the
/// check of the client), once for the check of its shell, once for its answer.
const SHORT_COMMAND_REQUESTS: u32 = 3;

/// The longest name a remote gives a machine, a kernel, a system image or a graphics
/// card, in bytes.
pub(crate) const MAX_REMOTE_NAME_BYTES: usize = 255;

/// Counts the output of a command that should be short against
/// [`RemoteLimits::max_response_bytes`]: a machine that prints without end is cut off
/// instead of filling the memory or keeping the caller waiting.
pub(crate) struct Budget {
    left: u64,
}

impl Budget {
    pub(crate) fn new(limits: &RemoteLimits) -> Self {
        Self::with_max(limits.max_response_bytes)
    }

    /// A budget of `max` bytes (the caller took it from [`RemoteLimits::max_response_bytes`]).
    pub(crate) fn with_max(max: u64) -> Self {
        Self { left: max }
    }

    /// Takes `bytes` bytes; the error once the output is longer than allowed.
    pub(crate) fn take_bytes(&mut self, bytes: usize) -> Result<(), RemoteError> {
        let size = u64::try_from(bytes).unwrap_or(u64::MAX);
        match self.left.checked_sub(size) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => Err(RemoteError::protocol(
                "a short command printed more than the limit max_response_bytes",
            )),
        }
    }

    /// Takes one line and its line break.
    pub(crate) fn take(&mut self, line: &OutputLine) -> Result<(), RemoteError> {
        let text = match line {
            OutputLine::Stdout(text) | OutputLine::Stderr(text) => text,
        };
        self.take_bytes(text.len().saturating_add(1))
    }
}

/// How often and how patiently a failed request is repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// How many times a request is sent at most, the first time included. At least 1.
    pub attempts: u32,
    /// The pause before the second attempt; it doubles for each further attempt.
    pub first_delay: Duration,
    /// The longest pause between two attempts.
    pub max_delay: Duration,
}

impl RetryPolicy {
    /// The pause before attempt `attempt` (counted from 1 for the first repetition).
    pub(crate) fn delay(&self, attempt: u32) -> Duration {
        let factor = 1u32
            .checked_shl(attempt.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.first_delay
            .checked_mul(factor)
            .unwrap_or(self.max_delay)
            .min(self.max_delay)
    }
}

/// Every bound of a remote runtime. There are no built-in values: the caller fills them,
/// for example from the safety profile, so that nothing waits or grows without a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteLimits {
    /// The longest wait for a connection to be set up (TCP and TLS).
    pub connect_timeout: Duration,
    /// The longest time for one request of the API or the sign-in, answer included, and for
    /// one short command over SSH. A short command of a run (starting it, asking it to stop)
    /// gets three times as much, with the way to the machine. It has to be longer than
    /// [`RemoteLimits::operation_wait`].
    pub request_timeout: Duration,
    /// The longest time a transfer may go without a byte of the file moving. What the
    /// machine says meanwhile does not count.
    pub transfer_stall_timeout: Duration,
    /// The longest time a running command may go without any message of its own: a whole
    /// line of output (a heartbeat is one) or its status. After it the connection counts as
    /// broken. A line that never ends and the pings of the connection do not count.
    pub output_idle_timeout: Duration,
    /// The longest time a machine may take to compute the checksum of a file. It says nothing
    /// meanwhile, and a large file takes minutes, so this has to be much longer than
    /// [`RemoteLimits::output_idle_timeout`]: long enough for a file of
    /// [`RemoteLimits::max_transfer_bytes`] on a slow disk.
    pub checksum_timeout: Duration,
    /// How often waiting loops look at the cancel signal and for new data.
    pub poll_interval: Duration,
    /// The longest wait for the person to finish the sign-in in the browser.
    pub sign_in_timeout: Duration,
    /// The longest wait for a new machine.
    pub create_timeout: Duration,
    /// How long one wait call for a long-running operation may last on the server.
    pub operation_wait: Duration,
    /// How long before its end a token is renewed.
    pub token_refresh_margin: Duration,
    /// The largest answer of the API, in bytes.
    pub max_response_bytes: u64,
    /// The longest line of output, in bytes.
    pub max_line_bytes: usize,
    /// The bytes of a file sent in one upload request (Colab asks for less than 50 MB).
    pub upload_chunk_bytes: usize,
    /// The largest file moved in one upload or download, in bytes. A download is held
    /// against it before each byte is written, also when the machine names no length.
    pub max_transfer_bytes: u64,
    /// Repetition of requests that failed for a passing reason (rate limit, busy server,
    /// broken connection, cut piece of a transfer).
    pub retry: RetryPolicy,
}

impl RemoteLimits {
    /// The longest time for a short command of a run, everything included.
    pub(crate) fn short_command(&self) -> Duration {
        self.request_timeout.saturating_mul(SHORT_COMMAND_REQUESTS)
    }

    /// Checks that the limits can work together.
    pub fn check(&self) -> Result<(), RemoteError> {
        let fail = |field, reason| Err(RemoteError::Limits { field, reason });
        let positive = [
            ("connect_timeout", self.connect_timeout),
            ("request_timeout", self.request_timeout),
            ("transfer_stall_timeout", self.transfer_stall_timeout),
            ("output_idle_timeout", self.output_idle_timeout),
            ("checksum_timeout", self.checksum_timeout),
            ("poll_interval", self.poll_interval),
            ("sign_in_timeout", self.sign_in_timeout),
            ("create_timeout", self.create_timeout),
            ("operation_wait", self.operation_wait),
        ];
        for (field, value) in positive {
            if value.is_zero() {
                return fail(field, "has to be longer than zero");
            }
        }
        if self.operation_wait >= self.request_timeout {
            return fail("operation_wait", "has to be shorter than request_timeout");
        }
        if self.poll_interval >= self.output_idle_timeout {
            return fail(
                "poll_interval",
                "has to be shorter than output_idle_timeout",
            );
        }
        if self.max_response_bytes == 0 {
            return fail("max_response_bytes", "has to be at least 1");
        }
        if self.max_line_bytes == 0 {
            return fail("max_line_bytes", "has to be at least 1");
        }
        if self.upload_chunk_bytes == 0 {
            return fail("upload_chunk_bytes", "has to be at least 1");
        }
        if self.max_transfer_bytes == 0 {
            return fail("max_transfer_bytes", "has to be at least 1");
        }
        if self.retry.attempts == 0 {
            return fail("retry.attempts", "has to be at least 1");
        }
        Ok(())
    }

    /// Limits for the unit tests of this crate.
    #[cfg(test)]
    pub(crate) fn for_unit_tests() -> Self {
        Self {
            connect_timeout: Duration::from_millis(7_500),
            request_timeout: Duration::from_secs(10),
            transfer_stall_timeout: Duration::from_secs(5),
            output_idle_timeout: Duration::from_secs(2),
            checksum_timeout: Duration::from_secs(20),
            poll_interval: Duration::from_millis(10),
            sign_in_timeout: Duration::from_secs(10),
            create_timeout: Duration::from_secs(10),
            operation_wait: Duration::from_secs(1),
            token_refresh_margin: Duration::from_secs(60),
            max_response_bytes: 1 << 20,
            max_line_bytes: 64 * 1024,
            upload_chunk_bytes: 10_000,
            max_transfer_bytes: 1 << 20,
            retry: RetryPolicy {
                attempts: 3,
                first_delay: Duration::from_millis(10),
                max_delay: Duration::from_millis(40),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RetryPolicy;
    use std::time::Duration;

    #[test]
    fn delays_double_up_to_the_largest() {
        let policy = RetryPolicy {
            attempts: 10,
            first_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(500),
        };
        let delays: Vec<u128> = (1..=5).map(|n| policy.delay(n).as_millis()).collect();
        assert_eq!(delays, [100, 200, 400, 500, 500]);
        assert_eq!(policy.delay(200), Duration::from_millis(500));
    }
}
