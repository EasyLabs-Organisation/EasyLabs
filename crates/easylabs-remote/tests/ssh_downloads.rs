//! SSH downloads under the same rules as Colab: an empty file comes back empty, and a
//! partial copy of another version is never continued into a mix.

mod common;

use common::{
    TempDir, pattern, remote,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{Cancel, RemoteRuntime};
use sha2::{Digest, Sha256};
use std::fs;

fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn an_empty_file_goes_up_and_comes_back_with_and_without_a_checksum() {
    let lab = Lab::new("ssh-empty");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let path = remote(&format!("{WORK_DIR}/empty"));
    let local = lab.dir.file("source", b"");
    let cancel = Cancel::new();
    let sha = runtime
        .upload(&machine, &local, &path, &mut |_| {}, &cancel)
        .expect("upload");
    assert_eq!(sha, hex(b""));
    assert_eq!(
        fs::metadata(lab.file(path.as_str())).expect("remote").len(),
        0
    );
    for (name, expected) in [("with", Some(sha.as_str())), ("without", None)] {
        let to = lab.dir.path().join(name);
        let got = runtime
            .download(&machine, &path, &to, expected, &mut |_| {}, &cancel)
            .expect("download");
        assert_eq!(got, hex(b""));
        assert_eq!(fs::read(&to).expect("file"), b"");
    }
}

#[test]
fn a_partial_copy_of_another_version_is_fetched_again_not_continued() {
    let lab = Lab::new("ssh-foreign-part");
    let bytes = pattern(9_000, 4);
    let from = remote(&format!("{WORK_DIR}/out.bin"));
    fs::create_dir_all(lab.file(WORK_DIR)).expect("folder");
    fs::write(lab.file(from.as_str()), &bytes).expect("remote file");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    for expected in [None, Some(hex(&bytes))] {
        let dir = TempDir::new("ssh-foreign-part-local");
        let to = dir.path().join("out.bin");
        fs::write(dir.path().join("out.bin.part"), pattern(3_000, 99)).expect("part");
        dir.file("out.bin.part.id", common::other_record().as_bytes());
        let sha = runtime
            .download(
                &machine,
                &from,
                &to,
                expected.as_deref(),
                &mut |_| {},
                &Cancel::new(),
            )
            .expect("download");
        assert_eq!(sha, hex(&bytes));
        assert!(fs::read(&to).expect("file") == bytes);
    }
}
