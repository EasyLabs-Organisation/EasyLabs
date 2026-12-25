//! The key of the machine is always checked: every call of `ssh`, whatever it is for and
//! whatever the settings say, carries the same fixed options, each exactly once and with
//! its one value; the client reads no configuration file (`-F none`), and one named by the
//! person is refused; no value of the person can add an option of its own; an unknown or
//! changed key stops every kind of operation.

mod common;

use common::ssh::{Lab, WORK_DIR};
use easylabs_remote::{
    Cancel, Flow, Lane, RemoteCommand, RemoteError, RemotePath, RemoteRuntime, SshRuntime,
    SshTarget,
};
use serde_json::json;
use std::path::PathBuf;

/// The options that decide how the machine key is checked and which machine is reached,
/// by their names in lower case, with the one value each must have in every call. The
/// host and the port decide the name the key is looked up by; a list of known keys of its
/// own adds the two known-keys files.
fn pinned(host: &str, port: &str, known_hosts: Option<&str>) -> Vec<(&'static str, String)> {
    let lower = host.to_lowercase();
    let alias = if port == "22" {
        lower
    } else {
        format!("[{lower}]:{port}")
    };
    let mut all = vec![
        ("batchmode", "yes".to_owned()),
        ("stricthostkeychecking", "yes".to_owned()),
        ("verifyhostkeydns", "no".to_owned()),
        ("updatehostkeys", "no".to_owned()),
        ("checkhostip", "no".to_owned()),
        ("nohostauthenticationforlocalhost", "no".to_owned()),
        ("preferredauthentications", "publickey".to_owned()),
        ("clearallforwardings", "yes".to_owned()),
        ("forwardagent", "no".to_owned()),
        ("forwardx11", "no".to_owned()),
        ("permitlocalcommand", "no".to_owned()),
        ("localcommand", "none".to_owned()),
        ("tunnel", "no".to_owned()),
        ("ignoreunknown", "KnownHostsCommand".to_owned()),
        ("knownhostscommand", "none".to_owned()),
        ("proxycommand", "none".to_owned()),
        ("proxyjump", "none".to_owned()),
        ("pkcs11provider", "none".to_owned()),
        ("controlmaster", "no".to_owned()),
        ("controlpath", "none".to_owned()),
        ("controlpersist", "no".to_owned()),
        ("canonicalizehostname", "no".to_owned()),
        ("hostname", host.replace('%', "%%")),
        ("hostkeyalias", alias),
    ];
    if let Some(file) = known_hosts {
        all.push(("globalknownhostsfile", "none".to_owned()));
        all.push(("userknownhostsfile", file.to_owned()));
    }
    all
}

/// Options no call may carry in any form: reading more files or blocks of a file, a library
/// or an agent of its own.
const NEVER: &[&str] = &[
    "include",
    "match",
    "host",
    "securitykeyprovider",
    "identityagent",
    "permituserenvironment",
];

/// Every option of a call before `--`, by its name in lower case, in order: given as
/// `-o name=value`, as `-o "name value"`, or joined as `-oname=value`. The values of
/// `-F`, `-i`, `-p` and `-l` are skipped.
fn options(args: &[String]) -> Vec<(String, String)> {
    let dashes = args.iter().position(|arg| arg == "--").expect("--");
    let mut found = Vec::new();
    let mut index = 0;
    while index < dashes {
        let arg = args[index].as_str();
        let text = match arg {
            "-F" | "-i" | "-p" | "-l" => {
                index += 2;
                continue;
            }
            "-o" => {
                index += 1;
                args.get(index).map(String::as_str)
            }
            joined if joined.starts_with("-o") => Some(&joined[2..]),
            _ => None,
        };
        if let Some(text) = text {
            let (name, value) = text
                .split_once('=')
                .or_else(|| text.split_once(' '))
                .unwrap_or((text, ""));
            found.push((name.trim().to_lowercase(), value.trim().to_owned()));
        }
        index += 1;
    }
    found
}

/// Checks a call made for the lab's own target and settings.
fn check_call(args: &[String]) {
    check_call_for(args, "lab.example", "2222", None);
}

/// Checks a call: every pinned option exactly once with its value, nothing that could
/// weaken the check, no option twice, `-F` always, and after the host only the command.
fn check_call_for(args: &[String], host: &str, port: &str, known_hosts: Option<&str>) {
    let found = options(args);
    for (name, value) in pinned(host, port, known_hosts) {
        let values: Vec<&String> = found
            .iter()
            .filter(|(option, _)| option == name)
            .map(|(_, value)| value)
            .collect();
        assert_eq!(values, vec![&value], "{name} in {args:?}");
    }
    if known_hosts.is_none() {
        for name in ["userknownhostsfile", "globalknownhostsfile"] {
            assert!(
                found.iter().all(|(option, _)| option != name),
                "{name} in {args:?}"
            );
        }
    }
    let mut names = Vec::new();
    for (name, value) in &found {
        assert!(!NEVER.contains(&name.as_str()), "{name} in {args:?}");
        assert!(
            !value.to_lowercase().contains("password"),
            "{name}={value} in {args:?}"
        );
        assert!(!names.contains(name), "{name} twice in {args:?}");
        names.push(name.clone());
    }
    // No configuration file: `-F none`, exactly once.
    let config = args.iter().position(|arg| arg == "-F").expect("-F");
    assert_eq!(
        args.iter().filter(|arg| arg.as_str() == "-F").count(),
        1,
        "{args:?}"
    );
    assert_eq!(
        args.get(config + 1).map(String::as_str),
        Some("none"),
        "{args:?}"
    );
    // After the host only the command follows: one argument.
    let dashes = args.iter().position(|arg| arg == "--").expect("--");
    assert_eq!(args.len(), dashes + 3, "{args:?}");
}

#[test]
fn the_check_of_a_call_reads_every_form_of_an_option() {
    let lab = Lab::new("pinned-forms");
    let mut runtime = lab.runtime();
    runtime.check_connection(&Cancel::new()).expect("check");
    let call = lab.calls().pop().expect("a call");
    check_call(&call);
    // A call that changes one pinned option, in any form, is caught.
    let mutated = |from: &str, to: &[&str]| {
        let at = call.iter().position(|arg| arg == from).expect(from);
        let mut changed = call.clone();
        changed.splice(at - 1..=at, to.iter().map(|arg| (*arg).to_owned()));
        std::panic::catch_unwind(|| check_call(&changed)).is_err()
    };
    assert!(mutated("KnownHostsCommand=none", &[]));
    assert!(mutated(
        "KnownHostsCommand=none",
        &["-oKnownHostsCommand=/bin/true"]
    ));
    assert!(mutated(
        "StrictHostKeyChecking=yes",
        &["-oStrictHostKeyChecking=no"]
    ));
    assert!(mutated(
        "StrictHostKeyChecking=yes",
        &["-o", "StrictHostKeyChecking no"]
    ));
    assert!(mutated("ProxyJump=none", &["-o", "ProxyCommand=nc %h %p"]));
    assert!(mutated(
        "HostKeyAlias=[lab.example]:2222",
        &["-oHostKeyAlias=trusted.example"]
    ));
    assert!(mutated(
        "BatchMode=yes",
        &["-o", "BatchMode=yes", "-oBatchMode=yes"]
    ));
    assert!(mutated(
        "IgnoreUnknown=KnownHostsCommand",
        &["-oIgnoreUnknown=*"]
    ));
    assert!(mutated("ProxyCommand=none", &[]));
    assert!(mutated(
        "PKCS11Provider=none",
        &["-oPKCS11Provider=/tmp/x.so"]
    ));
    // A configuration file in place of `none` is caught as well.
    let at = call.iter().position(|arg| arg == "-F").expect("-F");
    let mut changed = call.clone();
    changed[at + 1] = "/home/anna/.ssh/config".to_owned();
    assert!(std::panic::catch_unwind(|| check_call(&changed)).is_err());
}

fn command(program: &str, args: &[&str]) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        lane: Lane::Control,
    }
}

/// Every kind of operation once: check, command, upload, download, checksum, measurement,
/// clean-up. Returns how many failed (none should).
fn every_operation(runtime: &mut SshRuntime, lab: &Lab) -> Vec<String> {
    let cancel = Cancel::new();
    let machine = runtime.machine_id().clone();
    let mut failures = Vec::new();
    let mut note = |what: &str, result: Result<(), easylabs_remote::RemoteError>| {
        if let Err(error) = result {
            failures.push(format!("{what}: {} {error}", error.code()));
        }
    };
    note("check", runtime.check_connection(&cancel).map(|_| ()));
    note(
        "command",
        runtime
            .execute(
                &machine,
                &command("count", &["2"]),
                &mut |_| Flow::Continue,
                &cancel,
            )
            .map(|_| ()),
    );
    let local = lab.dir.file("data.bin", b"0123456789");
    let remote = RemotePath::new(&format!("{WORK_DIR}/run/data.bin")).expect("path");
    note(
        "upload",
        runtime
            .upload(&machine, &local, &remote, &mut |_| {}, &cancel)
            .map(|_| ()),
    );
    note(
        "download",
        runtime
            .download(
                &machine,
                &remote,
                &lab.dir.path().join("back.bin"),
                None,
                &mut |_| {},
                &cancel,
            )
            .map(|_| ()),
    );
    note(
        "checksum",
        runtime.checksum(&machine, &remote, &cancel).map(|_| ()),
    );
    note("sample", runtime.sample_resources(&cancel).map(|_| ()));
    let run_dir = RemotePath::new(&format!("{WORK_DIR}/run")).expect("path");
    note("cleanup", runtime.cleanup_run_dir(&run_dir, &cancel));
    failures
}

#[test]
fn every_call_of_every_operation_carries_the_fixed_key_options() {
    let lab = Lab::new("pinned-every-call");
    let mut runtime = lab.runtime();
    let failures = every_operation(&mut runtime, &lab);
    assert!(failures.is_empty(), "{failures:?}");
    let calls = lab.calls();
    assert!(calls.len() >= 10, "{}", calls.len());
    for call in &calls {
        check_call(call);
    }
    assert_eq!(lab.violations(), "");
}

#[test]
fn no_setting_changes_the_key_options() {
    for known_hosts in [false, true] {
        for key in [false, true] {
            let lab = Lab::new("pinned-settings");
            let mut settings = lab.settings();
            let known = lab.dir.path().join("known_hosts");
            settings.known_hosts_file = known_hosts.then(|| known.clone());
            let target = SshTarget {
                key_file: key.then(|| lab.key.clone()),
                ..lab.target()
            };
            if !key {
                lab.set(json!({"key": ""}));
            }
            let mut runtime = SshRuntime::new(target, settings, common::limits())
                .expect("runtime")
                .with_clock(lab.clock.clone());
            runtime.check_connection(&Cancel::new()).expect("check");
            let known_value = known.to_string_lossy().replace('\\', "/");
            let calls = lab.calls();
            assert!(!calls.is_empty());
            for call in calls {
                check_call_for(
                    &call,
                    "lab.example",
                    "2222",
                    known_hosts.then_some(known_value.as_str()),
                );
                assert_eq!(call.iter().any(|arg| arg == "-i"), key, "{call:?}");
            }
            assert_eq!(lab.violations(), "");
        }
    }
}

#[test]
fn a_configuration_file_of_the_person_is_refused_whatever_else_is_set() {
    for known_hosts in [false, true] {
        for key in [false, true] {
            let lab = Lab::new("config-refused-settings");
            let mut settings = lab.settings();
            settings.user_config = Some(lab.dir.file("config", b"Host *\n  Port 22\n"));
            settings.known_hosts_file = known_hosts.then(|| lab.dir.path().join("known_hosts"));
            let target = SshTarget {
                key_file: key.then(|| lab.key.clone()),
                ..lab.target()
            };
            let error = SshRuntime::new(target, settings, common::limits())
                .expect_err("a configuration file");
            assert_eq!(error.code(), "EL-REMOTE-108", "{error}");
            assert!(lab.calls().is_empty());
        }
    }
}

#[test]
fn an_unknown_or_changed_key_stops_every_kind_of_operation() {
    for (scenario, code) in [("unknown", "EL-REMOTE-102"), ("changed", "EL-REMOTE-103")] {
        let lab = Lab::with("key-refused", json!({"host_key": scenario}));
        let mut runtime = lab.runtime();
        let failures = every_operation(&mut runtime, &lab);
        assert_eq!(failures.len(), 7, "{failures:?}");
        // Every one is the error of the key, by its code; no message names the machine.
        for failure in &failures {
            assert!(failure.contains(code), "{scenario}: {failure}");
            assert!(!failure.contains("lab.example"), "{scenario}: {failure}");
        }
        let cancel = Cancel::new();
        let machine = runtime.machine_id().clone();
        let error = runtime
            .execute(
                &machine,
                &command("count", &["1"]),
                &mut |_| Flow::Continue,
                &cancel,
            )
            .expect_err("refused");
        assert_eq!(error.code(), code);
        // Nothing reached the machine: no file was written, no folder made.
        assert!(!lab.file(WORK_DIR).exists());
        assert_eq!(lab.violations(), "");
    }
}

#[test]
fn values_of_the_person_never_become_options_of_their_own() {
    let lab = Lab::new("hostile-target");
    let new = |target: SshTarget| SshRuntime::new(target, lab.settings(), common::limits());
    for host in [
        "-oProxyCommand=calc",
        "-p",
        "anna@lab.example",
        "lab.example:2222",
        "lab.example%eth0",
        "[::1]",
        "(lab)",
        "lab example",
        "lab\nexample",
        "lab\texample",
        "lab..example",
        ".lab",
        "lab.-example",
        "lab.example.",
        "ssh://lab.example",
        "fe80::1%-oProxyCommand=x",
        "fe80::1%eth 0",
        "::1::2",
        "lab.exämple",
        "lab$(id)",
        "lab;id",
        "",
    ] {
        let error = new(SshTarget {
            host: host.to_owned(),
            ..lab.target()
        })
        .expect_err(host);
        assert_eq!(error.code(), "EL-REMOTE-101", "{host:?}");
    }
    for user in ["-oProxyCommand=calc", "a@b", "a\nb", "%u", "a%rb", ""] {
        let error = new(SshTarget {
            user: user.to_owned(),
            ..lab.target()
        })
        .expect_err(user);
        assert_eq!(error.code(), "EL-REMOTE-101", "{user:?}");
    }
    for key in [
        "-oProxyCommand=calc",
        "keys/%d/id",
        "keys/${USERNAME}/id",
        "keys\nid",
        "",
    ] {
        let error = new(SshTarget {
            key_file: Some(PathBuf::from(key)),
            ..lab.target()
        })
        .expect_err(key);
        assert_eq!(error.code(), "EL-REMOTE-101", "{key:?}");
    }
    for known in [
        "C:/keys/%d/known",
        "C:/keys/${USERNAME}/known",
        "with space",
        "a\"b",
        "a'b",
        "a\nb",
    ] {
        let mut settings = lab.settings();
        settings.known_hosts_file = Some(PathBuf::from(known));
        let error = SshRuntime::new(lab.target(), settings, common::limits()).expect_err(known);
        assert_eq!(error.code(), "EL-REMOTE-101", "{known:?}");
    }
    assert!(lab.calls().is_empty());

    // What is accepted stays one argument at its own place.
    for (host, user) in [
        ("10.0.0.7", "anna"),
        ("fe80::1%eth0", "anna"),
        ("::1", "Max Mustermann"),
        ("LAB-1.example", "a-b.c_d"),
    ] {
        lab.set(json!({"host": host, "user": user}));
        let target = SshTarget {
            host: host.to_owned(),
            user: user.to_owned(),
            ..lab.target()
        };
        let mut runtime = SshRuntime::new(target, lab.settings(), common::limits())
            .expect(host)
            .with_clock(lab.clock.clone());
        runtime.check_connection(&Cancel::new()).expect("check");
        let calls = lab.calls();
        let call = calls.last().expect("a call");
        check_call_for(call, host, "2222", None);
        let at = |what: &str| call.iter().position(|arg| arg == what).expect(what);
        assert_eq!(call[at("-l") + 1], user);
        assert_eq!(call[at("--") + 1], host);
        assert_eq!(call[at("-i") + 1], lab.key.to_string_lossy());
    }
    assert_eq!(lab.violations(), "");
}

/// Where the key belongs depends on the settings: the SSH program writes it into the list of
/// the account, which does not count with a list of its own, and the entry of another port
/// than 22 has another name.
#[test]
fn the_advice_on_a_machine_key_fits_a_list_of_its_own_and_every_port() {
    let unknown = RemoteError::HostKeyUnknown.to_string();
    assert!(unknown.contains("a list of your own"), "{unknown}");
    let changed = RemoteError::HostKeyChanged.to_string();
    for part in ["[<machine>]:<port>", "-f <file>", "a list of your own"] {
        assert!(changed.contains(part), "{part}: {changed}");
    }
}
