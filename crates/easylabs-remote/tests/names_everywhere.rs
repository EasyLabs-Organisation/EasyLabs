//! The names of the machine and of the account, its addresses and the folders of this
//! computer never show in an error or a debug output, whatever way the text takes: the
//! debug output of every public value, errors about paths outside a home folder, IPv6
//! addresses, and names inside a longer word. Free text of a remote travels only as
//! untrusted text, whose debug output is its length.

mod common;

use common::{
    TempDir,
    fake::{CLIENT_ID, CLIENT_SECRET, Fake},
    plan,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{
    Cancel, CommandEnd, Frame, GpuSample, Lane, MachineId, OutputLine, PlainCode, RemoteCommand,
    RemoteError, RemotePath, RemoteRuntime, RemoteText, ResourceSample, RunOutcome, RunPhase,
    SshRuntime, SshTarget, Transfer, Upload,
};
use serde_json::json;

/// Bits of the names that must not show, in any case.
const NAMES: &[&str] = &["lab.example", "anna", "10.0.0.7", "2001:db8"];

fn holds_a_name(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    NAMES.iter().copied().find(|name| lower.contains(name))
}

/// The folders of this computer that must not show: the home folder of the person and the
/// temporary folder of the tests, in every way a path can be written.
fn local_folders(dir: &TempDir) -> Vec<String> {
    let mut folders = vec![dir.path().to_string_lossy().into_owned()];
    for home in ["USERPROFILE", "HOME"] {
        if let Some(home) = std::env::var_os(home) {
            let home = home.to_string_lossy().into_owned();
            if home.len() > 3 {
                folders.push(home);
            }
        }
    }
    let mut forms = Vec::new();
    for folder in folders {
        forms.push(folder.replace('\\', "/").to_lowercase());
    }
    forms
}

fn holds_a_folder(text: &str, folders: &[String]) -> Option<String> {
    let text = text.replace("\\\\", "/").replace('\\', "/").to_lowercase();
    folders
        .iter()
        .find(|folder| text.contains(folder.as_str()))
        .cloned()
}

fn target_below(lab: &Lab, work_dir: &str) -> SshTarget {
    SshTarget {
        work_dir: RemotePath::new(work_dir).expect("path"),
        ..lab.target()
    }
}

#[test]
fn an_error_about_a_path_outside_a_home_folder_names_nothing() {
    let lab = Lab::with("names-outside-home", json!({"readonly_work": true}));
    let target = target_below(&lab, "/srv/anna/lab.example/work");
    let mut runtime = SshRuntime::new(target, lab.settings(), common::limits())
        .expect("runtime")
        .with_clock(lab.clock.clone());
    let mut errors = vec![
        runtime
            .check_connection(&Cancel::new())
            .expect_err("not writable"),
    ];
    let machine = runtime.machine_id().clone();
    let missing = RemotePath::new("/srv/anna/lab.example/none.bin").expect("path");
    errors.push(
        runtime
            .download(
                &machine,
                &missing,
                &lab.dir.path().join("none.bin"),
                None,
                &mut |_| {},
                &Cancel::new(),
            )
            .expect_err("missing"),
    );
    errors.push(
        runtime
            .checksum(&machine, &missing, &Cancel::new())
            .expect_err("missing"),
    );
    let folders = local_folders(&lab.dir);
    for error in &errors {
        for text in [format!("{error:?}"), error.to_string()] {
            assert_eq!(holds_a_name(&text), None, "{text}");
            assert_eq!(holds_a_folder(&text, &folders), None, "{text}");
            assert!(!text.contains("/srv"), "{text}");
        }
    }
}

#[test]
fn the_debug_output_of_every_public_value_names_nothing() {
    let lab = Lab::new("names-debug-values");
    let mut runtime = lab.runtime();
    let cancel = Cancel::new();
    let report = runtime.check_connection(&cancel).expect("connection");
    let machines = runtime.machines(&cancel).expect("machines");
    let dir = TempDir::new("names-debug-plan");
    let plan = plan(&dir);
    let below = |path: &str| RemotePath::new(path).expect("path");
    let outcome = RunOutcome {
        status: easylabs_ir::RunStatus::Finished,
        last_step: Some(3),
        checkpoints: vec![dir.path().join("checkpoints").join("step-3.bin")],
        checkpoints_dropped: 0,
        reconnects: 0,
    };
    let said = "ssh:anna@lab.example:2222 closed by 10.0.0.7 and 2001:db8::42";
    let texts = [
        format!("{:?}", runtime.machine_id()),
        format!("{:?}", MachineId::new("ssh:anna@lab.example:2222")),
        format!("{machines:?}"),
        format!("{report:?}"),
        format!("{:?}", below(WORK_DIR)),
        format!("{:?}", below("/srv/anna/lab.example/x")),
        format!("{plan:?}"),
        format!(
            "{:?}",
            Upload {
                local: dir.path().join("model.bin"),
                remote: below("/srv/anna/model.bin"),
            }
        ),
        format!("{outcome:?}"),
        format!(
            "{:?}",
            Transfer {
                done: 1,
                total: Some(2),
            }
        ),
        format!("{:?}", RunPhase::Uploading { index: 0 }),
        format!(
            "{:?}",
            RunPhase::Reconnecting {
                attempt: 1,
                cause: RemoteError::Disconnected {
                    reason: "the machine closed the connection",
                },
            }
        ),
        format!(
            "{:?}",
            RemoteCommand {
                program: "/srv/anna/bin/worker".to_owned(),
                args: vec!["--host=lab.example".to_owned()],
                lane: Lane::Main,
            }
        ),
        format!(
            "{:?}",
            OutputLine::stderr("Connection closed by 2001:db8::42 for anna")
        ),
        format!("{:?}", RemoteText::new(said)),
        format!(
            "{:?}",
            Frame::Error {
                code: PlainCode::new("E1").expect("code"),
                message: RemoteText::new("/srv/anna/lab.example is full"),
            }
        ),
        format!("{:?}", CommandEnd::Exited { code: Some(0) }),
    ];
    let folders = local_folders(&dir);
    for text in &texts {
        assert_eq!(holds_a_name(text), None, "{text}");
        assert_eq!(holds_a_folder(text, &folders), None, "{text}");
        assert!(!text.contains("/srv"), "{text}");
    }
}

/// What a machine says about its graphics card, and the client id of the person (which
/// names a Google project), stay out of every debug output; the name of a card is kept as
/// data, and the card of a machine is a plain code.
#[test]
fn the_debug_output_of_samples_and_of_the_colab_settings_names_nothing() {
    let card = "anna's card at lab.example";
    let sample = ResourceSample {
        schema_version: 1,
        at_ms: 5,
        cpu_percent: None,
        ram_used_mib: 1,
        ram_total_mib: 2,
        ram_limit_mib: None,
        process_rss_mib: None,
        process_peak_mib: None,
        gpus: vec![GpuSample {
            index: 0,
            name: card.to_owned(),
            mem_used_mib: 1,
            mem_total_mib: 2,
            util_percent: None,
            temperature_c: None,
        }],
    };
    let text = format!("{sample:?}");
    assert_eq!(holds_a_name(&text), None, "{text}");
    assert_eq!(sample.gpus[0].name, card, "the name stays data");

    let fake = Fake::start();
    let config = common::config(&fake);
    let runtime = common::colab(&fake, &easylabs_remote::MemoryTokenStore::new());
    for text in [
        format!("{:?}", config.client),
        format!("{config:?}"),
        format!("{runtime:?}"),
    ] {
        assert!(!text.contains(CLIENT_ID), "{text}");
        assert!(!text.contains(CLIENT_SECRET), "{text}");
        assert!(!text.contains("127.0.0.1"), "{text}");
    }
}

#[test]
fn addresses_of_every_kind_and_names_inside_longer_words_never_reach_an_error() {
    let text = "closed by 2001:db8::42 port 22, fe80::1%eth0, [2001:db8::7]:22, \
                ::ffff:10.0.0.7 and 10.0.0.7:22; /data/anna_work, anna.smith, ANNA, \
                lab.example-backup, C:\\Users\\anna\\x and C:/Users/anna/y";
    // A text like this is untrusted output; its debug output is its length only.
    let kept = RemoteText::new(text);
    assert_eq!(holds_a_name(&format!("{kept:?}")), None);
    assert_eq!(kept.untrusted(), text);
    // A machine reached by an IPv6 address whose client names it in its message: the
    // error names no address.
    for host in ["2001:db8::42", "fe80::1%eth0"] {
        let lab = Lab::with("names-ipv6", json!({"host": host, "unreachable": true}));
        let target = SshTarget {
            host: host.to_owned(),
            ..lab.target()
        };
        let mut runtime = SshRuntime::new(target, lab.settings(), common::limits())
            .expect("runtime")
            .with_clock(lab.clock.clone());
        let error = runtime
            .check_connection(&Cancel::new())
            .expect_err("refused");
        for shown in [error.to_string(), format!("{error:?}")] {
            assert_eq!(holds_a_name(&shown), None, "{shown}");
            for address in ["fe80::1", "::42", "eth0"] {
                assert!(!shown.contains(address), "{address} in {shown}");
            }
        }
        let said = runtime
            .last_client_message()
            .expect("the words of the client");
        assert!(said.untrusted().contains(host), "{}", said.shown());
    }
}
