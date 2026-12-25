//! Reading an event log within the limits the caller states.

use crate::{CompareError, CompareLimits};
use easylabs_ir::{EventLog, ReadError, read_bounded};
use std::{fs, path::Path};

/// Reads the bytes of an event log.
///
/// Fails with [`CompareError::LogTooLarge`] if the log is longer than
/// [`CompareLimits::max_log_bytes`], with [`CompareError::Event`] if a complete line is not
/// an event or events stand out of order, and with [`CompareError::TooManyEvents`] if the
/// log holds more events than [`CompareLimits::max_events`]. A tail without a line break
/// is not an error; [`EventLog::torn_tail`] reports it.
pub fn parse_event_log(bytes: &[u8], limits: &CompareLimits) -> Result<EventLog, CompareError> {
    let found = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if found > limits.max_log_bytes {
        return Err(CompareError::LogTooLarge {
            found,
            maximum: limits.max_log_bytes,
        });
    }
    let log = EventLog::parse(bytes).map_err(CompareError::Event)?;
    if log.events.len() > limits.max_events {
        return Err(CompareError::TooManyEvents {
            found: log.events.len(),
            maximum: limits.max_events,
        });
    }
    Ok(log)
}

/// Reads the event log file at `path`, under the rules of [`parse_event_log`].
///
/// At most one byte more than the limit is read, so a huge file costs no memory.
pub fn read_event_log(path: &Path, limits: &CompareLimits) -> Result<EventLog, CompareError> {
    let bytes = read_bounded(path, limits.max_log_bytes).map_err(|error| match error {
        ReadError::TooLarge { .. } => CompareError::LogTooLarge {
            found: fs::metadata(path)
                .map(|metadata| metadata.len())
                .unwrap_or(limits.max_log_bytes.saturating_add(1)),
            maximum: limits.max_log_bytes,
        },
        other => CompareError::Read(other),
    })?;
    parse_event_log(&bytes, limits)
}
