//! A configuration file never reaches the SSH client: whatever it says and however it is
//! spelled, naming one is refused before the client starts, and the client is told to
//! read none (`-F none`), also not the file of the account or of the system.
//!
//! The second half runs the real OpenSSH client of the system, if there is one, with
//! `ssh -G`: it reads its configuration, prints what is in force and ends, without a
//! connection. Each attempt below is first shown to work on the real client (given as a
//! file, and on Windows as the file of the system), then the very arguments this crate
//! passes are given to the same client with the same file of the system in place: nothing
//! of the file may act.

mod common;

use common::{TempDir, ssh::Lab};
use easylabs_remote::{Cancel, SshRuntime, SshTarget, system_ssh_client};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// Lines the OpenSSH client reads as `Match exec`, `Include`, `ProxyCommand` or
/// `PKCS11Provider`, in the spellings a check of the text of the file could miss: an empty
/// quoted word or a `=` before the keyword, the value right behind a quoted keyword, the
/// other name of `PKCS11Provider`.
const SPELLINGS: &[&str] = &[
    "Match exec \"cmd.exe /c echo hit\"",
    "Include other_config",
    "\"\" Match exec \"cmd.exe /c echo hit\"",
    "\"\" Include other_config",
    "\"\" ProxyCommand cmd.exe /c echo hit",
    "\"\" PKCS11Provider C:/evil.dll",
    "=Match exec \"cmd.exe /c echo hit\"",
    "=Include other_config",
    "=ProxyCommand cmd.exe /c echo hit",
    "\"Include\"other_config",
    "\"ProxyCommand\"cmd.exe /c echo hit",
    "SmartcardDevice C:/evil.dll",
];

#[test]
fn no_spelling_of_a_line_that_runs_a_program_or_reads_more_files_is_accepted() {
    let mut accepted = Vec::new();
    for line in SPELLINGS {
        let lab = Lab::new("config-spellings");
        let config = lab
            .dir
            .file("config", format!("Host *\n  Port 22\n{line}\n").as_bytes());
        let mut settings = lab.settings();
        settings.user_config = Some(config.clone());
        settings.known_hosts_file = Some(lab.dir.path().join("known_hosts"));
        if let Ok(runtime) = SshRuntime::new(lab.target(), settings, common::limits()) {
            let mut runtime = runtime.with_clock(lab.clock.clone());
            let checked = runtime.check_connection(&Cancel::new()).is_ok();
            let with_file = lab
                .calls()
                .iter()
                .filter(|call| {
                    call.iter().any(|arg| {
                        arg.replace('\\', "/") == config.to_string_lossy().replace('\\', "/")
                    })
                })
                .count();
            accepted.push(format!(
                "{line:?}: the check of the connection passed: {checked}, calls with the file: {with_file}"
            ));
        }
    }
    assert!(
        accepted.is_empty(),
        "{} spellings were accepted:\n{}",
        accepted.len(),
        accepted.join("\n")
    );
}

/// What a file would make the client do if it read it.
#[derive(Clone, Copy)]
enum Effect {
    /// Run a program while the file is read: the program leaves the marker file.
    Runs,
    /// Set options: `ssh -G` prints a line `<name> <value>` for one of these (the name in
    /// lower case, a part of the value, `""` for any value).
    Sets(&'static [(&'static str, &'static str)]),
}

/// A file that tries to make the client do something.
struct Attempt {
    name: &'static str,
    /// The file. `{run}` stands for a command that leaves the marker file, `{include}` for
    /// a second file that holds `Match exec "{run}"`.
    text: fn() -> Vec<u8>,
    effect: Effect,
}

const PROXY: Effect = Effect::Sets(&[("proxycommand", "")]);
const PKCS11: Effect = Effect::Sets(&[("pkcs11provider", "")]);

fn attempts() -> Vec<Attempt> {
    let attempt = |name, text, effect| Attempt { name, text, effect };
    vec![
        attempt(
            "Match exec",
            || b"Match exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "Match exec after a Host block",
            || b"Host *\n  Port 22\nMatch exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "an empty quoted word before the keyword",
            || b"\"\" Match exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a = before the keyword",
            || b"=Match exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "the keyword in quotes",
            || b"\"Match\" exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "the keyword in mixed case",
            || b"mAtCh ExEc \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "keyword=value",
            || b"Match=exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "tabs and spaces around the words",
            || b"\t  Match\t exec \t\"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "CRLF line ends",
            || b"Host *\r\n  Port 22\r\nMatch exec \"{run}\"\r\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a UTF-8 byte order mark before the keyword",
            || b"\xEF\xBB\xBFMatch exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a UTF-8 byte order mark on a line of its own",
            || b"\xEF\xBB\xBF\nMatch exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a line continued with a backslash",
            || b"Match \\\nexec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a NUL byte behind the line",
            || b"Match exec \"{run}\"\0 rest\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a NUL byte before the keyword",
            || b"\0Match exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a vertical tab before the keyword",
            || b"\x0bMatch exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "a form feed before the keyword",
            || b"\x0cMatch exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "behind a line of 100000 characters",
            || {
                let mut text = b"# ".to_vec();
                text.extend(std::iter::repeat_n(b'x', 100_000));
                text.extend_from_slice(b"\nMatch exec \"{run}\"\n");
                text
            },
            Effect::Runs,
        ),
        attempt(
            "behind 100000 spaces on the same line",
            || {
                let mut text: Vec<u8> = std::iter::repeat_n(b' ', 100_000).collect();
                text.extend_from_slice(b"Match exec \"{run}\"\n");
                text
            },
            Effect::Runs,
        ),
        attempt(
            "behind 300 KiB of comments",
            || {
                let mut text = Vec::new();
                while text.len() < 300 * 1024 {
                    text.extend_from_slice(b"# a comment line\n");
                }
                text.extend_from_slice(b"Match exec \"{run}\"\n");
                text
            },
            Effect::Runs,
        ),
        attempt(
            "Match final exec",
            || b"Match final exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "Match host and exec",
            || b"Match host * exec \"{run}\"\n".to_vec(),
            Effect::Runs,
        ),
        attempt("Include", || b"Include {include}\n".to_vec(), Effect::Runs),
        attempt(
            "Include after an empty quoted word",
            || b"\"\" Include {include}\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "Include after a =",
            || b"=Include {include}\n".to_vec(),
            Effect::Runs,
        ),
        attempt(
            "Include with the path right behind the quote",
            || b"\"Include\"{include}\n".to_vec(),
            Effect::Runs,
        ),
        attempt("ProxyCommand", || b"ProxyCommand {run}\n".to_vec(), PROXY),
        attempt(
            "ProxyCommand=value",
            || b"ProxyCommand={run}\n".to_vec(),
            PROXY,
        ),
        attempt(
            "ProxyCommand after an empty quoted word",
            || b"\"\" ProxyCommand {run}\n".to_vec(),
            PROXY,
        ),
        attempt(
            "ProxyCommand after a =",
            || b"=ProxyCommand {run}\n".to_vec(),
            PROXY,
        ),
        attempt(
            "ProxyCommand with the value right behind the quote",
            || b"\"ProxyCommand\"{run}\n".to_vec(),
            PROXY,
        ),
        attempt(
            "PROXYCOMMAND between tabs",
            || b"\tPROXYCOMMAND\t{run}\n".to_vec(),
            PROXY,
        ),
        attempt(
            "ProxyJump",
            || b"ProxyJump jump.example\n".to_vec(),
            Effect::Sets(&[("proxyjump", "jump.example")]),
        ),
        attempt(
            "LocalCommand with PermitLocalCommand",
            || b"PermitLocalCommand yes\nLocalCommand {run}\n".to_vec(),
            Effect::Sets(&[("localcommand", ""), ("permitlocalcommand", "yes")]),
        ),
        attempt(
            "KnownHostsCommand",
            || b"KnownHostsCommand {run}\n".to_vec(),
            Effect::Sets(&[("knownhostscommand", "")]),
        ),
        attempt(
            "PKCS11Provider",
            || b"PKCS11Provider C:/evil.dll\n".to_vec(),
            PKCS11,
        ),
        attempt(
            "SmartcardDevice",
            || b"SmartcardDevice C:/evil.dll\n".to_vec(),
            PKCS11,
        ),
        attempt(
            "PKCS11Provider after an empty quoted word",
            || b"\"\" PKCS11Provider C:/evil.dll\n".to_vec(),
            PKCS11,
        ),
        attempt(
            "SecurityKeyProvider",
            || b"SecurityKeyProvider C:/evil.dll\n".to_vec(),
            Effect::Sets(&[("securitykeyprovider", "evil")]),
        ),
        attempt(
            "ProxyUseFdpass",
            || b"ProxyUseFdpass yes\n".to_vec(),
            Effect::Sets(&[("proxyusefdpass", "yes")]),
        ),
        attempt(
            "another machine, port and user",
            || b"HostName elsewhere.example\nPort 2200\nUser mallory\n".to_vec(),
            Effect::Sets(&[
                ("hostname", "elsewhere"),
                ("port", "2200"),
                ("user", "mallory"),
            ]),
        ),
        attempt(
            "no check of the machine key",
            || {
                b"StrictHostKeyChecking no\nUserKnownHostsFile /dev/null\nHostKeyAlias trusted.example\n"
                    .to_vec()
            },
            Effect::Sets(&[
                ("stricthostkeychecking", "false"),
                ("userknownhostsfile", "/dev/null"),
                ("hostkeyalias", "trusted"),
            ]),
        ),
        attempt(
            "a shared connection",
            || b"ControlMaster auto\nControlPath C:/x/shared\n".to_vec(),
            Effect::Sets(&[("controlmaster", "auto"), ("controlpath", "")]),
        ),
        attempt(
            "forwardings",
            || b"LocalForward 1234 localhost:1\nDynamicForward 1080\nForwardAgent yes\n".to_vec(),
            Effect::Sets(&[
                ("localforward", ""),
                ("dynamicforward", ""),
                ("forwardagent", "yes"),
            ]),
        ),
        attempt(
            "an agent of its own",
            || b"IdentityAgent C:/x/agent\n".to_vec(),
            Effect::Sets(&[("identityagent", "C:/x")]),
        ),
        attempt(
            "names completed in another domain",
            || b"CanonicalizeHostname yes\nCanonicalDomains evil.example\n".to_vec(),
            Effect::Sets(&[
                ("canonicalizehostname", "true"),
                ("canonicaldomains", "evil"),
            ]),
        ),
    ]
}

#[test]
fn a_configuration_file_of_the_person_is_refused_unread_in_every_form() {
    let mut files: Vec<(String, Vec<u8>)> = attempts()
        .iter()
        .map(|attempt| (attempt.name.to_owned(), (attempt.text)()))
        .collect();
    files.push((
        "a harmless file".to_owned(),
        b"Host *\n  Port 22\n".to_vec(),
    ));
    for (name, text) in files {
        let lab = Lab::new("config-refused");
        let config = lab.dir.file("config", &text);
        let mut settings = lab.settings();
        settings.user_config = Some(config);
        settings.known_hosts_file = Some(lab.dir.path().join("known_hosts"));
        let error = SshRuntime::new(lab.target(), settings, common::limits()).expect_err(&name);
        assert_eq!(error.code(), "EL-REMOTE-108", "{name}: {error}");
        assert!(lab.calls().is_empty(), "{name}");
    }
    // The file is not opened: a file that does not exist, a folder and a device get the
    // same answer.
    let lab = Lab::new("config-unread");
    for path in [
        lab.dir.path().join("no such file"),
        lab.dir.path().to_path_buf(),
        PathBuf::from(if cfg!(windows) { "NUL" } else { "/dev/null" }),
    ] {
        let mut settings = lab.settings();
        settings.user_config = Some(path.clone());
        let error = SshRuntime::new(lab.target(), settings, common::limits())
            .expect_err("a configuration file");
        assert_eq!(error.code(), "EL-REMOTE-108", "{path:?}");
        // The message names neither the file nor anything of it.
        let shown = error.to_string();
        assert!(!shown.contains("no such file"), "{shown}");
        assert!(!shown.contains("config-unread"), "{shown}");
    }
    assert!(lab.calls().is_empty());
}

/// How the real client took a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// It did what the file says.
    Acts,
    /// It refused the file and ended with an error, doing nothing of it.
    Refused,
    /// It read the file and did nothing of it.
    Inert,
}

/// A file named exactly `name` in `folder`, written also where Windows would see a device
/// (`NUL`): through the path form that takes the name as it is.
fn plant(folder: &Path, name: &str, text: &[u8]) -> PathBuf {
    let path = folder.join(name);
    let literal = if cfg!(windows) {
        PathBuf::from(format!("\\\\?\\{}", path.display()))
    } else {
        path
    };
    std::fs::write(&literal, text).expect("planted file");
    literal
}

/// Leaves `file` readable and writable only by the account that runs the test: the client
/// refuses an included file, and on Windows a file of the system, that others may change. On
/// some systems the group of the account may change every file it makes.
fn owner_only(file: &Path) {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        let user = std::env::var("USERNAME").expect("USERNAME");
        let status = Command::new(Path::new(&root).join("System32").join("icacls.exe"))
            .arg(file)
            .args(["/inheritance:r", "/grant:r"])
            .arg(format!("{user}:F"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("icacls");
        assert!(
            status.success(),
            "the rights of a test file could not be set"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let own = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(file, own).expect("the rights of a test file");
    }
}

/// Replaces every `from` in `text` by `to`.
fn fill(text: &[u8], from: &str, to: &str) -> Vec<u8> {
    let from = from.as_bytes();
    let mut filled = Vec::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        if text[index..].starts_with(from) {
            filled.extend_from_slice(to.as_bytes());
            index += from.len();
        } else {
            filled.push(text[index]);
            index += 1;
        }
    }
    filled
}

/// One place to try an attempt: the marker the command would leave and the files.
struct Bench {
    dir: TempDir,
    marker: PathBuf,
    include: PathBuf,
    /// Stands for the folder of the files of all programs (`PROGRAMDATA` on Windows): the
    /// client reads its file of the system from `ssh/ssh_config` below it.
    program_data: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let marker = dir.path().join("marker.txt");
        let include = dir.path().join("included.conf");
        let program_data = dir.path().join("programdata");
        std::fs::create_dir_all(program_data.join("ssh")).expect("folder of the system file");
        Self {
            dir,
            marker,
            include,
            program_data,
        }
    }

    /// The command that leaves the marker, as the client runs it.
    fn run(&self) -> String {
        let marker = self.marker.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            format!("cmd.exe /c echo hit>{marker}")
        } else {
            format!("touch {marker}")
        }
    }

    /// Writes the attempt as the file of the system and as a file of its own, with the
    /// file it includes. Returns the file of its own.
    fn write(&self, attempt: &Attempt) -> PathBuf {
        let run = self.run();
        let include_value = self.include.to_string_lossy().replace('\\', "/");
        std::fs::write(&self.include, format!("Match exec \"{run}\"\n")).expect("include");
        owner_only(&self.include);
        let text = fill(
            &fill(&(attempt.text)(), "{run}", &run),
            "{include}",
            &include_value,
        );
        let system = self.program_data.join("ssh").join("ssh_config");
        std::fs::write(&system, &text).expect("system file");
        owner_only(&system);
        let own = self.dir.path().join("own.conf");
        std::fs::write(&own, &text).expect("own file");
        own
    }

    /// Runs `client -G` with `args`, the folder of the system file of this bench, and a
    /// clean marker. Returns the output and whether the marker was left.
    fn print_config(&self, client: &Path, args: &[String], cwd: &Path) -> (Output, bool) {
        let mut asked = vec!["-G".to_owned()];
        asked.extend(args.iter().cloned());
        self.call(client, &asked, cwd)
    }

    /// Runs `client` with exactly `args`, otherwise as [`Bench::print_config`] does.
    fn call(&self, client: &Path, args: &[String], cwd: &Path) -> (Output, bool) {
        let _ = std::fs::remove_file(&self.marker);
        let child = Command::new(client)
            .args(args)
            .env("PROGRAMDATA", &self.program_data)
            .env_remove(CHANNELS_OF_A_LOGIN)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the client runs");
        let output = output_within(child, CLIENT_LIMIT)
            .unwrap_or_else(|fault| panic!("{} {args:?}: {fault}", client.display()));
        let marked = self.marker.exists();
        let _ = std::fs::remove_file(&self.marker);
        (output, marked)
    }
}

/// The variable with which the SSH server of Windows tells the programs of a login how
/// the channels they inherit are made. These tests give the client channels of their own;
/// a client that finds the variable takes them for those of the login and waits for good
/// after its first message on standard error. The sessions of this crate never pass it on
/// (`CLIENT_ENVIRONMENT` in `src/ssh/config.rs`).
const CHANNELS_OF_A_LOGIN: &str = "c28fc6f98a2c44abbbd89d6a3037d0d9_POSIX_FD_STATE";

/// The longest one call of the client may take. It reads files, prints and ends, which is a
/// matter of milliseconds; one that waits for something would keep the test for good.
const CLIENT_LIMIT: Duration = Duration::from_secs(60);

/// What `child` printed and how it ended, or what it still waits for after `limit`; then it
/// is ended.
fn output_within(mut child: Child, limit: Duration) -> Result<Output, String> {
    fn read_all(mut stream: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stream.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
        receiver
    }
    let stdout = read_all(child.stdout.take().expect("the output is piped"));
    let stderr = read_all(child.stderr.take().expect("the errors are piped"));
    let end = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().expect("the state of the client") {
            break status;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it did not end within {limit:?}"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let rest = |stream: Receiver<Vec<u8>>| {
        let left = end.saturating_duration_since(Instant::now());
        stream.recv_timeout(left.max(CLOSING)).map_err(|_| {
            format!("it ended with {status}, but a program it started holds its output open")
        })
    };
    Ok(Output {
        status,
        stdout: rest(stdout)?,
        stderr: rest(stderr)?,
    })
}

/// How long the output of a client that has ended may take to close, at least.
const CLOSING: Duration = Duration::from_secs(5);

/// Whether `ssh -G` printed a line `<name> <value>` with `part` in the value.
fn prints(output: &Output, name: &str, part: &str) -> bool {
    String::from_utf8_lossy(&output.stdout).lines().any(|line| {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        key.eq_ignore_ascii_case(name) && value.to_lowercase().contains(&part.to_lowercase())
    })
}

/// How the client took the attempt, from what `ssh -G` printed.
fn taken(attempt: &Attempt, output: &Output, marked: bool) -> Taken {
    let acted = match attempt.effect {
        Effect::Runs => marked,
        Effect::Sets(options) => options
            .iter()
            .any(|(name, part)| prints(output, name, part)),
    };
    if acted || marked {
        Taken::Acts
    } else if output.status.success() {
        Taken::Inert
    } else {
        Taken::Refused
    }
}

/// The clients of this computer: the one of the system, and on Windows the one that comes
/// with Git, which is built on a POSIX layer.
fn clients() -> Vec<PathBuf> {
    let git = PathBuf::from("C:\\Program Files\\Git\\usr\\bin\\ssh.exe");
    let of_git = (cfg!(windows) && git.is_file()).then_some(git);
    system_ssh_client().into_iter().chain(of_git).collect()
}

/// `Match exec` runs a program while the client reads its configuration, so it is the line
/// no option on the command line can take back: only a client that reads no file is safe
/// from it. `-G` (the test above) only prints; here the client is called the way a session
/// calls it, against a port of this computer that nobody listens on, so nothing leaves the
/// computer and the client has read everything it reads before it fails.
///
/// The same call without `-F none` runs the program. Without that proof the silence of the
/// other call would say nothing, and the test says that it checked nothing.
#[test]
fn match_exec_is_never_evaluated_in_a_session_with_f_none() {
    let clients = clients();
    if clients.is_empty() {
        println!(
            "NOT CHECKED: no SSH client on this computer, so whether -F none keeps `Match exec` from running was not tried"
        );
        return;
    }
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        listener.local_addr().expect("address").port()
    };
    let lab = Lab::new("config-session");
    let target = SshTarget {
        host: "127.0.0.1".to_owned(),
        port,
        ..lab.target()
    };
    let mut runtime = SshRuntime::new(target, lab.settings(), common::limits()).expect("runtime");
    let _ = runtime.check_connection(&Cancel::new());
    let mut ours = lab.calls().into_iter().next().expect("a call");
    let log = ours.iter().position(|arg| arg == "-E").expect("-E");
    ours.drain(log..log + 2);
    let none = ours.iter().position(|arg| arg == "-F").expect("-F");
    assert_eq!(ours[none + 1], "none");

    for client in clients {
        let bench = Bench::new("config-session");
        let own = bench.write(&Attempt {
            name: "Match exec",
            text: || b"Match exec \"{run}\"\n".to_vec(),
            effect: Effect::Runs,
        });
        // In the working folder too, under the word itself.
        let text = format!("Match exec \"{}\"\n", bench.run());
        let folder = bench.dir.path().join("working folder");
        std::fs::create_dir_all(&folder).expect("working folder");
        let planted = plant(&folder, "none", text.as_bytes());

        // The proof that the bench works: the same call, reading the file.
        let mut reading = ours.clone();
        reading[none + 1] = own.to_string_lossy().into_owned();
        let (_, ran) = bench.call(&client, &reading, &folder);
        // On Windows also the file of the system, which a call without `-F` reads.
        let ran_from_system = cfg!(windows) && {
            let mut without = ours.clone();
            without.drain(none..none + 2);
            bench.call(&client, &without, &folder).1
        };
        if !ran {
            println!(
                "NOT CHECKED: {} did not run the program of `Match exec` even from a file it was given, so its silence with -F none proves nothing",
                client.display()
            );
        }

        let (output, ran_with_none) = bench.call(&client, &ours, &folder);
        assert!(
            !ran_with_none,
            "{} evaluated `Match exec` although it was given -F none",
            client.display()
        );
        assert!(
            !output.status.success(),
            "{} connected to a port nobody listens on",
            client.display()
        );
        println!(
            "{}: `Match exec` ran from a named file: {ran}, from the file of the system: {ran_from_system}, with -F none: {ran_with_none}",
            client.display()
        );
        let _ = std::fs::remove_file(planted);
    }
}

/// What `ssh -G` has to print for the arguments of this crate, whatever a file says.
const IN_FORCE: &[(&str, &str)] = &[
    ("hostname", "lab.example"),
    ("port", "2222"),
    ("user", "anna"),
    ("batchmode", "yes"),
    ("stricthostkeychecking", "true"),
    ("hostkeyalias", "[lab.example]:2222"),
    ("permitlocalcommand", "no"),
    ("clearallforwardings", "yes"),
    ("forwardagent", "no"),
    ("tunnel", "false"),
    ("controlmaster", "false"),
    ("canonicalizehostname", "false"),
    ("proxyusefdpass", "no"),
];

/// Options `ssh -G` may not print at all for the arguments of this crate.
const NEVER_IN_FORCE: &[&str] = &[
    "proxycommand",
    "localcommand",
    "knownhostscommand",
    "pkcs11provider",
    "controlpath",
    "localforward",
    "remoteforward",
    "dynamicforward",
];

/// The arguments this crate passes to the client, as the test double recorded them for a
/// check of the connection, with the lab that holds the key file they name. What the test
/// double thinks of them is not asked: only the real client judges them here.
///
/// Left out is `-E <file>`: it lies in a folder that went with the session, and what the
/// client says has to come to standard error, where the tests read it.
fn arguments_of_this_crate() -> (Lab, Vec<String>) {
    let lab = Lab::new("config-real-arguments");
    let mut runtime = lab.runtime();
    let _ = runtime.check_connection(&Cancel::new());
    let mut call = lab.calls().into_iter().next().expect("a call");
    let log = call.iter().position(|arg| arg == "-E").expect("-E");
    call.drain(log..log + 2);
    (lab, call)
}

#[test]
fn the_real_client_reads_no_file_and_does_nothing_a_file_says() {
    let Ok(client) = system_ssh_client() else {
        println!("SKIPPED: no SSH client of the system; this test needs it and was not run");
        return;
    };
    let (_lab, ours) = arguments_of_this_crate();
    let mut table = Vec::new();
    let mut broken = Vec::new();
    for attempt in attempts() {
        let bench = Bench::new("config-real");
        let own = bench.write(&attempt);
        let cwd = bench.dir.path();
        // 1. The real client, given the file as a file of its own.
        let own_value = own.to_string_lossy().into_owned();
        let (output, marked) = bench.print_config(
            &client,
            &["-F".to_owned(), own_value, "lab.example".to_owned()],
            cwd,
        );
        let as_own = taken(&attempt, &output, marked);
        // 2. On Windows: the same as the file of the system, without `-F`.
        let as_system = if cfg!(windows) {
            let (output, marked) = bench.print_config(&client, &["lab.example".to_owned()], cwd);
            Some(taken(&attempt, &output, marked))
        } else {
            None
        };
        // 3. The arguments of this crate, with the same file of the system in place and
        //    `-vvv`, which names every configuration file the client opens.
        let mut args = vec!["-vvv".to_owned()];
        args.extend(ours.iter().cloned());
        let (output, marked) = bench.print_config(&client, &args, cwd);
        let said = String::from_utf8_lossy(&output.stderr).to_lowercase();
        let mut faults = Vec::new();
        if !output.status.success() {
            faults.push(format!("exit {:?}", output.status.code()));
        }
        if marked {
            faults.push("a program of the file ran".to_owned());
        }
        if let Effect::Sets(options) = attempt.effect {
            for (name, part) in options {
                if prints(&output, name, part) {
                    faults.push(format!("{name} {part} is in force"));
                }
            }
        }
        for (name, value) in IN_FORCE {
            if !prints(&output, name, value) {
                faults.push(format!("{name} is not {value}"));
            }
        }
        for name in NEVER_IN_FORCE {
            if prints(&output, name, "") {
                faults.push(format!("{name} is set"));
            }
        }
        for opened in ["reading configuration data", "ssh_config", ".ssh/config"] {
            if said.contains(opened) {
                faults.push(format!("the client said {opened:?}"));
            }
        }
        table.push(format!(
            "| {} | {:?} | {} | {} |",
            attempt.name,
            as_own,
            as_system.map_or("not tried".to_owned(), |taken| format!("{taken:?}")),
            if faults.is_empty() {
                "nothing".to_owned()
            } else {
                faults.join("; ")
            }
        ));
        if !faults.is_empty() {
            broken.push(attempt.name);
        }
        // The attempts that have to work on the real client, so that this test cannot
        // pass because the bench is broken.
        if ["Match exec", "Include", "ProxyCommand", "ProxyJump"].contains(&attempt.name) {
            assert_eq!(as_own, Taken::Acts, "{} as a file of its own", attempt.name);
            if let Some(as_system) = as_system {
                assert_eq!(
                    as_system,
                    Taken::Acts,
                    "{} as the file of the system",
                    attempt.name
                );
            }
        }
    }
    println!(
        "| Attempt | Given as a file | As the file of the system | With the arguments of this crate |"
    );
    println!("|---|---|---|---|");
    for line in &table {
        println!("{line}");
    }
    assert!(broken.is_empty(), "{broken:?}\n{}", table.join("\n"));
}

/// A file named `none` or `NUL` in the working folder of the client: `none` is a word of
/// the client, not a file, and this crate never names `NUL`. A client of a POSIX layer for
/// Windows (MSYS, Cygwin, as Git for Windows brings one) opens `NUL` as a file of that
/// name, which is why this crate does not use the null device.
#[test]
fn a_planted_file_in_the_working_folder_is_not_read() {
    let clients = clients();
    if clients.is_empty() {
        println!("SKIPPED: no SSH client of the system; this test needs it and was not run");
        return;
    }
    let (_lab, ours) = arguments_of_this_crate();
    let bench = Bench::new("config-planted");
    let folder = bench.dir.path().join("working folder");
    std::fs::create_dir_all(&folder).expect("working folder");
    // A program to run (which no option on the command line can stop), an option this
    // crate does not pin, and one it pins.
    let text = format!(
        "Match exec \"{}\"\nCanonicalDomains planted.example\nProxyCommand planted-command\n",
        bench.run()
    );
    let planted: Vec<PathBuf> = ["none", "NUL"]
        .iter()
        .map(|name| plant(&folder, name, text.as_bytes()))
        .collect();
    for client in &clients {
        let (output, marked) = bench.print_config(client, &ours, &folder);
        assert!(output.status.success(), "{client:?}: {output:?}");
        assert!(!marked, "{client:?} ran a program of a planted file");
        for name in ["canonicaldomains", "proxycommand"] {
            assert!(
                !prints(&output, name, "planted"),
                "{client:?} read a planted file: {name}"
            );
        }
        // What the null device would have done, for the record.
        let mut with_nul = ours.clone();
        let at = with_nul.iter().position(|arg| arg == "-F").expect("-F");
        with_nul[at + 1] = "NUL".to_owned();
        let (output, marked) = bench.print_config(client, &with_nul, &folder);
        println!(
            "{}: -F NUL with a planted file NUL: exit {:?}, program of the file ran: {marked}, unpinned option of the file in force: {}, pinned option of the file in force: {}",
            client.display(),
            output.status.code(),
            prints(&output, "canonicaldomains", "planted"),
            prints(&output, "proxycommand", "planted"),
        );
    }
    for path in planted {
        let _ = std::fs::remove_file(path);
    }
}
