//! What the core accepts from a worker: failures, checkpoints, and how it writes a failure
//! into a log line that always fits. The check of a large file that a cancel ends is here, too.

use crate::{
    CoreError, Failure, KnownFolders,
    protocol::SourceFault,
    text::{MAX_CODE_BYTES, MAX_SHOWN_BYTES, clean_text},
};
use easylabs_caps::{CapLimits, MAX_MEMORY_MIB};
use easylabs_data::DataError;
use easylabs_ir::{
    Event, Limits, MAX_JSON_BYTES, VerifyError, WorkerLimits, check_identifier, printable,
    resolve_in_project,
};
use sha2::{Digest, Sha256};
use std::{fs::OpenOptions, io::Read, path::Path};

/// The cap for a worker with `limits`. The memory is held to what a cap can express.
pub(crate) fn cap_limits(limits: &WorkerLimits) -> CapLimits {
    CapLimits {
        cpu_percent: limits.cpu_percent,
        memory_mib: limits.memory_mib.min(MAX_MEMORY_MIB),
    }
}

/// The most bytes of text the core keeps from a worker for one message: the text limit of
/// the profile, never so much that a line of the log could not hold it, and never more
/// than the core passes on ([`MAX_SHOWN_BYTES`]).
pub(crate) fn text_budget(limits: &Limits) -> usize {
    limits
        .graph
        .max_text_bytes
        .min(MAX_JSON_BYTES / 4)
        .min(MAX_SHOWN_BYTES)
}

/// Whether `code` has the form of a code of EasyLabs: `EL-`, capital letters, `-`, three
/// digits.
fn is_code(code: &str) -> bool {
    let Some(rest) = code.strip_prefix("EL-") else {
        return false;
    };
    let Some((area, number)) = rest.rsplit_once('-') else {
        return false;
    };
    !area.is_empty()
        && area.len() <= 16
        && area.chars().all(|character| character.is_ascii_uppercase())
        && number.len() == 3
        && number.chars().all(|character| character.is_ascii_digit())
}

/// `failure` as the core passes it on, writes it to a log or shows it: the one place where
/// what a worker said, or what the core says about a worker, is bounded.
///
/// Every folder of `folders` in the code and the message is named first, in the whole
/// texts as the worker sent them. The message is formatted completely next: a code that is
/// not a code of EasyLabs becomes [`CoreError::WorkerProtocol`]'s, with the code shown in
/// front of the message. Only then is the whole message cleaned of control characters (line breaks and tabs
/// stay) and cut so that the failure as it is shown, `code: message`, fits the text budget
/// of `limits`. A node that is not an identifier is dropped, and so is a cause that is not a
/// code of EasyLabs.
pub(crate) fn diagnosis(failure: Failure, limits: &Limits, folders: &KnownFolders) -> Failure {
    let failure = Failure {
        code: folders.name(&failure.code),
        message: folders.name(&failure.message),
        ..failure
    };
    let node = failure
        .node
        .filter(|node| check_identifier(node.as_str(), limits.graph.max_identifier_bytes).is_ok());
    let cause = failure.cause.filter(|cause| is_code(cause));
    let (code, message) = if is_code(&failure.code) {
        (failure.code, failure.message)
    } else {
        let shown = clean_text(&failure.code, false, MAX_CODE_BYTES);
        (
            "EL-CORE-011".to_owned(),
            format!(
                "the worker reported a failure with the invalid code \"{shown}\": {}",
                failure.message
            ),
        )
    };
    // A code of EasyLabs has at most 23 bytes, so room is left for the message.
    let room = text_budget(limits).saturating_sub(code.len() + 2);
    Failure {
        message: clean_text(&message, true, room),
        code,
        node,
        cause,
    }
}

/// The most values the core keeps of a fault. An explanation names four at most.
const MOST_VALUES: usize = 8;

/// `fault` as the core passes it on, with its values cleaned and bounded like every text of a
/// worker. One whose code is not a code of EasyLabs has no explanation and is dropped; so is a
/// value under a name that no explanation can have.
pub(crate) fn shown_fault(
    fault: SourceFault,
    limits: &Limits,
    folders: &KnownFolders,
) -> Option<SourceFault> {
    let budget = text_budget(limits);
    let is_name = |name: &str| {
        name.len() <= MAX_CODE_BYTES
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    };
    if !is_code(&fault.code) {
        return None;
    }
    let values = fault
        .values
        .into_iter()
        .filter(|(name, _)| is_name(name))
        .take(MOST_VALUES)
        .map(|(name, value)| (name, clean_text(&folders.name(&value), false, budget)))
        .collect();
    Some(SourceFault {
        code: fault.code,
        values,
    })
}

/// `error`, an error of a short order to a worker, cleaned and bounded like a
/// [`diagnosis`]: its whole message, as it is formatted, has at most the text budget of
/// `limits` and no control character but line breaks and tabs.
pub(crate) fn bounded_error(
    error: CoreError,
    limits: &Limits,
    folders: &KnownFolders,
) -> CoreError {
    let error = match error {
        CoreError::Worker(failure) => CoreError::Worker(diagnosis(failure, limits, folders)),
        other => other,
    };
    error.bounded(text_budget(limits), folders)
}

/// The event that records `failure` after `step` steps, with a message short enough for
/// one line of the log.
pub(crate) fn failed_event(step: u64, failure: &Failure) -> Event {
    let mut message = clean_text(&failure.message, true, MAX_JSON_BYTES / 2);
    loop {
        let event = Event::Failed {
            step,
            code: clean_text(&failure.code, false, MAX_CODE_BYTES),
            message: message.clone(),
        };
        match event.to_line() {
            Ok(line) if line.len() <= MAX_JSON_BYTES => return event,
            _ if message.is_empty() => return event,
            _ => message = clean_text(&message, true, message.len() / 2),
        }
    }
}

/// Checks a checkpoint the worker reported: `file` has to be exactly `expected`, lie inside
/// the run folder `run_folder` of the project `project`, and have the checksum `sha256`.
/// The file is read in pieces, and `stop` is asked before each one ([`check_in_pieces`]).
///
/// # Errors
///
/// [`CoreError::CheckpointRefused`] for a file that is not the one the worker reported,
/// [`CoreError::Path`] and [`CoreError::Verify`] if this computer cannot read it.
pub(crate) fn verify_checkpoint(
    project: &Path,
    run_folder: &str,
    file: &str,
    expected: &str,
    sha256: &str,
    limits: &Limits,
    stop: &dyn Fn() -> bool,
) -> Result<Check, CoreError> {
    if file != expected {
        return Err(CoreError::CheckpointRefused {
            detail: format!(
                "it names the file \"{}\", the core expects \"{expected}\"",
                clean_text(file, false, 256)
            ),
        });
    }
    let path = resolve_in_project(
        project,
        &format!("{run_folder}/{file}"),
        limits.graph.max_text_bytes,
    )?;
    let relative = format!("{run_folder}/{file}");
    let checked = check_in_pieces(&path, sha256, None, limits.files.max_streamed_bytes, stop);
    checked.map_err(|error| match error.with_shown(&relative) {
        error @ VerifyError::Io { .. } => error.into(),
        error => CoreError::CheckpointRefused {
            detail: format!("{error} ({})", error.code()),
        },
    })
}

/// Checks that the file `relative` of the project folder `project` is the one that was recorded,
/// with the SHA-256 checksum `sha256` and, if that is recorded too, with `bytes` bytes. It is read
/// in pieces ([`check_in_pieces`]); once `cancelled` says so, the answer is
/// [`DataError::Cancelled`].
pub(crate) fn verify_recorded(
    project: &Path,
    relative: &str,
    sha256: &str,
    bytes: Option<u64>,
    limits: &Limits,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), CoreError> {
    let path = resolve_in_project(project, relative, limits.graph.max_text_bytes)?;
    let most = limits.files.max_streamed_bytes;
    match check_in_pieces(&path, sha256, bytes, most, cancelled) {
        Ok(Check::Same) => Ok(()),
        Ok(Check::Stopped) => Err(DataError::Cancelled.into()),
        Err(error) => Err(error.with_shown(relative).into()),
    }
}

/// How a check in pieces ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    /// The file is the one that was recorded.
    Same,
    /// The check was stopped before it read the whole file; nothing is known.
    Stopped,
}

/// How many bytes a check in pieces reads between two questions whether to stop.
const PIECE_BYTES: usize = 1 << 20;

/// Checks that the file at `path` has at most `max_bytes` bytes, as many as `bytes` if that is
/// given, and the SHA-256 checksum `sha256`, as [`easylabs_ir::verify_file`] does, but reads it
/// in pieces of [`PIECE_BYTES`] and asks `stop` before each piece: when it says yes, the check
/// ends at once with [`Check::Stopped`]. So a request to cancel never waits behind a large file.
///
/// The file is opened so that, on Windows, no other program can change it while it is read.
pub(crate) fn check_in_pieces(
    path: &Path,
    sha256: &str,
    bytes: Option<u64>,
    max_bytes: u64,
    stop: &dyn Fn() -> bool,
) -> Result<Check, VerifyError> {
    let is_checksum = sha256.len() == 64
        && sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !is_checksum {
        return Err(VerifyError::Expected {
            found: clean_text(sha256, false, 80),
        });
    }
    // As `verify_file` does: the message names the file by its last part, and `path` holds
    // the whole path for a caller that acts on the file.
    let whole = || path.display().to_string();
    let shown = || {
        path.file_name()
            .map(|name| printable(&name.to_string_lossy()))
            .unwrap_or_default()
    };
    let failed = |error: std::io::Error| VerifyError::Io {
        path: whole(),
        shown: shown(),
        detail: error.to_string(),
    };
    let too_large = || VerifyError::TooLarge {
        path: whole(),
        shown: shown(),
        limit: max_bytes,
    };
    let other_size = |expected: u64, found: u64| VerifyError::SizeMismatch {
        path: whole(),
        shown: shown(),
        expected,
        found,
    };
    // The most bytes the file may have: the recorded size, if it is within the limit.
    let limit = match bytes {
        Some(expected) if expected > max_bytes => return Err(too_large()),
        Some(expected) => expected,
        None => max_bytes,
    };
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Others may read the file, but neither write, rename nor delete it.
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path).map_err(failed)?;
    let listed = file.metadata().map_err(failed)?.len();
    if listed > max_bytes {
        return Err(too_large());
    }
    if let Some(expected) = bytes.filter(|expected| *expected != listed) {
        return Err(other_size(expected, listed));
    }
    // The file may grow while it is read; at most one byte beyond the limit is read.
    let mut reader = file.take(limit.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut piece = vec![0_u8; PIECE_BYTES];
    let mut total: u64 = 0;
    loop {
        if stop() {
            return Ok(Check::Stopped);
        }
        let count = match easylabs_ir::read_retrying(&mut reader, &mut piece) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) => return Err(failed(error)),
        };
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        if total > limit {
            return Err(bytes.map_or_else(too_large, |expected| other_size(expected, total)));
        }
        hasher.update(piece.get(..count).unwrap_or_default());
    }
    if let Some(expected) = bytes.filter(|expected| *expected != total) {
        return Err(other_size(expected, total));
    }
    let found = format!("{:x}", hasher.finalize());
    if found == sha256 {
        Ok(Check::Same)
    } else {
        Err(VerifyError::ChecksumMismatch {
            path: whole(),
            shown: shown(),
            expected: sha256.to_owned(),
            found,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{diagnosis, failed_event, is_code};
    use crate::{Failure, KnownFolders};
    use easylabs_ir::{Hardware, MAX_JSON_BYTES, SafetyProfile};

    #[test]
    fn only_codes_of_easylabs_count_as_codes() {
        assert!(is_code("EL-API-232"));
        assert!(is_code("EL-WORKER-005"));
        for wrong in [
            "",
            "EL-",
            "EL-API-23",
            "EL-api-232",
            "XX-API-232",
            "EL--232",
            "EL-API-2320",
        ] {
            assert!(!is_code(wrong), "{wrong}");
        }
    }

    /// A failure may come from a worker, and what it names as its cause is looked up and shown.
    #[test]
    fn a_cause_is_kept_only_if_it_is_a_code() {
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        let kept = |cause: &str| {
            let failure = Failure {
                cause: Some(cause.to_owned()),
                ..Failure::new("EL-CORE-181", "there is no connection")
            };
            diagnosis(failure, &limits, &KnownFolders::default()).cause
        };
        assert_eq!(kept("EL-REMOTE-121").as_deref(), Some("EL-REMOTE-121"));
        let long = "x".repeat(100_000);
        for wrong in ["", "EL-REMOTE-12", "the folder is gone", long.as_str()] {
            assert_eq!(kept(wrong), None);
        }
    }

    #[test]
    fn a_check_in_pieces_asks_before_every_piece_and_stops_at_once() {
        use super::{Check, PIECE_BYTES, check_in_pieces};
        use std::cell::Cell;
        let folder = std::env::temp_dir().join(format!("easylabs-pieces-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("checkpoint.bin");
        let bytes = vec![3_u8; PIECE_BYTES * 3 + 5];
        std::fs::write(&path, &bytes).unwrap();
        let sha256 = easylabs_ir::fingerprint(&bytes);
        let max = u64::MAX;
        // Read to its end: one question per piece and one before the end is found.
        let size = bytes.len() as u64;
        for recorded in [None, Some(size)] {
            let asked = Cell::new(0);
            let whole = check_in_pieces(&path, &sha256, recorded, max, &|| {
                asked.set(asked.get() + 1);
                false
            });
            assert_eq!(whole.unwrap(), Check::Same);
            assert_eq!(asked.get(), 5);
        }
        // A yes before the third piece stops the check there, whatever the file holds.
        let asked = Cell::new(0);
        let stopped = check_in_pieces(&path, &"0".repeat(64), None, max, &|| {
            asked.set(asked.get() + 1);
            asked.get() == 3
        });
        assert_eq!(stopped.unwrap(), Check::Stopped);
        assert_eq!(asked.get(), 3);
        // What verify_file refuses, the check in pieces refuses with the same code.
        for (sha256, recorded, max) in [
            ("0".repeat(64), None, u64::MAX),
            ("0".repeat(64), Some(size), u64::MAX),
            (sha256.clone(), None, 10),
            (sha256.clone(), Some(size), 10),
            (sha256.clone(), Some(10), u64::MAX),
            (sha256.clone(), Some(size + 1), u64::MAX),
            ("x".to_owned(), None, u64::MAX),
        ] {
            let expected = easylabs_ir::verify_file(&path, &sha256, recorded, max).unwrap_err();
            let found = check_in_pieces(&path, &sha256, recorded, max, &|| false).unwrap_err();
            assert_eq!(found.code(), expected.code(), "{recorded:?} {max}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A failure is shown as `code: message`; that whole line stays within the budget, for
    /// a code of EasyLabs and for one the core puts in place of a wrong one.
    #[test]
    fn a_diagnosis_fits_its_budget_with_its_code() {
        use super::{diagnosis, text_budget};
        use easylabs_ir::{Hardware, SafetyProfile};
        let hardware = Hardware { memory_mib: 16_384 };
        for profile in [
            SafetyProfile::Learning,
            SafetyProfile::Standard,
            SafetyProfile::Free,
        ] {
            let limits = profile.limits(&hardware);
            for code in ["EL-API-232", "NOT-A-CODE\u{7}"] {
                let failure = Failure::new(code, "\u{1b}m".repeat(MAX_JSON_BYTES));
                let shown =
                    diagnosis(failure, &limits, &crate::KnownFolders::default()).to_string();
                assert!(
                    shown.len() <= text_budget(&limits).min(8_192),
                    "{profile:?} {code:?}: {} bytes",
                    shown.len()
                );
            }
        }
    }

    #[test]
    fn a_failure_with_a_huge_message_still_fits_one_line_of_the_log() {
        let failure = Failure::new("EL-CORE-013", "\u{1b}x".repeat(MAX_JSON_BYTES));
        let line = failed_event(4, &failure).to_line().unwrap();
        assert!(line.len() <= MAX_JSON_BYTES, "{}", line.len());
        assert!(!line.contains('\u{1b}'));
    }
}
