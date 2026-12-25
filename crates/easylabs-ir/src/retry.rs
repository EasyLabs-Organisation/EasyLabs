//! Trying a step of a write again while another program holds a file for a moment.
//!
//! On Windows a virus scanner, an indexer or a backup program often opens a file right
//! after it was closed, without sharing the right to delete or rename it. While it holds
//! the file, renaming or replacing it fails with "access denied" (os error 5) or a sharing
//! violation (os error 32), and a moment later it works. [`RetryLimits`] says how long a
//! write keeps trying.

use std::{
    io::{self, ErrorKind},
    thread,
    time::{Duration, Instant},
};

/// How often in a row a read that was interrupted before it read anything is tried again.
/// A reader interrupted more often than that without anything read in between fails with
/// the interruption, so that no read is tried again without end.
pub const MAX_INTERRUPTIONS: u32 = 64;

/// Reads into `buffer` as [`Read::read`](std::io::Read::read) does, trying a read that was
/// interrupted before it read anything again, at most [`MAX_INTERRUPTIONS`] times in a
/// row; then the interruption is the error.
pub fn read_retrying(reader: &mut impl io::Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut interrupted = 0_u32;
    loop {
        match reader.read(buffer) {
            Err(error) if error.kind() == ErrorKind::Interrupted => {
                if interrupted >= MAX_INTERRUPTIONS {
                    return Err(error);
                }
                interrupted += 1;
            }
            done => return done,
        }
    }
}

/// How long a write keeps trying a step that another program holds up.
///
/// Only errors that can pass by themselves are tried again, told apart by the kind the
/// operating system reports, never by the text of a message: on Windows "access denied"
/// (5), a sharing violation (32) and a lock violation (33); everywhere an interrupted call
/// and a busy resource. Every other error ends the write at once.
///
/// An "access denied" that does not pass, for example for a file that is read-only, is
/// tried until `total` has passed and then reported; it costs time, not correctness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryLimits {
    /// The longest time, from the first try on, after which no further try starts.
    pub total: Duration,
    /// The pause before the second try. Each further pause is twice the one before.
    pub first_pause: Duration,
    /// The longest single pause.
    pub longest_pause: Duration,
}

impl RetryLimits {
    /// Thirty seconds in all, for the step that gives a finished folder of large files its
    /// name. A scanner that still reads one of the files holds the whole folder, and it
    /// reads a file of many gigabytes for longer than the default waits; giving up would
    /// throw away everything the folder took to make.
    pub const LARGE_FOLDER: Self = Self {
        total: Duration::from_secs(30),
        first_pause: Duration::from_millis(5),
        longest_pause: Duration::from_millis(500),
    };

    /// One try and no second: an error that might pass is reported at once.
    pub const NONE: Self = Self {
        total: Duration::ZERO,
        first_pause: Duration::ZERO,
        longest_pause: Duration::ZERO,
    };
}

impl Default for RetryLimits {
    /// Five seconds in all, with pauses from 5 ms growing to 200 ms: long enough for a
    /// scanner to finish with a file of ordinary size, short enough that a file that stays
    /// locked is reported while the person still waits for it.
    fn default() -> Self {
        Self {
            total: Duration::from_secs(5),
            first_pause: Duration::from_millis(5),
            longest_pause: Duration::from_millis(200),
        }
    }
}

/// Windows error codes that can pass by themselves: `ERROR_ACCESS_DENIED`,
/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
#[cfg(windows)]
const PASSING_WINDOWS_ERRORS: [i32; 3] = [5, 32, 33];

/// Whether `error` can pass by itself, so that trying the same step again may succeed.
pub(crate) fn may_pass(error: &io::Error) -> bool {
    #[cfg(windows)]
    let held = error
        .raw_os_error()
        .is_some_and(|code| PASSING_WINDOWS_ERRORS.contains(&code));
    #[cfg(not(windows))]
    let held = false;
    held || matches!(
        error.kind(),
        ErrorKind::Interrupted | ErrorKind::ResourceBusy
    )
}

/// The outcome of a step that was tried one or more times.
pub(crate) struct Tried<T> {
    /// The result of the last try.
    pub(crate) result: io::Result<T>,
    /// How many times the step was tried, at least 1.
    pub(crate) attempts: u32,
}

/// Runs `step` until it succeeds, fails with an error that does not pass by itself
/// ([`may_pass`]), or `limits.total` has passed since the first try.
pub(crate) fn retry<T>(limits: &RetryLimits, mut step: impl FnMut() -> io::Result<T>) -> Tried<T> {
    let started = Instant::now();
    let mut pause = limits.first_pause.min(limits.longest_pause);
    let mut attempts: u32 = 0;
    loop {
        attempts = attempts.saturating_add(1);
        let result = step();
        let left = limits.total.saturating_sub(started.elapsed());
        match result {
            Err(error) if may_pass(&error) && !left.is_zero() => {
                thread::sleep(pause.min(left));
                pause = pause.saturating_mul(2).min(limits.longest_pause);
            }
            result => return Tried { result, attempts },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RetryLimits, may_pass, retry};
    use std::{
        cell::Cell,
        io::{Error, ErrorKind},
        time::{Duration, Instant},
    };

    #[test]
    fn only_errors_that_can_pass_are_tried_again() {
        for kind in [ErrorKind::Interrupted, ErrorKind::ResourceBusy] {
            assert!(may_pass(&Error::from(kind)), "{kind:?}");
        }
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::AlreadyExists,
            ErrorKind::InvalidInput,
            ErrorKind::Other,
        ] {
            assert!(!may_pass(&Error::from(kind)), "{kind:?}");
        }
        #[cfg(windows)]
        {
            for code in [5, 32, 33] {
                assert!(may_pass(&Error::from_raw_os_error(code)), "{code}");
            }
            // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_ALREADY_EXISTS,
            // ERROR_NOT_SUPPORTED: these do not pass by waiting.
            for code in [2, 3, 183, 50] {
                assert!(!may_pass(&Error::from_raw_os_error(code)), "{code}");
            }
        }
        // A message that reads like a locked file does not count: only the kind does.
        assert!(!may_pass(&Error::other("Access is denied. (os error 5)")));
    }

    #[test]
    fn a_step_is_tried_until_it_succeeds() {
        let tries = Cell::new(0);
        let limits = RetryLimits {
            total: Duration::from_secs(5),
            first_pause: Duration::from_millis(1),
            longest_pause: Duration::from_millis(2),
        };
        let tried = retry(&limits, || {
            tries.set(tries.get() + 1);
            if tries.get() < 4 {
                Err(Error::from(ErrorKind::ResourceBusy))
            } else {
                Ok(tries.get())
            }
        });
        assert_eq!(tried.result.unwrap(), 4);
        assert_eq!(tried.attempts, 4);
    }

    #[test]
    fn an_error_that_does_not_pass_ends_at_once() {
        let tried = retry(&RetryLimits::default(), || {
            Err::<(), _>(Error::from(ErrorKind::NotFound))
        });
        assert_eq!(tried.result.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(tried.attempts, 1);
    }

    #[test]
    fn without_retrying_a_step_is_tried_once() {
        let tried = retry(&RetryLimits::NONE, || {
            Err::<(), _>(Error::from(ErrorKind::ResourceBusy))
        });
        assert_eq!(tried.attempts, 1);
        assert!(tried.result.is_err());
    }

    #[test]
    fn trying_ends_once_the_total_time_has_passed() {
        let limits = RetryLimits {
            total: Duration::from_millis(100),
            first_pause: Duration::from_millis(1),
            longest_pause: Duration::from_millis(20),
        };
        let started = Instant::now();
        let tried = retry(&limits, || {
            Err::<(), _>(Error::from(ErrorKind::ResourceBusy))
        });
        let took = started.elapsed();
        assert_eq!(tried.result.unwrap_err().kind(), ErrorKind::ResourceBusy);
        assert!(tried.attempts > 1, "{}", tried.attempts);
        assert!(took >= limits.total, "{took:?}");
        // No pause starts after the total time, so the end follows it closely; the margin
        // only covers a slow machine.
        assert!(took < limits.total * 10, "{took:?}");
    }

    #[test]
    fn an_interrupted_read_is_tried_again_up_to_the_limit_in_a_row() {
        use super::{MAX_INTERRUPTIONS, read_retrying};
        use std::io::Read;
        struct Reader(u32, u32);
        impl Read for Reader {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.1 += 1;
                if self.1 <= self.0 {
                    return Err(Error::from(ErrorKind::Interrupted));
                }
                buffer.fill(1);
                Ok(buffer.len())
            }
        }
        for times in [0, 1, MAX_INTERRUPTIONS] {
            let mut reader = Reader(times, 0);
            assert_eq!(
                read_retrying(&mut reader, &mut [0; 4]).unwrap(),
                4,
                "{times}"
            );
            assert_eq!(reader.1, times + 1);
        }
        for times in [MAX_INTERRUPTIONS + 1, u32::MAX] {
            let mut reader = Reader(times, 0);
            let error = read_retrying(&mut reader, &mut [0; 4]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Interrupted);
            assert_eq!(reader.1, MAX_INTERRUPTIONS + 1);
        }
        // The end of the input is no interruption.
        let mut ended = Reader(0, 0).take(0);
        assert_eq!(read_retrying(&mut ended, &mut [0; 4]).unwrap(), 0);
    }
}
