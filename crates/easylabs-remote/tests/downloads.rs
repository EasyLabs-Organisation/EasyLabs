//! A Colab download is complete only when its bytes have the checksum of the file on the
//! machine: a partial copy of another version is never continued into a mix, and a
//! stream that broke off is never taken for the whole file, with or without a length.

mod common;

use common::{TempDir, fake::Fake, pattern, remote, signed_in};
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, Machine, MachineRequest, RemoteError, RemoteRuntime, Shape,
};
use sha2::{Digest, Sha256};
use std::fs;

fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn machine(fake: &Fake) -> (ColabRuntime, Machine) {
    let (mut runtime, _store) = signed_in(fake);
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    (runtime, machine)
}

fn put_remote(fake: &Fake, path: &str, bytes: &[u8]) {
    let id = fake.runtime_ids()[0].clone();
    fake.state()
        .runtimes
        .get_mut(&id)
        .expect("runtime")
        .files
        .insert(path.trim_start_matches('/').to_owned(), bytes.to_vec());
}

fn names(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir.path())
        .expect("folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_partial_copy_of_an_older_version_is_never_continued_into_a_mix() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    put_remote(&fake, "/content/m", b"new-new");
    for expected in [None, Some(hex(b"new-new"))] {
        // Shorter (answered with 206 from byte 3) and as long (answered with 416).
        for old in [&b"old"[..], &b"old-old"[..]] {
            let dir = TempDir::new("resume-other");
            dir.file("m.part", old);
            dir.file("m.part.id", common::other_record().as_bytes());
            let to = dir.path().join("m");
            let sha = runtime
                .download(
                    &machine.id,
                    &remote("/content/m"),
                    &to,
                    expected.as_deref(),
                    &mut |_| {},
                    &Cancel::new(),
                )
                .expect("download");
            assert_eq!(fs::read(&to).expect("file"), b"new-new");
            assert_eq!(sha, hex(b"new-new"));
            assert_eq!(names(&dir), ["m"]);
        }
    }
}

/// Without a record next to it, a file of that name was not made by this crate.
#[test]
fn an_unfinished_download_of_another_program_stays_as_it_is() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    put_remote(&fake, "/content/m", b"new-new");
    let dir = TempDir::new("foreign-part");
    let foreign = dir.file("m.part", b"old");
    let to = dir.path().join("m");
    runtime
        .download(
            &machine.id,
            &remote("/content/m"),
            &to,
            None,
            &mut |_| {},
            &Cancel::new(),
        )
        .expect("download");
    assert_eq!(fs::read(&to).expect("file"), b"new-new");
    assert_eq!(fs::read(&foreign).expect("foreign file"), b"old");
    assert_eq!(names(&dir), ["m", "m.part"]);
}

#[test]
fn a_stream_without_a_length_that_breaks_off_is_fetched_again_never_taken_as_whole() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let bytes = pattern(40_000, 9);
    put_remote(&fake, "/content/out.bin", &bytes);
    // Chunked and cut in the middle of the chunk (a read error), then ended by closing the
    // connection early (a clean end that is too short).
    for chunked in [true, false] {
        fake.state().unsized_downloads = Some(chunked);
        fake.state().truncate_downloads = 1;
        let dir = TempDir::new("unsized");
        let to = dir.path().join("out.bin");
        let sha = runtime
            .download(
                &machine.id,
                &remote("/content/out.bin"),
                &to,
                None,
                &mut |_| {},
                &Cancel::new(),
            )
            .expect("download");
        let got = fs::read(&to).expect("file");
        assert!(
            got == bytes,
            "chunked: {chunked}: {} of {} bytes",
            got.len(),
            bytes.len()
        );
        assert_eq!(sha, hex(&bytes));
        assert_eq!(names(&dir), ["out.bin"]);
    }
}

#[test]
fn a_stream_without_a_length_that_always_breaks_off_ends_in_an_error_and_no_file() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    put_remote(&fake, "/content/out.bin", &pattern(40_000, 10));
    for chunked in [true, false] {
        fake.state().unsized_downloads = Some(chunked);
        fake.state().truncate_downloads = 1_000;
        let dir = TempDir::new("unsized-always");
        let to = dir.path().join("out.bin");
        let error = runtime
            .download(
                &machine.id,
                &remote("/content/out.bin"),
                &to,
                None,
                &mut |_| {},
                &Cancel::new(),
            )
            .expect_err("never whole");
        assert!(
            matches!(
                error,
                RemoteError::Transfer { .. } | RemoteError::ChecksumMismatch
            ),
            "chunked: {chunked}: {error:?}"
        );
        assert!(!to.exists(), "chunked: {chunked}");
    }
}

#[test]
fn a_stream_without_a_length_is_held_against_the_byte_limit_before_each_write() {
    let fake = Fake::start();
    let store = easylabs_remote::MemoryTokenStore::new();
    let mut limits = common::limits();
    limits.max_transfer_bytes = 10_000;
    let mut runtime = common::colab_with(&fake, &store, limits);
    let mut browser = common::Browser::new(&fake, common::BrowserMode::Visit);
    runtime
        .sign_in(&mut browser, &Cancel::new())
        .expect("sign-in");
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    put_remote(&fake, "/content/big.bin", &pattern(40_000, 11));
    fake.state().unsized_downloads = Some(true);
    let dir = TempDir::new("unsized-limit");
    let to = dir.path().join("big.bin");
    let mut most = 0;
    let error = runtime
        .download(
            &machine.id,
            &remote("/content/big.bin"),
            &to,
            None,
            &mut |transfer| most = most.max(transfer.done),
            &Cancel::new(),
        )
        .expect_err("too large");
    assert!(matches!(error, RemoteError::Transfer { .. }), "{error:?}");
    assert!(most <= 10_000, "{most}");
    assert!(names(&dir).is_empty(), "{:?}", names(&dir));
}

#[test]
fn an_empty_file_comes_back_empty_and_checked() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    put_remote(&fake, "/content/empty", b"");
    for expected in [None, Some(hex(b""))] {
        let dir = TempDir::new("empty-down");
        let to = dir.path().join("empty");
        let sha = runtime
            .download(
                &machine.id,
                &remote("/content/empty"),
                &to,
                expected.as_deref(),
                &mut |_| {},
                &Cancel::new(),
            )
            .expect("download");
        assert_eq!(sha, hex(b""));
        assert_eq!(fs::read(&to).expect("file"), b"");
        assert_eq!(names(&dir), ["empty"]);
    }
}
