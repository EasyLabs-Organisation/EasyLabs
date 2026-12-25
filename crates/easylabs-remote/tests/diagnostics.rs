//! Error messages and debug output name no local file, not even by its file name: the
//! folders above it can hold the name of the person's account, and an error holds fixed
//! texts only. The person knows which file they named; the error says what failed with it.

mod common;

use common::{TempDir, fake::Fake, plan, signed_in, ssh::Lab};
use easylabs_remote::{
    Accelerator, Cancel, MachineRequest, RemotePath, RemoteRuntime, Shape, run_remote,
};

/// A folder whose name stands for the name of the person's account.
const PRIVATE: &str = "Profile-Of-Someone-Private";

fn private_dir(name: &str) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new(name);
    let private = dir.path().join(PRIVATE);
    std::fs::create_dir_all(&private).expect("private folder");
    (dir, private)
}

fn assert_hidden(what: &str, text: &str) {
    assert!(!text.contains(PRIVATE), "{what}: {text}");
}

#[test]
fn a_local_file_error_of_an_ssh_upload_names_no_file() {
    let lab = Lab::new("diag-ssh-upload");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let (_dir, private) = private_dir("diag-ssh-upload-local");
    let error = runtime
        .upload(
            &machine,
            &private.join("missing.bin"),
            &RemotePath::new("/home/anna/easylabs/missing.bin").expect("path"),
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("no such file");
    assert_eq!(error.code(), "EL-REMOTE-033", "{error:?}");
    assert_hidden("message", &error.to_string());
    assert_hidden("debug", &format!("{error:?}"));
    assert!(!error.to_string().contains("missing.bin"), "{error}");
    assert!(error.to_string().contains("file to send"), "{error}");
}

#[test]
fn a_local_file_error_of_a_colab_upload_and_of_a_run_names_no_file() {
    let fake = Fake::start();
    let (mut runtime, _store) = signed_in(&fake);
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
    let (dir, private) = private_dir("diag-colab");
    let error = runtime
        .upload(
            &machine.id,
            &private.join("missing.bin"),
            &RemotePath::new("/content/missing.bin").expect("path"),
            &mut |_| {},
            &Cancel::new(),
        )
        .expect_err("no such file");
    assert_hidden("message", &error.to_string());
    assert_hidden("debug", &format!("{error:?}"));
    // A run whose local event file already holds events.
    let mut plan = plan(&dir);
    plan.local_events = private.join("events.jsonl");
    std::fs::write(&plan.local_events, b"{}\n").expect("used events");
    let error = run_remote(&mut runtime, &machine.id, &plan, &mut Quiet, &Cancel::new())
        .expect_err("used event file");
    assert_hidden("message", &error.to_string());
    assert!(!error.to_string().contains("events.jsonl"), "{error}");
    assert!(error.to_string().contains("local event file"), "{error}");
}

struct Quiet;

impl easylabs_remote::RunObserver for Quiet {}

#[test]
fn the_debug_output_of_an_ssh_machine_holds_no_local_path() {
    let lab = Lab::new(&format!("diag-debug-{PRIVATE}"));
    let runtime = lab.runtime();
    for (what, text) in [
        ("target", format!("{:?}", lab.target())),
        ("settings", format!("{:?}", lab.settings())),
        ("runtime", format!("{runtime:?}")),
    ] {
        assert_hidden(what, &text);
    }
    // Not even the name of the key file shows; only that one is set.
    let target = format!("{:?}", lab.target());
    assert!(!target.contains("id test key"), "{target}");
    assert!(target.contains("key_file: Some(\"<hidden>\")"), "{target}");
}
