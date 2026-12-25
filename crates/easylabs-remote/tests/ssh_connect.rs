//! The connection to an SSH machine against the test double of `ssh`: the check, the
//! errors of the login and of the machine key, the arguments of the client, and what the
//! interface `RemoteRuntime` means for a machine that is not rented.

mod common;

use common::ssh::{Lab, WORK_DIR};
use easylabs_remote::{
    Accelerator, Cancel, MachineRequest, MachineStatus, PlainCode, RemoteError, RemotePath,
    RemoteRuntime, Shape, SignInStep, SignInUi, SshRuntime, SshTarget, Tier,
};
use serde_json::json;

fn cancel() -> Cancel {
    Cancel::new()
}

#[test]
fn the_check_reports_system_graphics_card_and_a_writable_work_folder() {
    let lab = Lab::with("check", json!({"gpu": "Tesla T4"}));
    let mut runtime = lab.runtime();
    let report = runtime.check_connection(&cancel()).expect("check");
    assert_eq!(report.system, "Linux");
    assert_eq!(report.architecture, "x86_64");
    assert_eq!(report.work_dir.as_str(), WORK_DIR);
    assert_eq!(report.gpus.len(), 1);
    assert_eq!(report.gpus[0].name, "Tesla T4");
    assert_eq!(report.gpus[0].mem_total_mib, 15360);
    assert_eq!(report.gpu_note, None);
    assert!(
        lab.file(WORK_DIR).is_dir(),
        "the folder was created and proven writable"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_machine_without_a_card_or_with_a_broken_driver_has_no_cards() {
    let lab = Lab::new("no-gpu");
    let report = lab.runtime().check_connection(&cancel()).expect("check");
    assert!(report.gpus.is_empty() && !report.silent_driver);
    assert_eq!(report.gpu_note, None);
    lab.set(json!({"gpu_broken": true}));
    let report = lab.runtime().check_connection(&cancel()).expect("check");
    assert!(report.gpus.is_empty() && report.silent_driver);
    assert!(
        report
            .gpu_note
            .as_ref()
            .is_some_and(|note| note.untrusted().contains("NVIDIA-SMI has failed"))
    );
}

#[test]
fn every_argument_goes_to_ssh_on_its_own_and_the_security_options_are_there() {
    let lab = Lab::new("arguments");
    lab.runtime().check_connection(&cancel()).expect("check");
    let calls = lab.calls();
    assert_eq!(calls.len(), 3, "system, work folder, graphics cards");
    for args in &calls {
        let at = |what: &str| args.iter().position(|arg| arg == what).expect(what);
        assert_eq!(args[at("-i") + 1], lab.key.to_string_lossy());
        assert_eq!(args[at("-p") + 1], "2222");
        assert_eq!(args[at("-l") + 1], "anna");
        assert_eq!(args[args.len() - 3], "--");
        assert_eq!(args[args.len() - 2], "lab.example");
        assert!(
            args[args.len() - 1].starts_with("'") || args[args.len() - 1].starts_with("sh -c '")
        );
        for option in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "IdentitiesOnly=yes",
        ] {
            assert_eq!(args[at(option) - 1], "-o", "{option}");
        }
        let all = args.join("\n").to_lowercase();
        for forbidden in [
            "stricthostkeychecking=no",
            "accept-new",
            "sshpass",
            "passwordauth",
        ] {
            assert!(!all.contains(forbidden), "{forbidden}");
        }
    }
    assert_eq!(lab.violations(), "");
}

#[test]
fn each_refusal_has_its_own_error_and_stops_at_the_first_call() {
    let cases = [
        (
            json!({"host_key": "unknown"}),
            "EL-REMOTE-102",
            "fingerprint",
        ),
        (
            json!({"host_key": "changed"}),
            "EL-REMOTE-103",
            "intercepting",
        ),
        (
            json!({"auth": "rejected"}),
            "EL-REMOTE-104",
            "authorized_keys",
        ),
        (
            json!({"auth": "password_only"}),
            "EL-REMOTE-105",
            "never asks for",
        ),
        (
            json!({"unreachable": true}),
            "EL-REMOTE-020",
            "Connection refused",
        ),
        (
            json!({"readonly_work": true}),
            "EL-REMOTE-106",
            "Permission denied",
        ),
        (
            json!({"system": "windows"}),
            "EL-REMOTE-107",
            "not recognized",
        ),
    ];
    for (patch, code, in_message) in cases {
        let lab = Lab::with("refusal", patch.clone());
        let mut runtime = lab.runtime();
        let error = runtime.check_connection(&cancel()).expect_err("refused");
        assert_eq!(error.code(), code, "{patch}: {error}");
        if ["EL-REMOTE-020", "EL-REMOTE-106", "EL-REMOTE-107"].contains(&code) {
            // What the machine or its client said is kept apart from the error.
            assert!(!error.to_string().contains(in_message), "{patch}: {error}");
            let said = runtime.last_client_message().expect("what was said");
            assert!(
                said.untrusted().contains(in_message),
                "{patch}: {}",
                said.shown()
            );
        } else {
            assert!(error.to_string().contains(in_message), "{patch}: {error}");
        }
        let expected_calls = if code == "EL-REMOTE-106" { 2 } else { 1 };
        assert_eq!(lab.calls().len(), expected_calls, "{patch}");
        assert_eq!(lab.violations(), "", "{patch}");
    }
}

#[test]
fn a_missing_client_a_bad_target_and_a_missing_key_are_refused_before_any_call() {
    let lab = Lab::new("bad-setup");
    let mut settings = lab.settings();
    settings.client = lab.dir.path().join(if cfg!(windows) {
        "no-such-ssh.exe"
    } else {
        "no-such-ssh"
    });
    let mut runtime = SshRuntime::new(lab.target(), settings, common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let error = runtime.check_connection(&cancel()).expect_err("no client");
    assert_eq!(error.code(), "EL-REMOTE-100");

    let new = |target: SshTarget| SshRuntime::new(target, lab.settings(), common::limits());
    let mut hosts = Vec::new();
    for bad in ["-oProxyCommand=calc", "a b", "a;b", "$HOME", "a\nb", ""] {
        hosts.push(new(SshTarget {
            host: bad.to_owned(),
            ..lab.target()
        }));
    }
    hosts.push(new(SshTarget {
        user: "-oProxyCommand=calc".to_owned(),
        ..lab.target()
    }));
    hosts.push(new(SshTarget {
        key_file: Some(lab.dir.path().join("no such key")),
        ..lab.target()
    }));
    for result in hosts {
        assert_eq!(result.expect_err("refused").code(), "EL-REMOTE-101");
    }
    let mut zero = common::limits();
    zero.poll_interval = std::time::Duration::ZERO;
    assert!(SshRuntime::new(lab.target(), lab.settings(), zero).is_err());
    assert!(lab.calls().is_empty());
}

struct Quiet(Vec<SignInStep>);

impl SignInUi for Quiet {
    fn show(&mut self, step: &SignInStep) {
        self.0.push(step.clone());
    }

    fn pasted_address(&mut self) -> Option<String> {
        None
    }
}

#[test]
fn the_interface_for_a_machine_that_is_not_rented() {
    let lab = Lab::with("interface", json!({"gpu": "Tesla T4"}));
    let mut runtime = lab.runtime();
    assert_eq!(runtime.provider().id, "ssh");
    let account = runtime.account(&cancel()).expect("account");
    assert!(account.signed_in);
    assert_eq!(account.tier, None::<Tier>);
    let mut ui = Quiet(Vec::new());
    runtime.sign_in(&mut ui, &cancel()).expect("sign-in");
    assert_eq!(ui.0, [SignInStep::Done]);
    runtime.sign_out(&cancel()).expect("sign-out");
    assert!(lab.calls().is_empty(), "none of these touches the machine");

    let offers = runtime.offers(&cancel()).expect("offers");
    assert_eq!(offers.len(), 2);
    assert!(
        offers
            .iter()
            .any(|offer| offer.accelerator == Accelerator::Cpu)
    );
    assert!(
        offers.iter().any(|offer| offer.accelerator
            == Accelerator::Gpu(PlainCode::new("Tesla-T4").expect("code")))
    );

    let request = |accelerator| MachineRequest {
        accelerator,
        shape: Shape::Standard,
        image_version: None,
    };
    let machine = runtime
        .acquire(
            &request(Accelerator::Gpu(PlainCode::new("t4").expect("code"))),
            &cancel(),
        )
        .expect("a card is matched by a part of its name");
    assert_eq!(
        machine.accelerator,
        Accelerator::Gpu(PlainCode::new("Tesla-T4").expect("code"))
    );
    assert!(!machine.created_by_easylabs);
    assert_eq!(machine.id.as_str(), "ssh:anna@lab.example:2222");
    let error = runtime
        .acquire(
            &request(Accelerator::Gpu(PlainCode::new("A100").expect("code"))),
            &cancel(),
        )
        .expect_err("no such card");
    assert_eq!(error.code(), "EL-REMOTE-010");
    let error = runtime
        .acquire(
            &request(Accelerator::Tpu(PlainCode::new("v2").expect("code"))),
            &cancel(),
        )
        .expect_err("no tensor processor");
    assert_eq!(error.code(), "EL-REMOTE-010");

    assert_eq!(
        runtime.machines(&cancel()).expect("machines"),
        std::slice::from_ref(&machine)
    );
    assert_eq!(
        runtime.status(&machine.id, &cancel()).expect("status"),
        MachineStatus::Running(machine.clone())
    );
    let before = lab.calls().len();
    runtime
        .release(&machine.id, &cancel())
        .expect("release does nothing");
    assert_eq!(lab.calls().len(), before, "a release makes no call");

    let other = easylabs_remote::MachineId::new("ssh:bob@elsewhere:22");
    assert_eq!(
        runtime
            .status(&other, &cancel())
            .expect_err("not this machine")
            .code(),
        "EL-REMOTE-016"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_failed_check_is_an_error_and_never_a_gone_machine() {
    let lab = Lab::with("status-down", json!({"unreachable": true}));
    let mut runtime = lab.runtime();
    let id = runtime.machine_id().clone();
    let error = runtime.status(&id, &cancel()).expect_err("down");
    assert!(error.is_connection_problem(), "{error}");
}

#[test]
fn a_measurement_comes_in_the_format_of_the_other_runtimes() {
    let lab = Lab::with("sample", json!({"gpu": "Tesla T4"}));
    let sample = lab.runtime().sample_resources(&cancel()).expect("sample");
    assert_eq!(sample.ram_total_mib, 16_000);
    assert_eq!(sample.ram_used_mib, 8_000);
    assert_eq!(sample.ram_limit_mib, Some(2048));
    assert_eq!(sample.cpu_percent, None);
    assert_eq!(sample.gpus.len(), 1);
    assert_eq!(sample.gpus[0].mem_used_mib, 3000);
    assert_eq!(sample.gpus[0].temperature_c, None, "[N/A] is no value");
    let json = sample.to_json().expect("json");
    assert_eq!(
        easylabs_remote::ResourceSample::from_json(&json).expect("round trip"),
        sample
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_driver_that_does_not_answer_leaves_the_memory_measured() {
    let lab = Lab::with("sample-driver", json!({"gpu_broken": true}));
    let sample = lab.runtime().sample_resources(&cancel()).expect("sample");
    assert!(sample.gpus.is_empty());
    assert_eq!(sample.ram_total_mib, 16_000);
}

#[test]
fn only_a_folder_below_the_work_folder_is_removed() {
    let lab = Lab::new("cleanup");
    let mut runtime = lab.runtime();
    let run = format!("{WORK_DIR}/runs/run-1");
    std::fs::create_dir_all(lab.file(&run).join("checkpoints")).expect("run folder");
    std::fs::write(lab.file(&run).join("events.jsonl"), b"x").expect("file");
    let path = |text: &str| RemotePath::new(text).expect("path");
    runtime
        .cleanup_run_dir(&path(&run), &cancel())
        .expect("cleanup");
    assert!(!lab.file(&run).exists());
    assert!(
        lab.file(&format!("{WORK_DIR}/runs")).exists(),
        "only the run folder goes"
    );
    for refused in [WORK_DIR, "/home/anna", "/home/anna/easylabs-other/x", "/"] {
        if let Ok(path) = RemotePath::new(refused) {
            let error = runtime
                .cleanup_run_dir(&path, &cancel())
                .expect_err("refused");
            assert_eq!(error.code(), "EL-REMOTE-034", "{refused}");
        }
    }
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_cancelled_check_stops_before_it_calls() {
    let lab = Lab::new("cancelled-check");
    let signal = Cancel::new();
    signal.cancel();
    let error = lab
        .runtime()
        .check_connection(&signal)
        .expect_err("cancelled");
    assert_eq!(error, RemoteError::Cancelled);
    assert!(lab.calls().is_empty());
}

#[test]
fn the_system_client_is_found_or_reported() {
    match easylabs_remote::system_ssh_client() {
        Ok(path) => assert!(path.is_file()),
        Err(error) => assert_eq!(error.code(), "EL-REMOTE-100"),
    }
}
