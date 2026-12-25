//! Downloads that go wrong leave nothing half behind.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder, sha256_hex};
use easylabs_components::{
    CancelSignal, Components, Download, Entry, EntryState, FileSpec, InstallError, InstallOptions,
    Progress, Source, SourceError,
};
use std::{
    fs,
    io::{self, Read},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

/// Asserts that `id` is not installed and that no download left anything behind.
fn assert_clean(components: &Components, id: &str) {
    assert_eq!(
        components.status(id, &computer()).unwrap().state,
        EntryState::NotInstalled
    );
    assert!(!components.layout().entry_folder(id).unwrap().exists());
    assert!(files_below(&components.layout().staging()).is_empty());
    assert!(files_below(&components.layout().trash()).is_empty());
}

/// A folder with a source that offers `models.tiny` with one file of `declared` bytes and
/// actually holds `actual` bytes.
fn setup(test: &str, declared: &[u8], actual: &[u8]) -> (PathBuf, Published, Components) {
    let folder = scratch_folder(test);
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![entry(
            "models.tiny",
            "1.0.0",
            &[("model.bin", declared)],
            &[],
        )],
    );
    published.set_catalog(&document);
    published.put("models.tiny", "1.0.0", "model.bin", actual);
    let components = open(&folder.join("components"), &document);
    (folder, published, components)
}

fn install(components: &Components, source: &dyn Source) -> Result<(), InstallError> {
    components
        .install(
            &components.offer("models.tiny").unwrap(),
            source,
            &options(),
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
}

#[test]
fn a_wrong_checksum_installs_nothing() {
    let (folder, published, components) = setup("checksum", b"good weights", b"evil weights");
    let error = install(&components, &published.source()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-309");
    assert_eq!(
        error,
        InstallError::ChecksumMismatch {
            path: "model.bin".to_owned(),
            expected: sha256_hex(b"good weights"),
            found: sha256_hex(b"evil weights"),
        }
    );
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_cut_off_file_installs_nothing() {
    let (folder, published, components) = setup("cut-off", b"0123456789", b"01234");
    let error = install(&components, &published.source()).unwrap_err();
    assert_eq!(
        error,
        InstallError::LengthMismatch {
            path: "model.bin".to_owned(),
            expected: 10,
            announced: 5,
        }
    );
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_file_larger_than_listed_installs_nothing() {
    let (folder, published, components) = setup("larger", b"01234", b"0123456789");
    let error = install(&components, &published.source()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-306");
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

/// A source that announces the listed size and then delivers a stream of its own making.
struct Lying {
    stream: fn(Arc<AtomicU64>) -> Box<dyn Read + Send>,
    delivered: Arc<AtomicU64>,
}

impl Source for Lying {
    fn open_catalog(&self) -> Result<Download, SourceError> {
        Err(SourceError::NotFound {
            what: "catalog".to_owned(),
        })
    }

    fn open_file(&self, _entry: &Entry, file: &FileSpec) -> Result<Download, SourceError> {
        Ok(Download {
            length: file.bytes,
            reader: (self.stream)(Arc::clone(&self.delivered)),
        })
    }
}

/// Counts the bytes a reader hands out.
struct Counting<R> {
    inner: R,
    delivered: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.delivered.fetch_add(count as u64, Ordering::SeqCst);
        Ok(count)
    }
}

#[test]
fn a_stream_that_does_not_end_is_stopped_at_once() {
    let listed = vec![1_u8; 1_000];
    let (folder, _published, components) = setup("endless", &listed, &listed);
    let endless = Lying {
        // Ten MiB stands for "without end"; the test checks that hardly any of it is read.
        stream: |delivered| {
            Box::new(Counting {
                inner: io::repeat(1).take(10 * 1024 * 1024),
                delivered,
            })
        },
        delivered: Arc::new(AtomicU64::new(0)),
    };
    let error = install(&components, &endless).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-307");
    assert_eq!(
        error,
        InstallError::TooLarge {
            path: "model.bin".to_owned(),
            expected: 1_000
        }
    );
    assert_eq!(endless.delivered.load(Ordering::SeqCst), 1_001);
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_stream_that_ends_early_is_cut_off() {
    let listed = vec![1_u8; 1_000];
    let (folder, _published, components) = setup("short-stream", &listed, &listed);
    let short = Lying {
        stream: |delivered| {
            Box::new(Counting {
                inner: io::repeat(1).take(600),
                delivered,
            })
        },
        delivered: Arc::new(AtomicU64::new(0)),
    };
    let error = install(&components, &short).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-308");
    assert_eq!(
        error,
        InstallError::Truncated {
            path: "model.bin".to_owned(),
            expected: 1_000,
            received: 600
        }
    );
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cancelling_in_the_middle_leaves_nothing_behind() {
    let big = vec![3_u8; 500_000];
    let (folder, published, components) = setup("cancel", &big, &big);
    let cancel = CancelSignal::new();
    let mut calls = 0;
    let mut furthest = 0;
    let error = components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut |progress: &Progress| {
                calls += 1;
                furthest = furthest.max(progress.bytes_done);
                if progress.bytes_done > 0 {
                    cancel.cancel();
                }
            },
            &cancel,
        )
        .unwrap_err();
    // Loading stopped after the block in which the signal was given, not at the end.
    assert!(furthest > 0 && furthest < 500_000, "{furthest}");
    assert_eq!(calls, 2);
    assert_eq!(error.code(), "EL-COMP-310");
    assert_eq!(
        error,
        InstallError::Cancelled {
            id: "models.tiny".to_owned()
        }
    );
    assert!(calls >= 1);
    assert!(cancel.is_cancelled());
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_cancelled_update_keeps_the_installed_version() {
    let folder = scratch_folder("cancel-update");
    let published = Published::new(folder.join("source"));
    let big = vec![5_u8; 300_000];
    let v1 = catalog(1, vec![entry("models.tiny", "1", &[("m.bin", b"v1")], &[])]);
    published.set_catalog(&v1);
    published.put("models.tiny", "1", "m.bin", b"v1");
    let components = open(&folder.join("components"), &v1);
    install(&components, &published.source()).unwrap();

    let v2 = catalog(2, vec![entry("models.tiny", "2", &[("m.bin", &big)], &[])]);
    published.set_catalog(&v2);
    published.put("models.tiny", "2", "m.bin", &big);
    components.check_for_updates(&published.source()).unwrap();
    let cancel = CancelSignal::new();
    let mut furthest = 0;
    let error = components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut |progress: &Progress| {
                furthest = furthest.max(progress.bytes_done);
                if progress.bytes_done > 0 {
                    cancel.cancel();
                }
            },
            &cancel,
        )
        .unwrap_err();
    assert!(matches!(error, InstallError::Cancelled { .. }));
    assert!(furthest > 0 && furthest < 300_000, "{furthest}");
    assert_eq!(
        components.status("models.tiny", &computer()).unwrap().state,
        EntryState::UpdateAvailable {
            installed: "1".to_owned(),
            offered: "2".to_owned()
        }
    );
    let files = components.files_folder("models.tiny").unwrap();
    assert_eq!(fs::read(files.join("m.bin")).unwrap(), b"v1");
    assert!(files_below(&components.layout().staging()).is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_cancel_before_the_start_downloads_nothing() {
    let (folder, published, components) = setup("cancel-first", b"abc", b"abc");
    let cancel = CancelSignal::new();
    cancel.cancel();
    let error = components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut |_: &Progress| {},
            &cancel,
        )
        .unwrap_err();
    assert!(matches!(error, InstallError::Cancelled { .. }));
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_missing_file_at_the_source_is_reported() {
    let folder = scratch_folder("missing-at-source");
    let published = Published::new(folder.join("source"));
    let document = catalog(1, vec![entry("models.tiny", "1", &[("m.bin", b"x")], &[])]);
    published.set_catalog(&document);
    let components = open(&folder.join("components"), &document);
    let error = install(&components, &published.source()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-101");
    assert_clean(&components, "models.tiny");
    fs::remove_dir_all(folder).unwrap();
}
