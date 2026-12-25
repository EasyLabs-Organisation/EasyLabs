//! Loading an entry of the library through a server in memory: progress, stops and
//! resuming, and every way a source can be wrong.

mod library_support;

use easylabs_components::{
    CancelSignal, Checked, InstallError, Library, LibraryError, LibraryState, LoadPhase,
    LoadProgress,
};
use library_support::{
    FakeServer, Gate, NoNetwork, REVISION, Reply, Space, catalog, content, entry, file_url,
    files_below, library_limits, open, plenty, read_catalog, scratch_folder, sha256_hex,
};
use std::{fs, sync::Arc};

const ID: &str = "data.stories";

fn one_file(bytes: &[u8]) -> serde_json::Value {
    catalog(1, vec![entry(ID, &[("stories.txt", bytes)])])
}

fn load(
    library: &Library,
    server: &FakeServer,
    space: &Space,
    cancel: &CancelSignal,
) -> Result<easylabs_components::Loaded, LibraryError> {
    let agreement = library.offer(ID).unwrap().agree();
    library.load(&agreement, server, space, &mut |_| {}, cancel)
}

fn installed_file(root: &std::path::Path, path: &str) -> std::path::PathBuf {
    root.join("installed").join(ID).join("files").join(path)
}

#[test]
fn a_released_entry_is_loaded_checked_and_put_into_place() {
    let root = scratch_folder("plain");
    let bytes = content(200_000, 1);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.clone())]);
    let mut phases = Vec::new();
    let mut last: Option<LoadProgress> = None;
    let agreement = library.offer(ID).unwrap().agree();
    let loaded = library
        .load(
            &agreement,
            server.as_ref(),
            &plenty(),
            &mut |report| {
                if phases.last() != Some(&report.phase) {
                    phases.push(report.phase);
                }
                last = Some(report.clone());
            },
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(loaded.revision, REVISION);
    assert_eq!(loaded.bytes, 200_000);
    assert!(!loaded.already_present);
    assert_eq!(phases, [LoadPhase::Downloading, LoadPhase::Checking]);
    assert_eq!(last.unwrap().percent(), 100);
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    // Nothing is left in the download folder, and the entry is present and verified.
    assert!(files_below(&root.join("downloads")).is_empty());
    let row = library.row(ID).unwrap();
    assert_eq!(
        row.state,
        LibraryState::Present {
            revision: REVISION.to_owned(),
            checked: Checked::Unchanged
        }
    );
    assert!(row.used_bytes >= 200_000);
    assert_eq!(library.verify(ID).unwrap().bytes, 200_000);
    // Compared as the system resolves them: the folder of a test can have a short name on Windows.
    assert_eq!(
        fs::canonicalize(library.files_folder(ID).unwrap()).unwrap(),
        fs::canonicalize(root.join("installed").join(ID).join("files")).unwrap()
    );
    // Only the fixed revision was asked for.
    assert_eq!(server.requested_urls(), [file_url("stories.txt")]);
    // Loading again sends no request.
    let again = load(
        &library,
        &FakeServer::new(),
        &plenty(),
        &CancelSignal::new(),
    )
    .unwrap();
    assert!(again.already_present);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_broken_transfer_keeps_what_came_and_the_next_load_resumes_with_a_range() {
    let root = scratch_folder("resume");
    let bytes = content(300_000, 2);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::BreaksAfter(bytes.clone(), 120_000),
            Reply::File(bytes.clone()),
        ],
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert!(
        matches!(
            error,
            LibraryError::Interrupted {
                received: 120_000,
                expected: 300_000,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-COMP-715");
    assert!(error.can_resume());
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::NotLoaded {
            partial_bytes: 120_000
        }
    );
    assert!(!root.join("installed").join(ID).exists());

    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    let ranges: Vec<Option<u64>> = server
        .requests()
        .iter()
        .map(|request| request.range_from)
        .collect();
    assert_eq!(ranges, [None, Some(120_000)]);
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
}

/// What a power cut can leave: the length of the file grew, what was written last is not there.
#[test]
fn a_load_goes_on_before_the_zeros_a_power_cut_left() {
    let bytes = content(300_000, 2);
    let came = 120_000_u64;
    assert_ne!(bytes[119_999], 0);
    // Less and more than is read at once, and a file of nothing but zeros.
    for (kept, zeros, goes_on_from) in [
        (120_000, 5_000, Some(came)),
        (120_000, 150_000, Some(came)),
        (0, 150_000, None),
    ] {
        let root = scratch_folder("power-cut");
        let library = open(&root, &one_file(&bytes));
        let server = FakeServer::new();
        server.on(
            &file_url("stories.txt"),
            vec![
                Reply::BreaksAfter(bytes.clone(), 120_000),
                Reply::File(bytes.clone()),
            ],
        );
        load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
        let downloads = root.join("downloads");
        let [partial]: [String; 1] = files_below(&downloads).try_into().unwrap();
        let mut left = bytes[..kept].to_vec();
        left.resize(kept + zeros, 0);
        fs::write(downloads.join(partial), left).unwrap();

        load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
        assert_eq!(server.requests()[1].range_from, goes_on_from);
        assert_eq!(
            fs::read(installed_file(&root, "stories.txt")).unwrap(),
            bytes
        );
    }
}

#[test]
fn a_source_that_ignores_the_range_sends_the_whole_file_again_and_that_is_fine() {
    let root = scratch_folder("no-range");
    let bytes = content(150_000, 3);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::BreaksAfter(bytes.clone(), 70_000),
            Reply::WholeFileAlways(bytes.clone()),
        ],
    );
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_part_other_than_the_one_asked_for_is_refused() {
    let root = scratch_folder("wrong-part");
    let bytes = content(100_000, 4);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::BreaksAfter(bytes.clone(), 40_000),
            Reply::Part {
                body: bytes[10_000..].to_vec(),
                range: "bytes 10000-99999/100000".to_owned(),
                length: 90_000,
            },
        ],
    );
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert!(
        matches!(error, LibraryError::RangeMismatch { .. }),
        "{error:?}"
    );
    assert!(!root.join("installed").join(ID).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_person_can_stop_a_load_and_go_on_later() {
    let root = scratch_folder("cancel");
    let bytes = content(400_000, 5);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.clone())]);
    let cancel = CancelSignal::new();
    let agreement = library.offer(ID).unwrap().agree();
    let error = library
        .load(
            &agreement,
            server.as_ref(),
            &plenty(),
            &mut |report| {
                if report.progress.bytes_done >= 128 * 1024 {
                    cancel.cancel();
                }
            },
            &cancel,
        )
        .unwrap_err();
    assert_eq!(error, LibraryError::Cancelled { id: ID.to_owned() });
    assert_eq!(error.code(), "EL-COMP-717");
    assert!(!root.join("installed").join(ID).exists());
    let LibraryState::NotLoaded { partial_bytes } = library.row(ID).unwrap().state else {
        panic!("not shown as not loaded");
    };
    assert!((128 * 1024..400_000).contains(&partial_bytes));

    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    assert_eq!(server.requests()[1].range_from, Some(partial_bytes));
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_wrong_checksum_puts_nothing_in_place_and_deletes_what_came() {
    let root = scratch_folder("checksum");
    let bytes = content(50_000, 6);
    let library = open(&root, &one_file(&bytes));
    let mut changed = bytes.clone();
    changed[25_000] ^= 0xff;
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(changed.clone())]);
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::ChecksumMismatch {
            path: "stories.txt".to_owned(),
            expected: sha256_hex(&bytes),
            found: sha256_hex(&changed),
        }
    );
    assert_eq!(error.code(), "EL-COMP-716");
    assert!(!root.join("installed").join(ID).exists());
    assert!(files_below(&root.join("downloads")).is_empty());
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::NotLoaded { partial_bytes: 0 }
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_longer_than_listed_stops_at_once() {
    let root = scratch_folder("too-long");
    let bytes = content(30_000, 7);
    let library = open(&root, &one_file(&bytes));
    let mut longer = bytes.clone();
    longer.extend(content(70_000, 8));
    let server = FakeServer::new();
    // The header claims the listed size, the body goes on.
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Lying {
            body: longer,
            length: Some(30_000),
        }],
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::TooLong {
            path: "stories.txt".to_owned(),
            expected: 30_000
        }
    );
    assert!(!root.join("installed").join(ID).exists());
    assert!(files_below(&root.join("downloads")).is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_wrong_or_missing_length_in_the_header_is_refused_before_a_byte_is_written() {
    let root = scratch_folder("header");
    let bytes = content(30_000, 9);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::Lying {
                body: bytes.clone(),
                length: Some(31_000),
            },
            Reply::Lying {
                body: bytes.clone(),
                length: None,
            },
        ],
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::LengthMismatch {
            path: "stories.txt".to_owned(),
            expected: 30_000,
            announced: 31_000,
        }
    );
    assert!(files_below(&root.join("downloads")).is_empty());
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::LengthMissing {
            path: "stories.txt".to_owned()
        }
    );
    assert!(files_below(&root.join("downloads")).is_empty());
    assert!(!root.join("installed").join(ID).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_redirect_is_followed_only_to_hosts_the_entry_allows() {
    let root = scratch_folder("redirect");
    let bytes = content(20_000, 10);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();

    // To a host the entry does not allow: refused, and nothing is asked there.
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Redirect(
            "https://downloads.example.org/stories.txt".to_owned(),
        )],
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::RedirectRefused {
            host: "downloads.example.org".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-COMP-708");
    assert!(
        server
            .requested_urls()
            .iter()
            .all(|url| url.starts_with("https://huggingface.co/"))
    );

    // A look-alike host that only ends in an allowed name.
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Redirect("https://evilhf.co/stories.txt".to_owned())],
    );
    assert!(matches!(
        load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err(),
        LibraryError::RedirectRefused { .. }
    ));

    // To plain http, even on an allowed host.
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Redirect("http://cdn.hf.co/stories.txt".to_owned())],
    );
    assert!(matches!(
        load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err(),
        LibraryError::AddressRefused { .. }
    ));

    // In a circle: stops after the limit.
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Redirect(file_url("stories.txt"))],
    );
    assert_eq!(
        load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err(),
        LibraryError::TooManyRedirects { limit: 3 }
    );

    // To an allowed host below hf.co: loaded from there.
    let cdn = "https://cdn-lfs.hf.co/blobs/stories?expires=1";
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Redirect(cdn.to_owned())],
    );
    server.on(cdn, vec![Reply::File(bytes.clone())]);
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn without_enough_free_space_nothing_is_asked_for() {
    let root = scratch_folder("space");
    let bytes = content(64_000, 11);
    let library = open(&root, &one_file(&bytes));
    let error = load(
        &library,
        &FakeServer::new(),
        &Space(63_999),
        &CancelSignal::new(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        LibraryError::NotEnoughSpace {
            needed: 64_000,
            available: 63_999
        }
    );
    assert_eq!(error.code(), "EL-COMP-705");
    // The row names the same amount before the click.
    assert_eq!(library.row(ID).unwrap().needed_bytes, Some(64_000));
    // The transport that panics on use proves that no request went out.
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            &NoNetwork,
            &Space(10),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    // After a stop, only what is still missing has to fit.
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::BreaksAfter(bytes.clone(), 50_000),
            Reply::File(bytes.clone()),
        ],
    );
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    load(&library, &server, &Space(14_000), &CancelSignal::new()).unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_entry_over_the_size_limit_is_refused_before_anything_is_loaded() {
    let root = scratch_folder("entry-limit");
    let bytes = content(64, 12);
    let mut limits = library_limits();
    limits.max_entry_bytes = 63;
    let library = Library::open(&*root, read_catalog(&one_file(&bytes)), limits).unwrap();
    let agreement = library.offer(ID).unwrap().agree();
    let error = library
        .load(
            &agreement,
            &NoNetwork,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(
        error,
        LibraryError::EntryTooLarge {
            id: ID.to_owned(),
            bytes: 64,
            limit: 63
        }
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn errors_of_the_source_are_reported_and_leave_nothing_in_place() {
    let root = scratch_folder("status");
    let bytes = content(1_000, 13);
    let library = open(&root, &one_file(&bytes));
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::Status(404),
            Reply::Unreachable("the certificate is not valid".to_owned()),
        ],
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::Status {
            address: file_url("stories.txt"),
            status: 404
        }
    );
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert_eq!(
        error,
        LibraryError::Transport {
            address: file_url("stories.txt"),
            detail: "the certificate is not valid".to_owned()
        }
    );
    assert!(!root.join("installed").join(ID).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_loads_of_the_same_entry_at_once_do_not_both_run() {
    let root = scratch_folder("twice");
    let bytes = content(100_000, 14);
    let catalog_value = one_file(&bytes);
    let library = open(&root, &catalog_value);
    let gate = Arc::new(Gate::default());
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![Reply::Gated(bytes.clone(), Arc::clone(&gate))],
    );
    let agreement = library.offer(ID).unwrap().agree();
    let job = library.start_load(
        agreement.clone(),
        server.clone(),
        Arc::new(plenty()),
        Box::new(|| {}),
    );
    gate.wait_entered();
    assert!(matches!(
        library.row(ID).unwrap().state,
        LibraryState::Loading { .. }
    ));

    // The same value, on this thread.
    let error = library
        .load(
            &agreement,
            server.as_ref(),
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(
        error,
        LibraryError::Install(InstallError::Busy { id: ID.to_owned() })
    );
    assert_eq!(error.code(), "EL-COMP-305");
    // A second value on the same folder, as a second window or process would have.
    let other = open(&root, &catalog_value);
    let agreement_there = other.offer(ID).unwrap().agree();
    assert_eq!(
        other
            .load(
                &agreement_there,
                server.as_ref(),
                &plenty(),
                &mut |_| {},
                &CancelSignal::new(),
            )
            .unwrap_err(),
        LibraryError::Install(InstallError::Busy { id: ID.to_owned() })
    );
    // Deleting is refused too while it runs.
    assert!(matches!(
        library.delete(ID).unwrap_err(),
        LibraryError::Remove(easylabs_components::RemoveError::Busy { .. })
    ));

    gate.open();
    job.wait().unwrap();
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    // Only the first load asked the source.
    assert_eq!(server.requests().len(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_load_in_the_background_reports_and_can_be_cancelled() {
    let root = scratch_folder("background");
    let bytes = content(100_000, 15);
    let library = open(&root, &one_file(&bytes));
    let gate = Arc::new(Gate::default());
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![
            Reply::Gated(bytes.clone(), Arc::clone(&gate)),
            Reply::File(bytes.clone()),
        ],
    );
    let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&notified);
    let mut job = library.start_load(
        library.offer(ID).unwrap().agree(),
        server.clone(),
        Arc::new(plenty()),
        Box::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }),
    );
    assert_eq!(job.id(), ID);
    gate.wait_entered();
    assert!(job.take_result().is_none());
    job.cancel();
    gate.open();
    let error = job.wait().unwrap_err();
    assert_eq!(error, LibraryError::Cancelled { id: ID.to_owned() });
    assert!(notified.load(std::sync::atomic::Ordering::SeqCst) >= 2);

    let job = library.start_load(
        library.offer(ID).unwrap().agree(),
        server.clone(),
        Arc::new(plenty()),
        Box::new(|| {}),
    );
    job.wait().unwrap();
    assert_eq!(
        fs::read(installed_file(&root, "stories.txt")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_entry_with_several_files_resumes_with_the_file_that_was_cut() {
    let root = scratch_folder("several");
    let first = content(80_000, 16);
    let second = content(90_000, 17);
    let value = catalog(
        1,
        vec![entry(
            ID,
            &[("a/first.txt", &first), ("b/second.txt", &second)],
        )],
    );
    let library = open(&root, &value);
    let server = FakeServer::new();
    server.on(&file_url("a/first.txt"), vec![Reply::File(first.clone())]);
    server.on(
        &file_url("b/second.txt"),
        vec![
            Reply::BreaksAfter(second.clone(), 10_000),
            Reply::File(second.clone()),
        ],
    );
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    // The first file came once; the second was resumed.
    assert_eq!(
        server.requested_urls(),
        [
            file_url("a/first.txt"),
            file_url("b/second.txt"),
            file_url("b/second.txt")
        ]
    );
    assert_eq!(
        fs::read(installed_file(&root, "a/first.txt")).unwrap(),
        first
    );
    assert_eq!(
        fs::read(installed_file(&root, "b/second.txt")).unwrap(),
        second
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_changed_on_disk_between_attempts_is_caught_before_it_is_put_into_place() {
    let root = scratch_folder("tampered");
    let first = content(10_000, 18);
    let second = content(10_000, 19);
    let value = catalog(
        1,
        vec![entry(ID, &[("first.txt", &first), ("second.txt", &second)])],
    );
    let library = open(&root, &value);
    let server = FakeServer::new();
    server.on(&file_url("first.txt"), vec![Reply::File(first.clone())]);
    server.on(
        &file_url("second.txt"),
        vec![Reply::Status(503), Reply::File(second.clone())],
    );
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    let complete = root
        .join("downloads")
        .join(ID)
        .join(REVISION)
        .join("complete")
        .join("first.txt");
    let mut changed = first.clone();
    changed[0] ^= 1;
    fs::write(&complete, &changed).unwrap();
    let error = load(&library, &server, &plenty(), &CancelSignal::new()).unwrap_err();
    assert!(
        matches!(
            error,
            LibraryError::Install(InstallError::ChecksumMismatch { .. })
        ),
        "{error:?}"
    );
    assert!(!root.join("installed").join(ID).exists());
    // The bad file is gone; the next load fetches it again and succeeds.
    load(&library, &server, &plenty(), &CancelSignal::new()).unwrap();
    assert_eq!(fs::read(installed_file(&root, "first.txt")).unwrap(), first);
    fs::remove_dir_all(root).unwrap();
}

/// Everything came and was checked, and then the last step finds a file of somebody else in
/// the way. What was loaded stays: the next load asks the source for nothing.
#[test]
fn a_failure_after_everything_came_does_not_cost_the_whole_load() {
    let root = scratch_folder("failed-last");
    let first = content(80_000, 20);
    let second = content(90_000, 21);
    let value = catalog(
        1,
        vec![entry(
            ID,
            &[("a/first.txt", &first), ("b/second.txt", &second)],
        )],
    );
    let library = open(&root, &value);
    let server = FakeServer::new();
    server.on(&file_url("a/first.txt"), vec![Reply::File(first.clone())]);
    server.on(&file_url("b/second.txt"), vec![Reply::File(second.clone())]);
    let in_the_way = installed_file(&root, "a/first.txt");
    let agreement = library.offer(ID).unwrap().agree();
    let error = library
        .load(
            &agreement,
            &*server,
            &plenty(),
            &mut |report| {
                if report.phase == LoadPhase::Checking && !in_the_way.exists() {
                    fs::create_dir_all(in_the_way.parent().unwrap()).unwrap();
                    fs::write(&in_the_way, "mine").unwrap();
                }
            },
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-COMP-312", "{error}");
    assert_eq!(fs::read(&in_the_way).unwrap(), b"mine");
    assert!(files_below(&root.join("staging")).is_empty());
    assert_eq!(
        files_below(&root.join("downloads")),
        [
            format!("{ID}/{REVISION}/complete/a/first.txt"),
            format!("{ID}/{REVISION}/complete/b/second.txt"),
        ]
    );

    fs::remove_dir_all(root.join("installed").join(ID)).unwrap();
    library
        .load(
            &agreement,
            &NoNetwork,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(fs::read(&in_the_way).unwrap(), first);
    assert_eq!(
        fs::read(installed_file(&root, "b/second.txt")).unwrap(),
        second
    );
    library.verify(ID).unwrap();
}

/// The power fails while the checked files are put together: they lie in a folder of their
/// own then, which nobody sees. Opening the library again brings them back to the load.
#[test]
fn a_power_cut_while_files_are_put_into_place_costs_no_load_and_no_space() {
    let root = scratch_folder("cut-last");
    let first = content(80_000, 22);
    let second = content(90_000, 23);
    let value = catalog(
        1,
        vec![entry(
            ID,
            &[("a/first.txt", &first), ("b/second.txt", &second)],
        )],
    );
    drop(open(&root, &value));
    // The first file was moved already, the second one was not.
    let staged = root.join("staging").join(format!("{ID}.4711.0"));
    fs::create_dir_all(staged.join("files/a")).unwrap();
    fs::write(staged.join("files/a/first.txt"), &first).unwrap();
    let complete = root.join(format!("downloads/{ID}/{REVISION}/complete/b"));
    fs::create_dir_all(&complete).unwrap();
    fs::write(complete.join("second.txt"), &second).unwrap();

    let library = open(&root, &value);
    assert!(!staged.exists());
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::NotLoaded {
            partial_bytes: (first.len() + second.len()) as u64
        }
    );
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            &NoNetwork,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    library.verify(ID).unwrap();
}
