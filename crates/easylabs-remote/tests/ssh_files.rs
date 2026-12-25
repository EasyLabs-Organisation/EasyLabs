//! Files on an SSH machine against the test double of `ssh`: progress, resuming after a
//! broken connection, truncated files, wrong checksums, cancel.

mod common;

use common::{
    TempDir, pattern, remote,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{Cancel, RemoteError, RemotePath, RemoteRuntime, Transfer};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn remote_data(name: &str) -> RemotePath {
    remote(&format!("{WORK_DIR}/runs/r1/{name}"))
}

/// The calls of `ssh` that ran the script with this tag.
fn calls_of(lab: &Lab, tag: &str) -> Vec<Vec<String>> {
    lab.calls()
        .into_iter()
        .filter(|args| {
            args.last()
                .is_some_and(|line| line.contains(&format!(": easylabs-{tag};")))
        })
        .collect()
}

fn tails(lab: &Lab) -> Vec<String> {
    lab.calls()
        .into_iter()
        .filter_map(|args| {
            let line = args.last()?.clone();
            line.starts_with("'tail'").then_some(line)
        })
        .collect()
}

fn upload(
    lab: &Lab,
    local: &Path,
    to: &RemotePath,
    seen: &mut Vec<Transfer>,
) -> Result<String, RemoteError> {
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    runtime.upload(
        &machine,
        local,
        to,
        &mut |t| seen.push(t.clone()),
        &Cancel::new(),
    )
}

fn download(
    lab: &Lab,
    from: &RemotePath,
    to: &Path,
    expected: Option<&str>,
    seen: &mut Vec<Transfer>,
) -> Result<String, RemoteError> {
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    runtime.download(
        &machine,
        from,
        to,
        expected,
        &mut |t| seen.push(t.clone()),
        &Cancel::new(),
    )
}

fn leftovers(lab: &Lab, remote_path: &str) -> bool {
    lab.file(&format!("{remote_path}.part")).exists()
}

#[test]
fn a_file_goes_up_in_pieces_with_progress_and_a_checked_checksum() {
    let lab = Lab::new("upload");
    let bytes = pattern(25_000, 3);
    let local = lab.dir.file("my file; $x 'q'.bin", &bytes);
    let to = remote_data("data.bin");
    let mut seen = Vec::new();
    let sha = upload(&lab, &local, &to, &mut seen).expect("upload");
    assert_eq!(sha, hex(&bytes));
    assert_eq!(std::fs::read(lab.file(to.as_str())).expect("file"), bytes);
    assert!(!leftovers(&lab, to.as_str()));
    assert_eq!(seen.first().map(|t| t.done), Some(0));
    assert_eq!(seen.last().map(|t| t.done), Some(25_000));
    assert!(seen.iter().all(|t| t.total == Some(25_000)));
    assert!(seen.windows(2).all(|pair| pair[0].done <= pair[1].done));
    assert_eq!(lab.violations(), "");
}

#[test]
fn an_empty_file_and_an_existing_file_are_handled() {
    let lab = Lab::new("upload-empty");
    let to = remote_data("empty.bin");
    let sha = upload(&lab, &lab.dir.file("empty.bin", b""), &to, &mut Vec::new()).expect("empty");
    assert_eq!(sha, hex(b""));
    assert_eq!(std::fs::read(lab.file(to.as_str())).expect("file"), b"");
    let first = lab.dir.file("a.bin", &pattern(9_000, 1));
    let second_bytes = pattern(4_000, 2);
    let second = lab.dir.file("b.bin", &second_bytes);
    let target = remote_data("same.bin");
    upload(&lab, &first, &target, &mut Vec::new()).expect("first");
    upload(&lab, &second, &target, &mut Vec::new()).expect("replaced");
    assert_eq!(
        std::fs::read(lab.file(target.as_str())).expect("file"),
        second_bytes
    );
}

#[test]
fn a_cut_upload_goes_on_where_the_machine_has_stopped() {
    let lab = Lab::with(
        "upload-cut",
        json!({"counts": {"put_cut": 1}, "put_cut_bytes": 6000}),
    );
    let bytes = pattern(25_000, 7);
    let local = lab.dir.file("data.bin", &bytes);
    let to = remote_data("data.bin");
    let mut seen = Vec::new();
    upload(&lab, &local, &to, &mut seen).expect("upload");
    assert_eq!(std::fs::read(lab.file(to.as_str())).expect("file"), bytes);
    assert_eq!(calls_of(&lab, "put").len(), 2, "one cut, one that went on");
    assert!(
        seen.iter().any(|t| t.done == 6000),
        "the second try started at byte 6000: {seen:?}"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_truncated_upload_is_noticed_by_its_size_and_repeated() {
    let lab = Lab::with("upload-short", json!({"counts": {"put_short": 1}}));
    let bytes = pattern(12_000, 9);
    let local = lab.dir.file("data.bin", &bytes);
    let to = remote_data("data.bin");
    upload(&lab, &local, &to, &mut Vec::new()).expect("upload");
    assert_eq!(std::fs::read(lab.file(to.as_str())).expect("file"), bytes);
    assert_eq!(calls_of(&lab, "put").len(), 2);
}

#[test]
fn a_wrong_checksum_keeps_nothing_on_the_machine() {
    let lab = Lab::with("upload-sha", json!({"counts": {"sha_wrong": 1}}));
    let local = lab.dir.file("data.bin", &pattern(5_000, 1));
    let to = remote_data("data.bin");
    let error = upload(&lab, &local, &to, &mut Vec::new()).expect_err("mismatch");
    assert_eq!(error.code(), "EL-REMOTE-032", "{error}");
    assert!(!lab.file(to.as_str()).exists());
    assert!(!leftovers(&lab, to.as_str()));
}

#[test]
fn wrong_bytes_left_by_an_earlier_try_are_thrown_away_and_the_file_is_sent_again() {
    let lab = Lab::new("upload-bad-part");
    let bytes = pattern(15_000, 4);
    let local = lab.dir.file("data.bin", &bytes);
    let to = remote_data("data.bin");
    let part = lab.file(&format!("{}.part", to.as_str()));
    std::fs::create_dir_all(part.parent().expect("parent")).expect("folder");
    std::fs::write(&part, pattern(4_000, 99)).expect("bad part");
    upload(&lab, &local, &to, &mut Vec::new()).expect("upload");
    assert_eq!(std::fs::read(lab.file(to.as_str())).expect("file"), bytes);
    assert_eq!(
        calls_of(&lab, "put").len(),
        2,
        "resumed, found wrong, sent again"
    );
}

#[test]
fn a_file_over_the_limit_is_refused_before_any_call() {
    let lab = Lab::new("upload-limit");
    let mut settings = lab.settings();
    settings.max_transfer_bytes = 1_000;
    let mut runtime = easylabs_remote::SshRuntime::new(lab.target(), settings, common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let machine = runtime.machine_id().clone();
    let local = lab.dir.file("big.bin", &pattern(2_000, 1));
    let error = runtime
        .upload(
            &machine,
            &local,
            &remote_data("big.bin"),
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("too large");
    assert_eq!(error.code(), "EL-REMOTE-031");
    assert!(lab.calls().is_empty());
}

#[test]
fn a_cancelled_upload_leaves_no_finished_file() {
    let lab = Lab::new("upload-cancel");
    let local = lab.dir.file("data.bin", &pattern(30_000, 5));
    let to = remote_data("data.bin");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    let signal = cancel.clone();
    let error = runtime
        .upload(&machine, &local, &to, &mut |_| signal.cancel(), &cancel)
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    assert!(!lab.file(to.as_str()).exists());
}

#[test]
fn a_file_comes_down_with_progress_and_the_checksum_is_checked() {
    let lab = Lab::new("download");
    let bytes = pattern(25_000, 6);
    let from = remote_data("out.bin");
    std::fs::create_dir_all(lab.file(from.as_str()).parent().expect("parent")).expect("folder");
    std::fs::write(lab.file(from.as_str()), &bytes).expect("remote file");
    let dir = TempDir::new("download-local");
    let to = dir.path().join("out.bin");
    let mut seen = Vec::new();
    let sha = download(&lab, &from, &to, Some(&hex(&bytes)), &mut seen).expect("download");
    assert_eq!(sha, hex(&bytes));
    assert_eq!(std::fs::read(&to).expect("file"), bytes);
    assert!(!to.with_extension("bin.part").exists());
    assert_eq!(seen.last().map(|t| t.done), Some(25_000));
    assert!(seen.iter().all(|t| t.total == Some(25_000)));
    assert!(seen.windows(2).all(|pair| pair[0].done < pair[1].done));
    assert!(
        calls_of(&lab, "hash").is_empty(),
        "with a known checksum the machine is not asked to compute one"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn without_a_known_checksum_the_machine_computes_one_to_compare() {
    let lab = Lab::new("download-remote-sha");
    let bytes = pattern(9_000, 2);
    let from = remote_data("out.bin");
    std::fs::create_dir_all(lab.file(from.as_str()).parent().expect("parent")).expect("folder");
    std::fs::write(lab.file(from.as_str()), &bytes).expect("remote file");
    let dir = TempDir::new("download-local-2");
    let to = dir.path().join("out.bin");
    assert_eq!(
        download(&lab, &from, &to, None, &mut Vec::new()).expect("download"),
        hex(&bytes)
    );
    assert_eq!(calls_of(&lab, "hash").len(), 1);
    lab.set(json!({"counts": {"sha_wrong": 1}}));
    let to = dir.path().join("second.bin");
    let error = download(&lab, &from, &to, None, &mut Vec::new()).expect_err("mismatch");
    assert_eq!(error.code(), "EL-REMOTE-032");
    assert!(!to.exists() && !dir.path().join("second.bin.part").exists());
}

fn remote_file(lab: &Lab, name: &str, bytes: &[u8]) -> RemotePath {
    let from = remote_data(name);
    std::fs::create_dir_all(lab.file(from.as_str()).parent().expect("parent")).expect("folder");
    std::fs::write(lab.file(from.as_str()), bytes).expect("remote file");
    from
}

#[test]
fn a_cut_download_goes_on_from_the_bytes_it_has() {
    let lab = Lab::with("download-cut", json!({"counts": {"get_cut": 1}}));
    let bytes = pattern(25_000, 8);
    let from = remote_file(&lab, "out.bin", &bytes);
    let dir = TempDir::new("download-cut-local");
    let to = dir.path().join("out.bin");
    download(&lab, &from, &to, Some(&hex(&bytes)), &mut Vec::new()).expect("download");
    assert_eq!(std::fs::read(&to).expect("file"), bytes);
    let tails = tails(&lab);
    assert_eq!(tails.len(), 2);
    assert!(tails[0].contains("'+1'"));
    assert!(
        !tails[1].contains("'+1'"),
        "the second call continued: {tails:?}"
    );
}

#[test]
fn a_download_that_ends_short_is_never_taken_as_complete() {
    let lab = Lab::with("download-short", json!({"counts": {"get_short": 1}}));
    let bytes = pattern(20_000, 3);
    let from = remote_file(&lab, "out.bin", &bytes);
    let dir = TempDir::new("download-short-local");
    let to = dir.path().join("out.bin");
    download(&lab, &from, &to, Some(&hex(&bytes)), &mut Vec::new()).expect("download");
    assert_eq!(std::fs::read(&to).expect("file"), bytes);
    assert_eq!(tails(&lab).len(), 2);

    lab.set(json!({"counts": {"get_short": 100}}));
    // The counters of the double live in `state`; a new count needs a clean slate.
    let _ = std::fs::remove_dir_all(lab.home.join("state"));
    let second = dir.path().join("second.bin");
    let error = download(&lab, &from, &second, Some(&hex(&bytes)), &mut Vec::new())
        .expect_err("it never gets complete");
    assert_eq!(error.code(), "EL-REMOTE-031", "{error}");
    assert!(!second.exists(), "no file under the final name");
}

#[test]
fn a_wrong_checksum_removes_the_part_and_keeps_nothing() {
    let lab = Lab::new("download-bad-sha");
    let bytes = pattern(6_000, 5);
    let from = remote_file(&lab, "out.bin", &bytes);
    let dir = TempDir::new("download-bad-local");
    let to = dir.path().join("out.bin");
    let error = download(
        &lab,
        &from,
        &to,
        Some(&hex(b"something else")),
        &mut Vec::new(),
    )
    .expect_err("mismatch");
    assert_eq!(error.code(), "EL-REMOTE-032");
    assert!(!to.exists() && !dir.path().join("out.bin.part").exists());

    lab.set(json!({"corrupt_get": true}));
    let error = download(&lab, &from, &to, Some(&hex(&bytes)), &mut Vec::new())
        .expect_err("a damaged byte");
    assert_eq!(error.code(), "EL-REMOTE-032");
    assert!(!to.exists() && !dir.path().join("out.bin.part").exists());
}

#[test]
fn a_part_from_an_earlier_try_is_continued_and_other_oddities_are_refused() {
    let lab = Lab::new("download-part");
    let bytes = pattern(25_000, 1);
    let from = remote_file(&lab, "out.bin", &bytes);
    let dir = TempDir::new("download-part-local");
    let to = dir.path().join("out.bin");
    // The earlier try: cancelled after its first bytes, it leaves its partial copy and the
    // record of which file and version the bytes belong to.
    lab.set(json!({"slow_get_ms": 40}));
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    let signal = cancel.clone();
    let error = runtime
        .download(
            &machine,
            &from,
            &to,
            Some(&hex(&bytes)),
            &mut |t| {
                if t.done > 0 {
                    signal.cancel();
                }
            },
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    let kept = std::fs::metadata(dir.path().join("out.bin.part"))
        .expect("part")
        .len();
    assert!(kept > 0 && kept < 25_000, "{kept}");
    lab.set(json!({}));
    download(&lab, &from, &to, Some(&hex(&bytes)), &mut Vec::new()).expect("download");
    assert_eq!(std::fs::read(&to).expect("file"), bytes);
    let continued = format!("'+{}'", kept + 1);
    assert!(
        tails(&lab)
            .last()
            .is_some_and(|tail| tail.contains(&continued)),
        "{:?}",
        tails(&lab)
    );

    let error = download(&lab, &from, &to, None, &mut Vec::new()).expect_err("exists");
    assert_eq!(error.code(), "EL-REMOTE-033");
    let missing = remote_data("nothing.bin");
    let error = download(
        &lab,
        &missing,
        &dir.path().join("n.bin"),
        None,
        &mut Vec::new(),
    )
    .expect_err("missing");
    assert_eq!(error.code(), "EL-REMOTE-030");
    let error = download(
        &lab,
        &from,
        &dir.path().join("x.bin"),
        Some("ABC"),
        &mut Vec::new(),
    )
    .expect_err("bad checksum form");
    assert_eq!(error.code(), "EL-REMOTE-043");
}

#[test]
fn a_file_over_the_limit_is_not_fetched() {
    let lab = Lab::new("download-limit");
    let from = remote_file(&lab, "big.bin", &pattern(2_000, 1));
    let mut settings = lab.settings();
    settings.max_transfer_bytes = 1_000;
    let mut runtime = easylabs_remote::SshRuntime::new(lab.target(), settings, common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("download-limit-local");
    let error = runtime
        .download(
            &machine,
            &from,
            &dir.path().join("big.bin"),
            None,
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("too large");
    assert_eq!(error.code(), "EL-REMOTE-031");
    assert!(tails(&lab).is_empty());
}

#[test]
fn a_file_larger_than_what_may_be_fetched_now_is_refused_before_its_first_byte() {
    let lab = Lab::new("download-limited-now");
    let from = remote_file(&lab, "big.bin", &pattern(2_000, 1));
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("download-limited-now-local");
    let to = dir.path().join("big.bin");
    let mut fetch = |most: u64| {
        runtime.limit_downloads(most);
        runtime.download(&machine, &from, &to, None, &mut |_| {}, &Cancel::new())
    };
    assert_eq!(fetch(1_999).expect_err("too large").code(), "EL-REMOTE-031");
    assert!(tails(&lab).is_empty());
    fetch(2_000).expect("it fits");
}

#[test]
fn a_cancelled_download_stops_and_leaves_only_the_part() {
    let lab = Lab::with("download-cancel", json!({"slow_get_ms": 40}));
    let bytes = pattern(60_000, 2);
    let from = remote_file(&lab, "out.bin", &bytes);
    let dir = TempDir::new("download-cancel-local");
    let to = dir.path().join("out.bin");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    let signal = cancel.clone();
    let error = runtime
        .download(
            &machine,
            &from,
            &to,
            None,
            &mut |t| {
                if t.done > 0 {
                    signal.cancel();
                }
            },
            &cancel,
        )
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    assert!(!to.exists());
}

#[test]
fn names_with_spaces_quotes_semicolons_dollars_newlines_and_leading_dashes_are_refused() {
    for bad in [
        "/a b/c",
        "/a/it's",
        "/a/\"q\"",
        "/a/x;y",
        "/a/$HOME",
        "/a/line\nbreak",
        "/a/-rf x",
        "/a/`id`",
        "/a/../b",
    ] {
        let error = RemotePath::new(bad).expect_err(bad);
        assert_eq!(error.code(), "EL-REMOTE-034", "{bad:?}");
    }
    assert!(
        RemotePath::new("/a/-rf").is_ok(),
        "a dash inside a path is safe: every path starts with /"
    );
}
