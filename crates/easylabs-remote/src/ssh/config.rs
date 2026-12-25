//! The one place that decides what the SSH client reads besides its command line, and
//! which options it gets there.
//!
//! **The client reads no configuration file, ever.** Every call starts with `-F none`
//! ([`NO_CONFIG_FILE`]): the OpenSSH client then skips the file of the account
//! (`~/.ssh/config`) and the one of the system, and opens no other file in their place. A
//! configuration file can run a program while it is read (`Match exec`), read more files
//! (`Include`), hand the connection to a program or to another machine (`ProxyCommand`,
//! `ProxyJump`), run a program after the login (`LocalCommand`) or load a library
//! (`PKCS11Provider`). Looking for such lines in the text of a file would only be safe if
//! it read the file exactly as the client does, with its quotes, `=`, empty words, other
//! names of the same option, files it includes and options of later versions. So no file
//! reaches the client, whatever its text: a configuration file the person names is refused
//! without being opened ([`check_settings`]), and what to reach is given in EasyLabs
//! itself, each value checked: the machine, the port, the account, the key file and the
//! list of known keys. Short names of a file (`Host`), jump hosts and other options of a
//! file are therefore not available.
//!
//! `none`, not the null device: a client built on a POSIX layer for Windows (MSYS,
//! Cygwin) opens `NUL` as an ordinary file of that name in its working folder, a file
//! anyone who can write there could leave.
//!
//! On top of that, every option that could weaken the check of the machine key, send the
//! connection elsewhere or start a program is pinned on the command line, in every call
//! ([`pinned`]): for these options the client keeps the first value it reads, and it reads
//! its command line before any file. With no file read this is a second wall, for a client
//! that would read one anyway. `Include` and `Match` cannot be pinned this way: they act
//! while a file is read, which is why no file is read at all.
//!
//! Files named for the client (the list of known keys) have to be plain absolute paths
//! that name a file: no device of Windows in any spelling (`NUL`, `CON:`, `nul.txt`,
//! `\\.\NUL`), nothing below `/dev/`, no `.` or `..` step, nothing the client would split
//! or fill in (white space, quotes, `%`, `$`), and no character that changes the direction
//! of text ([`file_value`]).
//!
//! **The client itself.** It is named by its full path; on Windows it has to be a file
//! ending in `.exe` ([`check_client`]). A name would be searched for, and a path without
//! an ending starts `<path>.exe`, another file than the one named; a batch file (`.bat`,
//! `.cmd`) runs in `cmd.exe`, which reads the arguments its own way. It runs in its own
//! folder ([`client_folder`]): a file left there (such as one named `none`) could only
//! come from someone who could replace the client as well. It gets a short list of
//! variables of the environment and no other ([`client_environment`]). Before its first
//! session it has to show, without a connection, that it is an OpenSSH client and reads
//! no file for `-F none` ([`PROBE_ARGS`], [`reads_no_file`]).

use super::target::{SshSettings, SshTarget};
use crate::RemoteError;
use std::{ffi::OsString, path::Path};

/// The variables of the environment the client gets, by name; every other one is left out.
///
/// - `SystemRoot` (Windows): without it the network of Windows does not start in the
///   client ("the requested service provider could not be loaded").
/// - `ProgramData` (Windows): the OpenSSH client of Windows ends at once without it; it
///   finds the list of known keys of the system there.
/// - `SSH_AUTH_SOCK`: the `ssh-agent` that holds keys with a passphrase. It names where to
///   reach the agent, not a program to start.
///
/// Left out, among all others: `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`, `DISPLAY` and
/// `WAYLAND_DISPLAY` (a program the client starts to ask or to tell something),
/// `SSH_SK_HELPER` (the program it starts for a security key), `SSH_SK_PROVIDER` (a
/// library for one), `SHELL`, `COMSPEC` and `PATH` (how and where it would find a program
/// to run a command with), `c28fc6f98a2c44abbbd89d6a3037d0d9_POSIX_FD_STATE` (left by the
/// SSH server of Windows in every login: it describes the channels of that login, and a
/// client that finds it waits for good on channels made otherwise), and everything the
/// client does not read.
pub(crate) const CLIENT_ENVIRONMENT: &[&str] = if cfg!(windows) {
    &["SystemRoot", "ProgramData", "SSH_AUTH_SOCK"]
} else {
    &["SSH_AUTH_SOCK"]
};

/// The variables of `parent` the client gets (see [`CLIENT_ENVIRONMENT`]). Names of
/// Windows are compared without regard to case, as Windows does.
pub(crate) fn client_environment(
    parent: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    parent
        .into_iter()
        .filter(|(name, _)| {
            let Some(name) = name.to_str() else {
                return false;
            };
            CLIENT_ENVIRONMENT.iter().any(|allowed| {
                if cfg!(windows) {
                    allowed.eq_ignore_ascii_case(name)
                } else {
                    *allowed == name
                }
            })
        })
        .collect()
}

/// Checks the path of the client (see the head of this module).
pub(crate) fn check_client(client: &Path) -> Result<(), RemoteError> {
    let refused = |reason| Err(RemoteError::SshClientRefused { reason });
    if !client.is_absolute() || client.file_name().is_none() || client.parent().is_none() {
        return refused(
            "the path is not the full path of a file (a name would be searched for, and another program of that name could start)",
        );
    }
    if cfg!(windows)
        && !client
            .extension()
            .is_some_and(|ending| ending.eq_ignore_ascii_case("exe"))
    {
        return refused(
            "the file does not end in .exe (a batch file or a script would be run by another program such as cmd.exe, and for a file without an ending Windows starts another file)",
        );
    }
    Ok(())
}

/// The folder the client runs in: its own. [`check_client`] made sure there is one.
pub(crate) fn client_folder(client: &Path) -> &Path {
    client.parent().unwrap_or(client)
}

/// The host the client is asked about in the check: a name that cannot exist.
pub(crate) const PROBE_HOST: &str = "probe.easylabs.invalid";

/// The host a file `none` names, which the client must not read.
pub(crate) const PROBE_TRAP: &str = "none-was-read-as-a-file.invalid";

/// What the file `none` in the folder of the check holds.
pub(crate) fn probe_trap_file() -> String {
    format!("HostName {PROBE_TRAP}\n")
}

/// The arguments of the check: print the configuration in force for [`PROBE_HOST`],
/// reading no file; no connection is made.
pub(crate) const PROBE_ARGS: &[&str] = &[
    "-G",
    "-F",
    NO_CONFIG_FILE,
    "-o",
    "CanonicalizeHostname=no",
    "--",
    PROBE_HOST,
];

/// Whether `-V` answered as an OpenSSH client (the client writes it to standard error).
pub(crate) fn is_openssh(version: &str) -> bool {
    version
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .is_some_and(|line| line.starts_with("OpenSSH_"))
}

/// Whether the check showed that the client reads no file for `-F none`: it ended well
/// and printed [`PROBE_HOST`] as the host, run in a folder whose file `none` names
/// another host ([`PROBE_TRAP`]).
pub(crate) fn reads_no_file(code: i32, printed: &str) -> bool {
    let mut host = None;
    for line in printed.lines() {
        if let Some(value) = line.trim().strip_prefix("hostname ") {
            host = Some(value.trim());
        }
    }
    code == 0 && host == Some(PROBE_HOST) && !printed.contains(PROBE_TRAP)
}

/// The value of `-F` in every call: read no configuration file at all.
pub(crate) const NO_CONFIG_FILE: &str = "none";

/// The longest path of a file named for the client, in bytes.
const MAX_PATH_BYTES: usize = 4096;

/// The options that decide how the machine key is checked, where the connection goes and
/// whether the client may start a program or load a library, as `-o` values, in the order
/// they are given. `known_hosts` is the list of known keys of its own, as [`file_value`]
/// gave it.
pub(crate) fn pinned(target: &SshTarget, known_hosts: Option<&str>) -> Vec<String> {
    let mut options = vec![
        "BatchMode=yes".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        "VerifyHostKeyDNS=no".to_owned(),
        "UpdateHostKeys=no".to_owned(),
        "CheckHostIP=no".to_owned(),
        // Without this a file could skip the check for the machine itself.
        "NoHostAuthenticationForLocalhost=no".to_owned(),
        "PreferredAuthentications=publickey".to_owned(),
        "ClearAllForwardings=yes".to_owned(),
        "ForwardAgent=no".to_owned(),
        "ForwardX11=no".to_owned(),
        "PermitLocalCommand=no".to_owned(),
        "LocalCommand=none".to_owned(),
        "Tunnel=no".to_owned(),
        // Clients older than `KnownHostsCommand` skip only that option.
        "IgnoreUnknown=KnownHostsCommand".to_owned(),
        "KnownHostsCommand=none".to_owned(),
        // Both: `ProxyJump=none` alone leaves a `ProxyCommand` of a file in force.
        "ProxyCommand=none".to_owned(),
        "ProxyJump=none".to_owned(),
        "PKCS11Provider=none".to_owned(),
        "ControlMaster=no".to_owned(),
        "ControlPath=none".to_owned(),
        "ControlPersist=no".to_owned(),
        "CanonicalizeHostname=no".to_owned(),
        // The client fills in `%` tokens in the host name: a `%` of an IPv6 zone is
        // written as `%%`.
        format!("HostName={}", target.host.replace('%', "%%")),
        // The name the key is looked up by, as the client would form it itself.
        format!("HostKeyAlias={}", key_alias(target)),
    ];
    if let Some(file) = known_hosts {
        options.push("GlobalKnownHostsFile=none".to_owned());
        options.push(format!("UserKnownHostsFile={file}"));
    }
    options
}

/// The name the client looks the machine key up by, as it forms it itself: the host in
/// lower case, or `[host]:port` for a port other than 22.
fn key_alias(target: &SshTarget) -> String {
    let host = target.host.to_ascii_lowercase();
    if target.port == 22 {
        host
    } else {
        format!("[{host}]:{}", target.port)
    }
}

/// Checks the files of the settings: a configuration file of the person is refused, unread
/// (see the head of this module); the list of known keys has to be a plain file.
pub(crate) fn check_settings(settings: &SshSettings) -> Result<(), RemoteError> {
    if settings.user_config.is_some() {
        return Err(RemoteError::SshConfigFileRefused);
    }
    if let Some(file) = &settings.known_hosts_file {
        file_value(file).map_err(|reason| RemoteError::InvalidTarget {
            field: "known_hosts_file",
            reason,
        })?;
    }
    Ok(())
}

/// The path as the client reads it in an option: forward slashes (the client takes them
/// on Windows too). Refused, with the reason: see the head of this module.
pub(crate) fn file_value(file: &Path) -> Result<String, &'static str> {
    let Some(text) = file.to_str() else {
        return Err("the path is not valid Unicode");
    };
    if text.is_empty() || text.len() > MAX_PATH_BYTES {
        return Err("the path has to be 1 to 4096 bytes long");
    }
    if text.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '"' | '\'' | '%' | '$')
            || crate::remote_text::changes_layout(c)
            || matches!(c, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
    }) {
        return Err(
            "the path may hold no white space, quotes, '%', '$', control characters or characters that change the direction of text",
        );
    }
    let slashed = text.replace('\\', "/");
    let lower = slashed.to_ascii_lowercase();
    if lower.starts_with("//./") || lower.starts_with("//?/") || lower.starts_with("/dev/") {
        return Err("the path names a device, not a file");
    }
    if !file.is_absolute() && !(cfg!(windows) && is_drive_absolute(&slashed)) {
        return Err("the path has to be absolute");
    }
    for part in lower.split('/') {
        if part == "." || part == ".." {
            return Err("the path may have no . or .. step");
        }
        if names_a_device(part) {
            return Err("the path names a device of Windows, not a file");
        }
    }
    if lower == "none" {
        return Err("`none` is no file");
    }
    Ok(slashed)
}

/// `C:/...`: absolute on Windows.
fn is_drive_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

/// Whether a part of a path (in lower case) names a device of Windows: `con`, `prn`,
/// `aux`, `nul`, `com0` to `com9`, `lpt0` to `lpt9` (also with the superscript digits),
/// `conin$`, `conout$`, `clock$`; also with an extension, and with dots, spaces or a colon
/// at the end, all of which Windows drops. A drive (`c:`) is no device.
fn names_a_device(part: &str) -> bool {
    let trimmed = part.trim_end_matches([' ', '.', ':']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed).trim_end();
    const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "conin$", "conout$", "clock$"];
    let numbered = ["com", "lpt"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|digit| {
            matches!(
                digit,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    DEVICES.contains(&stem) || numbered
}

#[cfg(test)]
mod tests {
    use super::{
        PROBE_HOST, PROBE_TRAP, check_client, client_environment, file_value, is_openssh,
        names_a_device, reads_no_file,
    };
    use std::{ffi::OsString, path::Path};

    #[test]
    fn the_client_gets_only_the_variables_on_its_list() {
        let parent = [
            ("SSH_ASKPASS", "C:/evil/askpass.exe"),
            ("SSH_ASKPASS_REQUIRE", "force"),
            ("DISPLAY", ":0"),
            ("SSH_SK_HELPER", "C:/evil/helper.exe"),
            ("SSH_SK_PROVIDER", "C:/evil/provider.dll"),
            ("SHELL", "/bin/evil"),
            ("PATH", "C:/evil"),
            (
                "c28fc6f98a2c44abbbd89d6a3037d0d9_POSIX_FD_STATE",
                "AAAAAAICAgA=",
            ),
            ("SSH_AUTH_SOCK", "agent"),
            ("SYSTEMROOT", "C:/Windows"),
            ("ProgramData", "C:/ProgramData"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let mut kept: Vec<String> = client_environment(parent)
            .into_iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        kept.sort();
        if cfg!(windows) {
            assert_eq!(kept, ["ProgramData", "SSH_AUTH_SOCK", "SYSTEMROOT"]);
        } else {
            assert_eq!(kept, ["SSH_AUTH_SOCK"]);
        }
    }

    #[test]
    fn the_client_is_a_program_file_named_by_its_full_path() {
        for bad in ["ssh", "bin/ssh", "", "ssh.exe"] {
            assert!(check_client(Path::new(bad)).is_err(), "{bad:?}");
        }
        if cfg!(windows) {
            for bad in [
                "C:/tools/ssh",
                "C:/tools/ssh.cmd",
                "C:/tools/ssh.bat",
                "C:/tools/ssh.ps1",
                "C:/tools/ssh.com",
                "C:/tools/ssh.exe.",
                "C:/tools/ssh.exe ",
                "C:/tools/ssh.exe:stream",
                "C:/",
            ] {
                assert!(check_client(Path::new(bad)).is_err(), "{bad:?}");
            }
            for fine in [
                "C:/tools/ssh.exe",
                "C:\\Windows\\System32\\OpenSSH\\SSH.EXE",
            ] {
                assert!(check_client(Path::new(fine)).is_ok(), "{fine:?}");
            }
        } else {
            assert!(check_client(Path::new("/usr/bin/ssh")).is_ok());
            assert!(check_client(Path::new("/")).is_err());
        }
    }

    #[test]
    fn only_an_answer_that_shows_no_file_was_read_counts() {
        assert!(is_openssh("OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2\r\n"));
        assert!(is_openssh("\nOpenSSH_10.3p1, OpenSSL 3.5.7 9 Jun 2026\n"));
        for other in [
            "",
            "PuTTY-Release-0.81",
            "dropbear_2024.86",
            "x OpenSSH_9.9",
        ] {
            assert!(!is_openssh(other), "{other:?}");
        }
        let printed = |host: &str| format!("user anna\nhostname {host}\nport 22\n");
        assert!(reads_no_file(0, &printed(PROBE_HOST)));
        assert!(!reads_no_file(255, &printed(PROBE_HOST)));
        assert!(!reads_no_file(0, &printed(PROBE_TRAP)));
        assert!(!reads_no_file(0, ""));
        assert!(!reads_no_file(
            0,
            &format!("{}canonicaldomains {PROBE_TRAP}\n", printed(PROBE_HOST))
        ));
    }

    #[test]
    fn a_device_or_a_step_is_refused_in_every_spelling() {
        for bad in [
            "NUL", "nul", "Nul.txt", "nul:", "NUL.", "nul .txt", "CON:", "con", "COM1", "lpt9",
            "com¹", "CONIN$", "conout$", "clock$", "aux.json",
        ] {
            assert!(names_a_device(&bad.to_ascii_lowercase()), "{bad}");
        }
        for fine in [
            "known_hosts",
            "console",
            "nullable",
            "com10",
            "c:",
            "auxiliary",
        ] {
            assert!(!names_a_device(fine), "{fine}");
        }
        let absolute = |rest: &str| {
            if cfg!(windows) {
                format!("C:/{rest}")
            } else {
                format!("/{rest}")
            }
        };
        for bad in [
            "/dev/null".to_owned(),
            "/tmp/../dev/null".to_owned(),
            absolute("keys/../known"),
            absolute("keys/./known"),
            absolute("keys/NUL"),
            absolute("keys/CON:"),
            absolute("keys/nul.txt"),
            absolute("keys/con/known"),
            "\\\\.\\NUL".to_owned(),
            "\\\\?\\C:\\keys\\known".to_owned(),
            "//./nul".to_owned(),
            "none".to_owned(),
            "keys/known".to_owned(),
            absolute("keys/kn\u{202e}own"),
            absolute("keys/kn\u{200b}own"),
            absolute("with space/known"),
            absolute("%d/known"),
            absolute(&"a".repeat(5000)),
        ] {
            assert!(file_value(Path::new(&bad)).is_err(), "{bad:?}");
        }
        assert_eq!(
            file_value(Path::new(&absolute("keys\\known_hosts"))).as_deref(),
            Ok(absolute("keys/known_hosts").as_str())
        );
    }

    #[test]
    fn a_path_the_client_would_fill_in_from_the_environment_is_refused() {
        // The client replaces `${NAME}` in a file option by the variable of the
        // environment: the list it reads would not be the one named.
        for rest in ["keys/${USERNAME}/known", "keys/$HOME/known", "keys/known$"] {
            let path = if cfg!(windows) {
                format!("C:/{rest}")
            } else {
                format!("/{rest}")
            };
            assert!(file_value(Path::new(&path)).is_err(), "{path}");
        }
    }
}
