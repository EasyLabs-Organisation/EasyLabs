//! Writing a large file in one step from a stream.

mod common;

use common::scratch_folder;
use easylabs_ir::{
    StreamError, WriteError, WriteLimits, WriteOptions, WriteStage, write_atomic_by,
    write_atomic_from,
};
use std::{
    fs,
    io::{self, ErrorKind, Read},
    path::Path,
};

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The kind, operation and stage of a [`WriteError::Io`].
fn io_parts(error: &WriteError) -> (ErrorKind, &'static str, WriteStage) {
    match error {
        WriteError::Io {
            kind,
            operation,
            stage,
            ..
        } => (*kind, operation, *stage),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_large_file_is_written_from_a_reader_and_nothing_else_is_left() {
    let folder = scratch_folder("stream-reader");
    let target = folder.join("model.safetensors");
    let size: u64 = 5 * 1024 * 1024 + 3;
    let mut source = io::repeat(7).take(size);
    let written = write_atomic_from(&target, &mut source, KEEP, &WriteLimits::new(size)).unwrap();
    assert_eq!(written.bytes, size);
    assert_eq!(written.left_over, None);
    let content = fs::read(&target).unwrap();
    assert_eq!(u64::try_from(content.len()).unwrap(), size);
    assert!(content.iter().all(|byte| *byte == 7));
    assert_eq!(names(&folder), ["model.safetensors"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_is_written_piece_by_piece_through_a_writer() {
    let folder = scratch_folder("stream-writer");
    let target = folder.join("checkpoint.bin");
    let written = write_atomic_by(&target, KEEP, &WriteLimits::new(1_000), |writer| {
        for tensor in 0..10_u8 {
            writer.write_all(&[tensor; 100])?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(written.bytes, 1_000);
    assert_eq!(written.left_over, None);
    let content = fs::read(&target).unwrap();
    assert_eq!(content.len(), 1_000);
    assert_eq!(content[999], 9);
    assert_eq!(names(&folder), ["checkpoint.bin"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_size_limit_is_kept_while_writing_and_the_target_stays_as_it_was() {
    let folder = scratch_folder("stream-limit");
    let target = folder.join("weights.bin");
    let limits = WriteLimits::new(1_000);

    let mut exact = io::repeat(1).take(1_000);
    assert_eq!(
        write_atomic_from(&target, &mut exact, KEEP, &limits)
            .unwrap()
            .bytes,
        1_000
    );

    let mut over = io::repeat(2).take(1_001);
    let error = write_atomic_from(&target, &mut over, REPLACE, &limits).unwrap_err();
    assert_eq!(
        io_parts(&error),
        (
            ErrorKind::FileTooLarge,
            "writing the temporary file",
            WriteStage::TargetUnchanged
        )
    );
    assert_eq!(error.code(), "EL-IR-223");
    assert!(error.to_string().contains("limit of 1000 bytes"), "{error}");
    assert_eq!(fs::read(&target).unwrap(), vec![1; 1_000]);

    // An endless source ends at the limit too.
    let error = write_atomic_from(&target, &mut io::repeat(3), REPLACE, &limits).unwrap_err();
    assert_eq!(io_parts(&error).0, ErrorKind::FileTooLarge);
    assert_eq!(fs::read(&target).unwrap(), vec![1; 1_000]);
    assert_eq!(names(&folder), ["weights.bin"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn going_over_the_limit_fails_also_when_the_writer_drops_the_error() {
    let folder = scratch_folder("stream-swallow");
    let target = folder.join("weights.bin");
    let error = write_atomic_by(&target, KEEP, &WriteLimits::new(10), |writer| {
        let _ = writer.write_all(&[0; 11]);
        Ok(())
    })
    .unwrap_err();
    assert_eq!(io_parts(&error).0, ErrorKind::FileTooLarge);
    assert!(!target.exists());
    assert!(names(&folder).is_empty(), "{:?}", names(&folder));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_existing_file_is_replaced_only_with_the_switch_and_a_folder_never() {
    let folder = scratch_folder("stream-replace");
    let target = folder.join("weights.bin");
    fs::write(&target, b"old").unwrap();
    let limits = WriteLimits::new(100);
    let error = write_atomic_from(&target, &mut &b"new"[..], KEEP, &limits).unwrap_err();
    assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
    assert_eq!(error.stage(), WriteStage::TargetUnchanged);
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(names(&folder), ["weights.bin"]);

    write_atomic_from(&target, &mut &b"new"[..], REPLACE, &limits).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");

    let runs = folder.join("runs");
    fs::create_dir(&runs).unwrap();
    let error = write_atomic_from(&runs, &mut &b"x"[..], REPLACE, &limits).unwrap_err();
    assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
    assert!(runs.is_dir());
    assert_eq!(names(&folder), ["runs", "weights.bin"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_error_of_the_writer_removes_the_temporary_file_and_keeps_its_kind() {
    let folder = scratch_folder("stream-writer-error");
    let target = folder.join("weights.bin");
    fs::write(&target, b"old").unwrap();
    let error = write_atomic_by(&target, REPLACE, &WriteLimits::new(100), |writer| {
        writer.write_all(b"half")?;
        Err(StreamError::Write(io::Error::from(ErrorKind::InvalidData)))
    })
    .unwrap_err();
    assert_eq!(
        io_parts(&error),
        (
            ErrorKind::InvalidData,
            "writing the temporary file",
            WriteStage::TargetUnchanged
        )
    );
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(names(&folder), ["weights.bin"]);
    fs::remove_dir_all(&folder).unwrap();
}

/// A source that fails after its first bytes.
struct Failing(bool);

impl Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.0 {
            return Err(io::Error::from(ErrorKind::ConnectionReset));
        }
        self.0 = true;
        buffer[0] = b'x';
        Ok(1)
    }
}

#[test]
fn an_error_of_the_source_is_named_as_such_and_leaves_nothing_behind() {
    let folder = scratch_folder("stream-source-error");
    let target = folder.join("download.bin");
    let error =
        write_atomic_from(&target, &mut Failing(false), KEEP, &WriteLimits::new(100)).unwrap_err();
    assert_eq!(
        io_parts(&error),
        (
            ErrorKind::ConnectionReset,
            "reading the source",
            WriteStage::TargetUnchanged
        )
    );
    assert!(names(&folder).is_empty(), "{:?}", names(&folder));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_writer_that_panics_leaves_no_temporary_file() {
    let folder = scratch_folder("stream-panic");
    let target = folder.join("weights.bin");
    let outcome = std::panic::catch_unwind(|| {
        write_atomic_by(&target, KEEP, &WriteLimits::new(100), |writer| {
            writer.write_all(b"half")?;
            panic!("the serializer broke");
        })
    });
    assert!(outcome.is_err());
    assert!(names(&folder).is_empty(), "{:?}", names(&folder));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_missing_folder_or_name_is_reported_before_anything_is_written() {
    let folder = scratch_folder("stream-missing");
    let limits = WriteLimits::new(100);
    let error = write_atomic_from(
        &folder.join("absent").join("a.bin"),
        &mut &b"x"[..],
        KEEP,
        &limits,
    )
    .unwrap_err();
    assert_eq!(error.stage(), WriteStage::NothingWritten, "{error:?}");
    assert!(!folder.join("absent").exists());
    let error = write_atomic_from(&folder.join(".."), &mut &b"x"[..], KEEP, &limits).unwrap_err();
    assert!(matches!(error, WriteError::NoFileName { .. }), "{error:?}");
    fs::remove_dir_all(&folder).unwrap();
}

/// A source that is interrupted `times` times before every piece it gives, without end if
/// `times` is `u32::MAX`, and gives `bytes` in pieces of one byte. It stops the test where
/// a reader would try again without end.
struct Interrupting {
    times: u32,
    since_piece: u32,
    bytes: Vec<u8>,
    calls: u32,
}

impl Read for Interrupting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        assert!(
            self.calls < 100_000,
            "an interrupted read was tried again without end"
        );
        if self.since_piece < self.times {
            self.since_piece += 1;
            return Err(io::Error::from(ErrorKind::Interrupted));
        }
        self.since_piece = 0;
        match (self.bytes.is_empty(), buffer.first_mut()) {
            (false, Some(first)) => {
                *first = self.bytes.remove(0);
                Ok(1)
            }
            _ => Ok(0),
        }
    }
}

#[test]
fn a_source_interrupted_without_end_fails_and_a_few_interruptions_pass() {
    let folder = scratch_folder("stream-interrupted");
    let target = folder.join("model.safetensors");
    let mut endless = Interrupting {
        times: u32::MAX,
        since_piece: 0,
        bytes: b"abc".to_vec(),
        calls: 0,
    };
    let error = write_atomic_from(&target, &mut endless, KEEP, &WriteLimits::new(64)).unwrap_err();
    assert_eq!(io_parts(&error).0, ErrorKind::Interrupted, "{error:?}");
    assert!(!target.exists());
    assert!(
        endless.calls <= easylabs_ir::MAX_INTERRUPTIONS + 1,
        "{} tries",
        endless.calls
    );

    // Interruptions between pieces that move on are no reason to fail.
    let mut few = Interrupting {
        times: easylabs_ir::MAX_INTERRUPTIONS,
        since_piece: 0,
        bytes: b"abc".to_vec(),
        calls: 0,
    };
    write_atomic_from(&target, &mut few, KEEP, &WriteLimits::new(64)).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"abc");
    fs::remove_dir_all(&folder).unwrap();
}
