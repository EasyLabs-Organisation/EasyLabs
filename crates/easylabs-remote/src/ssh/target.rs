//! Where to connect, how the client is run, and the argument list of `ssh`.
//!
//! Every value is data and goes to `ssh` as an argument of its own; nothing is put
//! together into a string for a shell. No password exists here: the client runs in batch
//! mode and never asks. The options that decide how the machine key is checked and where
//! the connection goes come from `config.rs`.

use super::config;
use crate::{MachineId, RemoteError, RemoteLimits, RemotePath};
use std::{ffi::OsString, path::PathBuf, time::Duration};

/// The machine to reach and the folder to work in.
///
/// Every value comes from the person who runs EasyLabs (its settings, or typed in), never
/// from a file of a project: a project of somebody else could otherwise choose which machine
/// is reached and with which key, and a key file on a network path
/// (`\\server\share\key`) contacts that server as soon as it is looked for.
#[derive(Clone, PartialEq, Eq)]
pub struct SshTarget {
    /// A name or an address (IPv4, or IPv6 without brackets, with an optional zone). No
    /// `user@`, no port, no brackets: the port and the user have fields of their own.
    pub host: String,
    /// The port of the SSH server.
    pub port: u16,
    /// The account on the machine.
    pub user: String,
    /// The private key file to log in with. Without one, the client uses its own default
    /// keys and an `ssh-agent`. EasyLabs never reads the file; only the client does. The
    /// path has to be absolute (the client runs in its own folder) and may hold no `%` or
    /// `$`, which the client would fill in.
    pub key_file: Option<PathBuf>,
    /// The working folder on the machine; everything EasyLabs puts there lives below it.
    pub work_dir: RemotePath,
}

/// How the SSH client is run and how large its transfers may be. No built-in values: the
/// caller fills everything, for example from the safety profile.
///
/// The files named here come from the person who runs EasyLabs, never from a file of a
/// project, for the reasons given at [`SshTarget`]: a network path contacts its server.
#[derive(Clone, PartialEq, Eq)]
pub struct SshSettings {
    /// The `ssh` program, for example from [`system_ssh_client`](crate::system_ssh_client):
    /// its full path, on Windows a file ending in `.exe` (else
    /// [`RemoteError::SshClientRefused`]). It runs in its own folder, with a short list of
    /// variables of the environment, and before its first session it has to show that it
    /// is an OpenSSH client that reads no configuration file for `-F none` (else
    /// [`RemoteError::SshClientUnproven`]).
    pub client: PathBuf,
    /// A list of known machine keys of its own, instead of the lists of the account and
    /// of the system. An absolute path of a file without white space, quotes, `%`, `$` or
    /// characters that change the direction of text; no device, no `.` or `..` step.
    pub known_hosts_file: Option<PathBuf>,
    /// Not supported; leave it `None`. EasyLabs hands no configuration file to the client:
    /// not one named here, not `~/.ssh/config`, not the one of the system. A file can run
    /// programs while it is read, read further files, or send the connection through a
    /// program or another machine, and no check of its text can promise to read it as the
    /// client does. Any value is refused with [`RemoteError::SshConfigFileRefused`] when
    /// the settings are checked, without the file being opened; the error explains what is
    /// not available (short names of machines, jump hosts, other options of a file) and
    /// what to enter instead.
    ///
    /// The field stays so that a caller that offers the choice gets this answer instead of
    /// having the file left out without a word.
    pub user_config: Option<PathBuf>,
    /// How often the client asks the server whether it is still there.
    pub alive_interval: Duration,
    /// How many of those questions may go unanswered before the client ends the session.
    pub alive_count: u32,
    /// The most bytes of the messages of `ssh` itself that are kept for diagnosis.
    pub diagnostic_bytes: usize,
    /// The bytes moved per step of a transfer.
    pub io_step_bytes: usize,
    /// The largest file that is sent or fetched over SSH. It can only lower
    /// [`RemoteLimits::max_transfer_bytes`], which holds for every way: the smaller of the
    /// two counts.
    pub max_transfer_bytes: u64,
}

/// Whether a character changes the direction or the look of other text, or is invisible.
fn hides_text(character: char) -> bool {
    crate::remote_text::changes_layout(character)
        || matches!(character, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
}

impl SshTarget {
    /// Checks the target without touching the machine or the file system.
    pub fn check(&self) -> Result<(), RemoteError> {
        let fail = |field, reason| Err(RemoteError::InvalidTarget { field, reason });
        if let Some(reason) = host_problem(&self.host) {
            return fail("host", reason);
        }
        if self.port == 0 {
            return fail("port", "it has to be 1 or more");
        }
        if self.user.is_empty() || self.user.len() > 256 {
            return fail("user", "it has to be 1 to 256 characters long");
        }
        if self.user.starts_with('-') {
            return fail("user", "it may not start with '-' (it would be an option)");
        }
        // `ssh` reads `%` as the start of a token it fills in itself. The characters a
        // shell reads as more than a name are refused as well: the client may hand the
        // name to a shell.
        if self.user.chars().any(|c| {
            c.is_control()
                || hides_text(c)
                || matches!(
                    c,
                    '@' | '%'
                        | ';'
                        | '&'
                        | '|'
                        | '<'
                        | '>'
                        | '('
                        | ')'
                        | '$'
                        | '`'
                        | '\''
                        | '"'
                        | '\\'
                        | '*'
                        | '?'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                        | '!'
                        | '#'
                )
        }) {
            return fail(
                "user",
                "it may hold neither control characters, characters that change the direction of text or are invisible, nor '@', '%' or a character a shell reads as more than a name",
            );
        }
        if let Some(key) = &self.key_file {
            let text = key.to_string_lossy();
            if text.is_empty() || text.starts_with('-') {
                return fail("key_file", "the path is empty or starts with '-'");
            }
            if !key.is_absolute() {
                return fail(
                    "key_file",
                    "the path has to be absolute: the client runs in its own folder, where a relative path would name another file",
                );
            }
            if text
                .chars()
                .any(|c| c.is_control() || matches!(c, '%' | '$') || hides_text(c))
            {
                return fail(
                    "key_file",
                    "the path may hold neither control characters, '%' or '$' (ssh would fill in a token or a variable of the environment there) nor characters that change the direction of text",
                );
            }
        }
        Ok(())
    }

    /// The name of the machine as the interface knows it. It holds the names of the
    /// machine and of the account: it is shown to the person, never written into an error
    /// or a record (its debug output hides it).
    pub fn machine_id(&self) -> MachineId {
        MachineId::new(format!("ssh:{}@{}:{}", self.user, self.host, self.port))
    }

    /// Checks that the key file exists and is a file. Only its metadata is looked at.
    pub(crate) fn check_key_file(&self) -> Result<(), RemoteError> {
        match &self.key_file {
            Some(key) if !key.is_file() => Err(RemoteError::InvalidTarget {
                field: "key_file",
                reason: "no such file",
            }),
            _ => Ok(()),
        }
    }
}

impl SshSettings {
    /// Checks that the settings can work. A configuration file of the person is read when
    /// the runtime is made, not here.
    pub fn check(&self) -> Result<(), RemoteError> {
        let fail = |field, reason| Err(RemoteError::InvalidTarget { field, reason });
        config::check_client(&self.client)?;
        if self.alive_interval.is_zero() {
            return fail("alive_interval", "has to be longer than zero");
        }
        if self.alive_count == 0 {
            return fail("alive_count", "has to be at least 1");
        }
        if self.diagnostic_bytes == 0 {
            return fail("diagnostic_bytes", "has to be at least 1");
        }
        if self.io_step_bytes == 0 {
            return fail("io_step_bytes", "has to be at least 1");
        }
        if self.max_transfer_bytes == 0 {
            return fail("max_transfer_bytes", "has to be at least 1");
        }
        config::check_settings(self)
    }
}

/// Why `host` cannot be the machine, or `None` if it can: a name or an IPv4 address of
/// labels with ASCII letters, digits, `-` and `_`, separated by single dots; or an IPv6
/// address without brackets, with an optional zone (`fe80::1%eth0`). Nothing else: no
/// `user@`, no port, no brackets, no space, no option.
fn host_problem(host: &str) -> Option<&'static str> {
    if host.is_empty() || host.len() > 253 {
        return Some("it has to be 1 to 253 characters long");
    }
    if host.starts_with('-') {
        return Some("it may not start with '-' (it would be an option)");
    }
    if host.contains(':') {
        let (address, zone) = match host.split_once('%') {
            Some((address, zone)) => (address, Some(zone)),
            None => (host, None),
        };
        if address.parse::<std::net::Ipv6Addr>().is_err() {
            return Some("a ':' is allowed only in an IPv6 address, written without brackets");
        }
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-');
        if let Some(zone) = zone
            && (zone.is_empty() || zone.starts_with('-') || !zone.bytes().all(plain))
        {
            return Some(
                "the zone of an IPv6 address may hold only ASCII letters, digits, '_', '.' and '-'",
            );
        }
        return None;
    }
    if host.contains('%') {
        return Some("a '%' is allowed only before the zone of an IPv6 address");
    }
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Some("every part between two dots has to be 1 to 63 characters long");
        }
        if label.starts_with('-') {
            return Some("no part between two dots may start with '-'");
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Some("only ASCII letters, digits, '-', '_' and single dots are allowed");
        }
    }
    None
}

fn whole_seconds(duration: Duration) -> u64 {
    duration
        .as_secs()
        .saturating_add(u64::from(duration.subsec_nanos() > 0))
        .max(1)
}

/// The arguments of `ssh` up to and including the machine, in front of the command.
///
/// Always `-F none` first: the client reads no configuration file at all (see
/// `config.rs`). Then the pinned options of `config.rs`, the time limits, the key, the
/// port, the account, and the machine after `--`. The settings were checked before
/// ([`SshSettings::check`]); a path that would not pass is left out rather than passed.
pub(crate) fn base_args(
    target: &SshTarget,
    settings: &SshSettings,
    limits: &RemoteLimits,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let known_hosts = settings
        .known_hosts_file
        .as_deref()
        .and_then(|file| config::file_value(file).ok());
    args.push(OsString::from("-F"));
    args.push(OsString::from(config::NO_CONFIG_FILE));
    args.push(OsString::from("-T"));
    let mut option = |text: String| {
        args.push(OsString::from("-o"));
        args.push(OsString::from(text));
    };
    for pinned in config::pinned(target, known_hosts.as_deref()) {
        option(pinned);
    }
    option(format!(
        "ConnectTimeout={}",
        whole_seconds(limits.connect_timeout)
    ));
    option(format!(
        "ServerAliveInterval={}",
        whole_seconds(settings.alive_interval)
    ));
    option(format!("ServerAliveCountMax={}", settings.alive_count));
    if let Some(key) = &target.key_file {
        option("IdentitiesOnly=yes".to_owned());
        args.push(OsString::from("-i"));
        args.push(key.clone().into_os_string());
    }
    args.push(OsString::from("-p"));
    args.push(OsString::from(target.port.to_string()));
    args.push(OsString::from("-l"));
    args.push(OsString::from(&target.user));
    args.push(OsString::from("--"));
    args.push(OsString::from(&target.host));
    args
}

/// The `ssh` of the system: `System32\OpenSSH\ssh.exe` on Windows, `/usr/bin/ssh`
/// elsewhere.
pub fn system_ssh_client() -> Result<PathBuf, RemoteError> {
    let path = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .ok_or(RemoteError::SshClientUnavailable { kind: None })?;
        PathBuf::from(root)
            .join("System32")
            .join("OpenSSH")
            .join("ssh.exe")
    } else {
        PathBuf::from("/usr/bin/ssh")
    };
    if path.is_file() {
        Ok(path)
    } else {
        Err(RemoteError::SshClientUnavailable {
            kind: Some(std::io::ErrorKind::NotFound),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SshSettings, SshTarget, base_args};
    use crate::{RemoteLimits, RemotePath, RetryPolicy};
    use std::{path::PathBuf, time::Duration};

    fn target() -> SshTarget {
        SshTarget {
            host: "lab.example".to_owned(),
            port: 2222,
            user: "anna".to_owned(),
            key_file: Some(absolute("a dir/my key; &x|y")),
            work_dir: RemotePath::new("/home/anna/easylabs").expect("path"),
        }
    }

    fn settings() -> SshSettings {
        SshSettings {
            client: if cfg!(windows) {
                PathBuf::from("C:\\tools\\ssh.exe")
            } else {
                PathBuf::from("/usr/bin/ssh")
            },
            known_hosts_file: None,
            user_config: None,
            alive_interval: Duration::from_secs(5),
            alive_count: 3,
            diagnostic_bytes: 4096,
            io_step_bytes: 65_536,
            max_transfer_bytes: 1 << 30,
        }
    }

    fn limits() -> RemoteLimits {
        RemoteLimits {
            connect_timeout: Duration::from_millis(7_500),
            request_timeout: Duration::from_secs(10),
            transfer_stall_timeout: Duration::from_secs(5),
            output_idle_timeout: Duration::from_secs(2),
            checksum_timeout: Duration::from_secs(20),
            poll_interval: Duration::from_millis(10),
            sign_in_timeout: Duration::from_secs(10),
            create_timeout: Duration::from_secs(10),
            operation_wait: Duration::from_secs(1),
            token_refresh_margin: Duration::from_secs(60),
            max_response_bytes: 1 << 20,
            max_line_bytes: 64 * 1024,
            upload_chunk_bytes: 10_000,
            max_transfer_bytes: 1 << 20,
            retry: RetryPolicy {
                attempts: 3,
                first_delay: Duration::from_millis(10),
                max_delay: Duration::from_millis(40),
            },
        }
    }

    fn text(args: &[std::ffi::OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    /// An absolute path on this system.
    fn absolute(rest: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\{rest}"))
        } else {
            PathBuf::from(format!("/{rest}"))
        }
    }

    /// `absolute(rest)` as the client reads it.
    fn absolute_value(rest: &str) -> String {
        absolute(rest).to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn the_arguments_are_separate_and_the_host_comes_after_two_dashes() {
        let args = text(&base_args(&target(), &settings(), &limits()));
        let position = |what: &str| args.iter().position(|arg| arg == what).expect(what);
        assert_eq!(
            args[position("-i") + 1],
            absolute("a dir/my key; &x|y").to_string_lossy()
        );
        assert_eq!(args[position("-p") + 1], "2222");
        assert_eq!(args[position("-l") + 1], "anna");
        assert_eq!(args[args.len() - 2], "--");
        assert_eq!(args[args.len() - 1], "lab.example");
        for fixed in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "VerifyHostKeyDNS=no",
            "UpdateHostKeys=no",
            "CheckHostIP=no",
            "PreferredAuthentications=publickey",
            "ClearAllForwardings=yes",
            "ConnectTimeout=8",
            "ServerAliveInterval=5",
            "ServerAliveCountMax=3",
            "IdentitiesOnly=yes",
        ] {
            assert_eq!(args[position(fixed) - 1], "-o", "{fixed}");
        }
        assert!(args.contains(&"-T".to_owned()));
        assert_eq!(args[position("-F") + 1], "none");
    }

    /// The value of every `-o` option, by its name in lower case, in order.
    fn options(args: &[String]) -> Vec<(String, String)> {
        args.windows(2)
            .filter(|pair| pair[0] == "-o")
            .filter_map(|pair| {
                let (name, value) = pair[1].split_once('=')?;
                Some((name.to_lowercase(), value.to_owned()))
            })
            .collect()
    }

    #[test]
    fn every_option_that_decides_the_key_check_or_the_machine_is_pinned_in_every_call() {
        // Every option that decides how the machine key is checked or which machine is
        // reached, with the one value it may have; `None` for the known-keys files, which
        // come only with a list of its own.
        let expected = |known: Option<&str>| {
            let mut all: Vec<(&str, String)> = vec![
                ("batchmode", "yes".to_owned()),
                ("stricthostkeychecking", "yes".to_owned()),
                ("verifyhostkeydns", "no".to_owned()),
                ("updatehostkeys", "no".to_owned()),
                ("checkhostip", "no".to_owned()),
                ("nohostauthenticationforlocalhost", "no".to_owned()),
                ("preferredauthentications", "publickey".to_owned()),
                ("permitlocalcommand", "no".to_owned()),
                ("localcommand", "none".to_owned()),
                ("clearallforwardings", "yes".to_owned()),
                ("forwardagent", "no".to_owned()),
                ("forwardx11", "no".to_owned()),
                ("tunnel", "no".to_owned()),
                ("knownhostscommand", "none".to_owned()),
                ("proxycommand", "none".to_owned()),
                ("proxyjump", "none".to_owned()),
                ("pkcs11provider", "none".to_owned()),
                ("controlmaster", "no".to_owned()),
                ("controlpath", "none".to_owned()),
                ("controlpersist", "no".to_owned()),
                ("canonicalizehostname", "no".to_owned()),
                ("hostname", "lab.example".to_owned()),
                ("hostkeyalias", "[lab.example]:2222".to_owned()),
            ];
            if let Some(file) = known {
                all.push(("globalknownhostsfile", "none".to_owned()));
                all.push(("userknownhostsfile", file.to_owned()));
            }
            all
        };
        let known = absolute_value("keys/known");
        for user_config in [None, Some(absolute("keys/config"))] {
            for known_hosts in [None, Some(absolute("keys/known"))] {
                let mut variant = settings();
                variant.user_config = user_config.clone();
                variant.known_hosts_file = known_hosts.clone();
                let args = text(&base_args(&target(), &variant, &limits()));
                let options = options(&args);
                for (name, value) in expected(known_hosts.as_ref().map(|_| known.as_str())) {
                    let found: Vec<&String> = options
                        .iter()
                        .filter(|(option, _)| option == name)
                        .map(|(_, value)| value)
                        .collect();
                    assert_eq!(found, vec![&value], "{name} in {args:?}");
                }
                for name in ["userknownhostsfile", "globalknownhostsfile"] {
                    let count = options.iter().filter(|(option, _)| option == name).count();
                    assert_eq!(count, usize::from(known_hosts.is_some()), "{name}");
                }
                // Older clients do not know `KnownHostsCommand`; they may skip only that.
                let at = |name: &str| options.iter().position(|(option, _)| option == name);
                assert!(at("ignoreunknown") < at("knownhostscommand"));
                assert_eq!(
                    options[at("ignoreunknown").expect("IgnoreUnknown")].1,
                    "KnownHostsCommand"
                );
                // No configuration file is read, also when the settings name one (they are
                // refused before arguments are made; even so, the file is not passed).
                assert_eq!(args.iter().filter(|arg| *arg == "-F").count(), 1);
                let position = args.iter().position(|arg| arg == "-F").expect("-F");
                assert_eq!(args[position + 1], "none");
                assert!(args.iter().all(|arg| !arg.contains("config")), "{args:?}");
                let all = args.join(" ").to_lowercase();
                for forbidden in [
                    "stricthostkeychecking=no",
                    "accept-new",
                    "password",
                    "sshpass",
                ] {
                    assert!(!all.contains(forbidden), "{forbidden}");
                }
            }
        }
    }

    #[test]
    fn the_key_is_looked_up_as_the_client_would_and_a_zone_is_not_a_token() {
        let plain = SshTarget {
            host: "Lab.Example".to_owned(),
            port: 22,
            ..target()
        };
        let args = text(&base_args(&plain, &settings(), &limits()));
        let options = options(&args);
        let value = |name: &str| {
            options
                .iter()
                .find(|(option, _)| option == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(value("hostkeyalias").as_deref(), Some("lab.example"));
        let zoned = SshTarget {
            host: "fe80::1%eth0".to_owned(),
            port: 22,
            ..target()
        };
        let args = text(&base_args(&zoned, &settings(), &limits()));
        let options = super::tests::options(&args);
        let hostname = options
            .iter()
            .find(|(option, _)| option == "hostname")
            .map(|(_, value)| value.as_str());
        assert_eq!(hostname, Some("fe80::1%%eth0"));
    }

    #[test]
    fn a_configuration_file_of_the_person_is_refused_with_its_own_error() {
        // Whatever the path and whatever else is set: the file is not used, and the error
        // is the one that says so, not an error of the path.
        for known in [None, Some(absolute("keys/known"))] {
            for file in [
                absolute("keys/config"),
                PathBuf::from("NUL"),
                PathBuf::from("keys/config"),
                PathBuf::from("/dev/null"),
                PathBuf::from("none"),
                PathBuf::new(),
            ] {
                let mut variant = settings();
                variant.known_hosts_file = known.clone();
                variant.user_config = Some(file.clone());
                assert_eq!(
                    variant.check().map_err(|error| error.code()),
                    Err("EL-REMOTE-108"),
                    "{file:?}"
                );
            }
        }
        let mut fine = settings();
        fine.known_hosts_file = Some(absolute("keys/known"));
        assert!(fine.check().is_ok());
    }

    #[test]
    fn a_target_that_could_become_an_option_or_a_shell_word_is_refused() {
        assert!(target().check().is_ok());
        let host = |name: &str| SshTarget {
            host: name.to_owned(),
            ..target()
        };
        for bad in [
            "",
            "-oProxyCommand=calc",
            "a b",
            "a;b",
            "a$b",
            "a'b",
            "a\nb",
            "host/../x",
            "lab\u{202e}elpmaxe",
            "lab\u{200b}.example",
        ] {
            assert!(host(bad).check().is_err(), "{bad:?}");
        }
        assert!(host("fe80::1%eth0").check().is_ok());
        assert!(host("10.0.0.7").check().is_ok());
        let user = |name: &str| SshTarget {
            user: name.to_owned(),
            ..target()
        };
        for bad in ["", "-l", "a@b", "a\nb"] {
            assert!(user(bad).check().is_err(), "{bad:?}");
        }
        assert!(user("Max Mustermann").check().is_ok());
        let no_port = SshTarget {
            port: 0,
            ..target()
        };
        assert!(no_port.check().is_err());
        // The client fills in `%` tokens and `${NAME}` of the environment in a key file.
        let key = |path: &str| SshTarget {
            key_file: Some(PathBuf::from(path)),
            ..target()
        };
        for bad in [
            "-i",
            "keys/%d/id",
            "keys/${USERNAME}/id",
            "keys/$HOME/id",
            "keys\nid",
            // The client runs in its own folder: a relative path would name another file
            // there than the one checked here.
            "keys/id",
            "id",
        ] {
            assert!(key(bad).check().is_err(), "{bad:?}");
        }
        assert!(
            SshTarget {
                key_file: Some(absolute("keys/my key")),
                ..target()
            }
            .check()
            .is_ok()
        );
    }

    #[test]
    fn settings_need_positive_values_and_a_splittable_free_path() {
        assert!(settings().check().is_ok());
        let mut bad = settings();
        bad.alive_count = 0;
        assert!(bad.check().is_err());
        let mut bad = settings();
        bad.known_hosts_file = Some(absolute("with space/known"));
        assert!(bad.check().is_err());
        let mut bad = settings();
        bad.max_transfer_bytes = 0;
        assert!(bad.check().is_err());
    }

    #[test]
    fn a_list_of_known_keys_that_is_no_list_is_refused() {
        for bad in [
            PathBuf::from("/dev/null"),
            PathBuf::from("/dev/zero"),
            PathBuf::from("/tmp/../dev/null"),
            PathBuf::from("NUL"),
            PathBuf::from("NUL:"),
            PathBuf::from("CON:"),
            PathBuf::from("nul"),
            PathBuf::from("Nul.txt"),
            absolute("keys/NUL"),
            absolute("keys/con.txt"),
            absolute("keys/COM1"),
            absolute("keys/../known"),
            absolute("keys/./known"),
            PathBuf::from("none"),
            PathBuf::from("NONE"),
            PathBuf::from("\\\\.\\NUL"),
            PathBuf::from("known_hosts"),
            absolute("keys/kn\u{202e}own"),
        ] {
            let mut variant = settings();
            variant.known_hosts_file = Some(bad.clone());
            assert!(variant.check().is_err(), "{bad:?}");
        }
        let mut fine = settings();
        fine.known_hosts_file = Some(absolute("keys/known_hosts"));
        assert!(fine.check().is_ok());
    }

    #[test]
    fn a_user_name_that_a_shell_would_read_as_more_than_a_name_is_refused() {
        let user = |name: &str| SshTarget {
            user: name.to_owned(),
            ..target()
        };
        for bad in [
            "a;b",
            "a$b",
            "a`b`",
            "a'b",
            "a\"b",
            "a|b",
            "a&b",
            "a>b",
            "a<b",
            "a(b)",
            "a\\b",
            "a*b",
            "a?b",
            "a!b",
            "a{b}",
            "a[b]",
            "a#b",
            "a\tb",
            "$(id)",
            "anna\u{202e}",
            "an\u{2066}na",
            "an\u{200b}na",
            "\u{feff}anna",
        ] {
            assert!(user(bad).check().is_err(), "{bad:?}");
        }
        for fine in ["anna", "Max Mustermann", "a.b-c_d", "ä"] {
            assert!(user(fine).check().is_ok(), "{fine:?}");
        }
    }

    #[test]
    fn the_machine_id_names_user_host_and_port_and_its_debug_output_hides_them() {
        let id = target().machine_id();
        assert_eq!(id.as_str(), "ssh:anna@lab.example:2222");
        let shown = format!("{id:?} {:?} {:?}", target(), settings());
        for name in ["anna", "lab.example", "my key", "easylabs"] {
            assert!(!shown.contains(name), "{name} in {shown}");
        }
    }
}
