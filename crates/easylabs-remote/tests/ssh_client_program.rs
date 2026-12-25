//! What the SSH client is started with besides its arguments, and which program it is.
//!
//! - It gets only a short list of variables of the environment, none that names a program
//!   to start or a library to load.
//! - It is a program file named by its full path: on Windows a file ending in `.exe`, so
//!   that no other program (such as `cmd.exe`) reads the arguments and no other file is
//!   started than the one named.
//! - It runs in its own folder, where nobody can leave a file who could not replace the
//!   client itself, and before its first session it has to show that it is an OpenSSH
//!   client that reads no file for `-F none`.

mod common;

use common::ssh::{Lab, Started};
use easylabs_remote::{Cancel, SshRuntime, SshTarget, system_ssh_client};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// The variables the client may get.
const ALLOWED: &[&str] = if cfg!(windows) {
    &["SystemRoot", "ProgramData", "SSH_AUTH_SOCK"]
} else if cfg!(target_os = "macos") {
    // The system itself gives this one to every program it starts.
    &["SSH_AUTH_SOCK", "__CF_USER_TEXT_ENCODING"]
} else {
    &["SSH_AUTH_SOCK"]
};

fn allowed(name: &str) -> bool {
    ALLOWED.iter().any(|allowed| {
        if cfg!(windows) {
            allowed.eq_ignore_ascii_case(name)
        } else {
            *allowed == name
        }
    })
}

/// The names in the environment of a start that are not on the list.
fn foreign(started: &Started) -> Vec<String> {
    started
        .environment
        .iter()
        .filter(|name| !allowed(name))
        .cloned()
        .collect()
}

#[test]
fn the_client_gets_only_the_variables_it_needs() {
    let lab = Lab::new("client-environment");
    let mut runtime = lab.runtime();
    runtime.check_connection(&Cancel::new()).expect("check");
    let started: Vec<Started> = lab.sessions().into_iter().chain(lab.probes()).collect();
    assert!(!started.is_empty());
    for start in &started {
        assert_eq!(foreign(start), Vec::<String>::new(), "{:?}", start.args);
    }
    assert_eq!(lab.violations(), "");
}

/// Variables that name a program to start, a library to load, or how a command would be
/// run, and one the client needs (`SSH_AUTH_SOCK`).
const SET_BY_THE_PARENT: &[(&str, &str)] = &[
    ("SSH_ASKPASS", "C:/evil/askpass.exe"),
    ("SSH_ASKPASS_REQUIRE", "force"),
    ("DISPLAY", ":0"),
    ("WAYLAND_DISPLAY", "wayland-0"),
    ("SSH_SK_HELPER", "C:/evil/sk-helper.exe"),
    ("SSH_SK_PROVIDER", "C:/evil/provider.dll"),
    ("SHELL", "C:/evil/shell.exe"),
    ("COMSPEC", "C:/evil/cmd.exe"),
    ("LD_PRELOAD", "/evil/lib.so"),
    ("SSH_AUTH_SOCK", "\\\\.\\pipe\\agent-of-the-test"),
];

/// Started a second time by the test below, with `SET_BY_THE_PARENT` in its environment;
/// in a normal run it ends at once.
#[test]
fn child_the_variables_of_the_parent_do_not_reach_the_client() {
    if std::env::var_os("EASYLABS_REMOTE_ENVIRONMENT_CHILD").is_none() {
        return;
    }
    let lab = Lab::new("client-environment-child");
    let mut runtime = lab.runtime();
    runtime.check_connection(&Cancel::new()).expect("check");
    let started: Vec<Started> = lab.sessions().into_iter().chain(lab.probes()).collect();
    assert!(!started.is_empty());
    for start in &started {
        for (name, _) in SET_BY_THE_PARENT {
            let reached = start
                .environment
                .iter()
                .any(|seen| seen.eq_ignore_ascii_case(name));
            assert_eq!(
                reached,
                *name == "SSH_AUTH_SOCK",
                "{name} in {:?}",
                start.args
            );
        }
    }
}

#[test]
fn variables_that_name_a_program_or_a_library_never_reach_the_client() {
    let output = Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "child_the_variables_of_the_parent_do_not_reach_the_client",
            "--nocapture",
        ])
        .env("EASYLABS_REMOTE_ENVIRONMENT_CHILD", "1")
        .envs(SET_BY_THE_PARENT.iter().copied())
        .output()
        .expect("the test runs itself");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

/// Writes a file `name` into `folder` that, run by `cmd.exe`, leaves `marker.txt`.
fn batch(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, "@echo hit> \"%~dp0marker.txt\"\r\n").expect("batch file");
    path
}

#[test]
fn a_client_that_is_no_program_file_named_by_its_full_path_is_refused_before_it_starts() {
    let lab = Lab::new("client-program");
    let folder = lab.dir.path().join("clients");
    std::fs::create_dir_all(&folder).expect("folder");
    // Names no program of this computer has: a name that is searched for, or a path that
    // starts in the working folder of the test.
    let mut bad: Vec<PathBuf> = vec![
        PathBuf::from("easylabs-no-such-client"),
        PathBuf::from("bin/easylabs-no-such-client"),
    ];
    if cfg!(windows) {
        bad.extend([
            batch(&folder, "ssh.cmd"),
            batch(&folder, "ssh.bat"),
            batch(&folder, "ssh.BAT"),
            batch(&folder, "ssh.ps1"),
            batch(&folder, "ssh.com"),
            // Without an ending, `ssh.exe` next to it would start instead: a file other
            // than the one named.
            lab.home.join("ssh"),
            PathBuf::from("easylabs-no-such-client.exe"),
            lab.home.join("ssh.exe."),
            lab.home.join("ssh.exe:stream"),
        ]);
    }
    for client in bad {
        let mut settings = lab.settings();
        settings.client = client.clone();
        let made = SshRuntime::new(lab.target(), settings, common::limits());
        let error = match made {
            Err(error) => error,
            Ok(runtime) => {
                let mut runtime = runtime.with_clock(lab.clock.clone());
                runtime
                    .check_connection(&Cancel::new())
                    .expect_err("a client that is no program file")
            }
        };
        assert_eq!(error.code(), "EL-REMOTE-109", "{client:?}: {error}");
        assert!(!folder.join("marker.txt").exists(), "{client:?} ran");
        assert!(lab.calls().is_empty(), "{client:?}");
        assert!(lab.probes().is_empty(), "{client:?}");
        // The message names neither the file nor its folder.
        assert!(!error.to_string().contains("clients"), "{error}");
    }
    // The program of the lab, named by its full path, also in other letters.
    for client in [lab.client.clone(), upper_ending(&lab.client)] {
        let mut settings = lab.settings();
        settings.client = client.clone();
        let mut runtime = SshRuntime::new(lab.target(), settings, common::limits())
            .expect("runtime")
            .with_clock(lab.clock.clone());
        runtime.check_connection(&Cancel::new()).expect("check");
    }
}

/// `…\ssh.exe` as `…\ssh.EXE` on Windows; unchanged elsewhere.
fn upper_ending(path: &Path) -> PathBuf {
    if cfg!(windows) {
        path.with_extension("EXE")
    } else {
        path.to_path_buf()
    }
}

#[test]
fn the_client_runs_in_its_own_folder() {
    let lab = Lab::new("client-folder");
    let mut runtime = lab.runtime();
    runtime.check_connection(&Cancel::new()).expect("check");
    let sessions = lab.sessions();
    assert!(!sessions.is_empty());
    for session in &sessions {
        assert_eq!(same(&session.folder), same(&lab.home), "{:?}", session.args);
    }
    assert_eq!(lab.violations(), "");
}

/// A folder in a form two spellings of it share.
fn same(folder: &Path) -> String {
    folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .to_string_lossy()
        .to_lowercase()
}

#[test]
fn the_client_is_asked_once_what_it_is_before_its_first_session() {
    let lab = Lab::new("client-asked");
    let mut runtime = lab.runtime();
    let cancel = Cancel::new();
    runtime.check_connection(&cancel).expect("check");
    runtime.check_connection(&cancel).expect("check again");
    let probes = lab.probes();
    let firsts: Vec<&str> = probes.iter().map(|probe| probe.args[0].as_str()).collect();
    assert_eq!(firsts, ["-V", "-G"]);
    // `-V` in the folder of the client; `-G -F none` in a folder of its own that holds a
    // file named `none`, gone afterwards.
    assert_eq!(same(&probes[0].folder), same(&lab.home));
    assert_ne!(same(&probes[1].folder), same(&lab.home));
    assert!(!probes[1].folder.exists(), "{:?}", probes[1].folder);
    let at = probes[1]
        .args
        .iter()
        .position(|arg| arg == "-F")
        .expect("-F");
    assert_eq!(probes[1].args[at + 1], "none");
}

#[test]
fn a_client_that_cannot_show_that_it_reads_no_file_for_none_is_refused() {
    for scenario in [
        json!({"client_version": "PuTTY-Release-0.81"}),
        json!({"client_version": "dropbear_2024.86"}),
        json!({"none_is_a_file": true}),
        json!({"no_print_config": true}),
    ] {
        let lab = Lab::with("client-unproven", scenario.clone());
        let mut runtime = lab.runtime();
        let error = runtime
            .check_connection(&Cancel::new())
            .expect_err("an unproven client");
        assert_eq!(error.code(), "EL-REMOTE-110", "{scenario}: {error}");
        assert!(lab.calls().is_empty(), "{scenario}");
        // Nothing the client printed is part of the message.
        for word in ["PuTTY", "dropbear", "none-was-read"] {
            assert!(!error.to_string().contains(word), "{error}");
        }
    }
}

/// The real OpenSSH clients of this computer pass the check with the short environment
/// and reach the network: the connection to a port of this computer that nobody listens
/// on is refused. Nothing leaves this computer.
#[test]
fn the_real_clients_pass_the_check_and_reach_the_network_with_the_short_environment() {
    let git = PathBuf::from("C:\\Program Files\\Git\\usr\\bin\\ssh.exe");
    let of_git = (cfg!(windows) && git.is_file()).then_some(git);
    let clients: Vec<PathBuf> = system_ssh_client().into_iter().chain(of_git).collect();
    if clients.is_empty() {
        println!("SKIPPED: no SSH client of the system; this test needs it and was not run");
        return;
    }
    for client in clients {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
            listener.local_addr().expect("address").port()
        };
        let lab = Lab::new("client-real");
        let mut settings = lab.settings();
        settings.client = client.clone();
        settings.known_hosts_file = Some(lab.dir.path().join("known_hosts"));
        let target = SshTarget {
            host: "127.0.0.1".to_owned(),
            port,
            ..lab.target()
        };
        let mut runtime = SshRuntime::new(target, settings, common::limits()).expect("runtime");
        let error = runtime
            .check_connection(&Cancel::new())
            .expect_err("nobody listens");
        let said = runtime
            .last_client_message()
            .map(|text| text.shown().to_lowercase())
            .unwrap_or_default();
        assert_eq!(
            error.code(),
            "EL-REMOTE-020",
            "{client:?}: {error} / {said}"
        );
        assert!(said.contains("refused"), "{client:?}: {said}");
    }
}
