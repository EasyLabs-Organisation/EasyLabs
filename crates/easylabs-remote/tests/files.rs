//! Files: uploads in pieces through the contents API, downloads with `Range`, checksums.

mod common;

use common::{TempDir, fake::Fake, pattern, remote, signed_in};
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, Machine, MachineRequest, RemoteError, RemotePath,
    RemoteRuntime, Shape, Transfer,
};
use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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

fn remote_file(fake: &Fake, path: &str) -> Option<Vec<u8>> {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id]
        .files
        .get(path.trim_start_matches('/'))
        .cloned()
}

#[test]
fn an_upload_goes_in_ordered_pieces_creates_its_folders_and_returns_the_checksum() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("upload");
    let bytes = pattern(35_000, 1);
    let file = dir.file("data.bin", &bytes);
    let mut seen: Vec<Transfer> = Vec::new();
    let sha = runtime
        .upload(
            &machine.id,
            &file,
            &remote("/content/easylabs/runs/r1/data.bin"),
            &mut |transfer| seen.push(transfer.clone()),
            &Cancel::new(),
        )
        .expect("upload");
    assert_eq!(sha, hex(&bytes));
    assert_eq!(
        remote_file(&fake, "/content/easylabs/runs/r1/data.bin").as_deref(),
        Some(&bytes[..])
    );
    let puts = fake
        .state()
        .log
        .iter()
        .filter(|line| line.starts_with("PUT") && line.ends_with("data.bin"))
        .count();
    assert_eq!(puts, 4, "35 000 bytes in pieces of 10 000");
    assert_eq!(
        seen.last().map(|t| (t.done, t.total)),
        Some((35_000, Some(35_000)))
    );
    assert!(seen.windows(2).all(|pair| pair[0].done <= pair[1].done));
}

#[test]
fn an_empty_file_and_a_one_piece_file_are_uploaded_whole() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("small");
    for (name, bytes) in [("empty.bin", Vec::new()), ("small.bin", pattern(999, 2))] {
        let file = dir.file(name, &bytes);
        let target = format!("/content/{name}");
        let sha = runtime
            .upload(
                &machine.id,
                &file,
                &remote(&target),
                &mut |_| {},
                &Cancel::new(),
            )
            .expect("upload");
        assert_eq!(sha, hex(&bytes));
        assert_eq!(remote_file(&fake, &target), Some(bytes));
    }
}

#[test]
fn a_cut_download_is_resumed_and_checked() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let bytes = pattern(50_000, 4);
    put_remote(&fake, "/content/out/model.bin", &bytes);
    fake.state().truncate_downloads = 1;
    let dir = TempDir::new("resume");
    let target = dir.path().join("model.bin");
    let expected = hex(&bytes);
    let sha = runtime
        .download(
            &machine.id,
            &remote("/content/out/model.bin"),
            &target,
            Some(&expected),
            &mut |_| {},
            &Cancel::new(),
        )
        .expect("download");
    assert_eq!(sha, expected);
    assert_eq!(std::fs::read(&target).expect("file"), bytes);
    let gets = fake
        .state()
        .log
        .iter()
        .filter(|line| line.starts_with("GET") && line.ends_with("model.bin"))
        .count();
    assert_eq!(gets, 2);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .expect("folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
}

#[test]
fn a_download_with_a_wrong_checksum_keeps_nothing() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let bytes = pattern(20_000, 6);
    put_remote(&fake, "/content/out/model.bin", &bytes);
    fake.state().corrupt_downloads = true;
    let dir = TempDir::new("corrupt");
    let target = dir.path().join("model.bin");
    let error = runtime
        .download(
            &machine.id,
            &remote("/content/out/model.bin"),
            &target,
            Some(&hex(&bytes)),
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("corrupt");
    assert!(matches!(error, RemoteError::ChecksumMismatch), "{error:?}");
    assert_eq!(error.code(), "EL-REMOTE-032");
    assert_eq!(std::fs::read_dir(dir.path()).expect("folder").count(), 0);
}

#[test]
fn a_missing_remote_file_says_so_and_an_existing_local_file_is_kept() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("missing");
    let target = dir.path().join("nothing.bin");
    let error = runtime
        .download(
            &machine.id,
            &remote("/content/nothing.bin"),
            &target,
            None,
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("missing");
    assert!(matches!(error, RemoteError::RemoteFileMissing), "{error:?}");

    put_remote(&fake, "/content/there.bin", b"remote");
    let existing = dir.file("there.bin", b"local");
    let error = runtime
        .download(
            &machine.id,
            &remote("/content/there.bin"),
            &existing,
            None,
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("would replace");
    assert!(matches!(error, RemoteError::LocalFile { .. }), "{error:?}");
    assert_eq!(std::fs::read(&existing).expect("file"), b"local");
}

#[test]
fn cancelling_stops_an_upload_between_pieces() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("cancel-upload");
    let file = dir.file("big.bin", &pattern(60_000, 7));
    let cancel = Cancel::new();
    let trigger = cancel.clone();
    let error = runtime
        .upload(
            &machine.id,
            &file,
            &remote("/content/big.bin"),
            &mut |transfer| {
                if transfer.done > 0 {
                    trigger.cancel();
                }
            },
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    let puts = fake
        .state()
        .log
        .iter()
        .filter(|line| line.starts_with("PUT") && line.ends_with("big.bin"))
        .count();
    assert_eq!(puts, 1);
}

#[test]
fn remote_paths_are_absolute_and_plain() {
    for bad in [
        "relative/path",
        "/",
        "/a/../b",
        "/a/./b",
        "/a//b",
        "/a b",
        "/a/$HOME",
        "/a/{x}",
        "/a;b",
        "/a/'b",
        "/a/\\b",
        "/a/\nb",
        "/a/b/",
    ] {
        let error = RemotePath::new(bad).expect_err(bad);
        assert_eq!(error.code(), "EL-REMOTE-034", "{bad}");
    }
    let path = remote("/content/easylabs/run_1/model-2.bin");
    assert_eq!(path.as_str(), "/content/easylabs/run_1/model-2.bin");
    assert_eq!(
        path.parent().map(|p| p.as_str().to_owned()),
        Some("/content/easylabs/run_1".to_owned())
    );
    assert_eq!(
        path.parent()
            .and_then(|p| p.join("checkpoints/step-3.bin").ok())
            .map(|p| p.as_str().to_owned()),
        Some("/content/easylabs/run_1/checkpoints/step-3.bin".to_owned())
    );
    assert!(remote("/content").join("../etc").is_err());
}
