//! A test double that pretends to be the OpenSSH client `ssh`.
//!
//! It is started by the tests of `easylabs-remote` with the same arguments the crate gives
//! to the real client, and runs the "remote" command on this computer, in a temporary
//! folder that stands for the file system of the machine (see `scenario.json`). It is not
//! part of any program of EasyLabs.
//!
//! It also checks the call: the security options have to be there, nothing may follow the
//! host but the command, and the command line has to be quoted so strictly that a real
//! shell would pass every word on unchanged. A broken rule is written to
//! `violations.txt` next to this program, and the tests look there.

mod remote;
mod scenario;
mod shell;
mod worker;

use scenario::Scenario;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

/// What every part of the double needs to know.
pub struct Ctx {
    pub home: PathBuf,
    pub scenario: Scenario,
    /// The file of `-E`: where the client writes its own messages.
    pub log: Option<PathBuf>,
}

impl Ctx {
    /// Writes a message of the client itself: to the file of `-E`, as the real client does,
    /// else to standard error. The greeting of the server and everything a program of the
    /// machine writes go through `warn`.
    pub fn client_says(&self, text: &str) {
        match &self.log {
            Some(log) => append(log, text),
            None => warn(text),
        }
    }

    pub fn violation(&self, text: &str) {
        append(&self.home.join("violations.txt"), &format!("{text}\n"));
    }

    /// Notes in `silences.txt` next to this program that the machine falls silent now, so
    /// that a test can let the time of the silence pass on the clock of its runtime.
    pub fn fall_silent(&self, what: &str) {
        append(&self.home.join("silences.txt"), &format!("{what}\n"));
    }
}

/// Writes text to standard output at once.
pub fn say(text: &str) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes()).is_ok() && out.flush().is_ok()
}

/// Writes text to standard error at once.
pub fn warn(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(text.as_bytes());
    let _ = err.flush();
}

fn append(path: &Path, text: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(text.as_bytes());
    }
}

/// What a call of `ssh` consists of.
struct Call {
    /// The values of every `-F`.
    config_files: Vec<String>,
    /// The values of every `-E`.
    logs: Vec<String>,
    options: Vec<String>,
    key: Option<String>,
    port: Option<String>,
    user: Option<String>,
    host: String,
    command: String,
    no_terminal: bool,
}

fn parse(args: &[String]) -> Result<Call, String> {
    let mut call = Call {
        config_files: Vec::new(),
        logs: Vec::new(),
        options: Vec::new(),
        key: None,
        port: None,
        user: None,
        host: String::new(),
        command: String::new(),
        no_terminal: false,
    };
    let mut index = 0;
    while index < args.len() {
        let value = || {
            args.get(index + 1)
                .cloned()
                .ok_or_else(|| format!("{} needs a value", args[index]))
        };
        match args[index].as_str() {
            "--" => {
                call.host = args.get(index + 1).cloned().ok_or("no host after --")?;
                call.command = args[index + 2..].join(" ");
                return Ok(call);
            }
            "-T" => {
                call.no_terminal = true;
                index += 1;
                continue;
            }
            "-F" => call.config_files.push(value()?),
            "-E" => call.logs.push(value()?),
            "-i" => call.key = Some(value()?),
            "-p" => call.port = Some(value()?),
            "-l" => call.user = Some(value()?),
            "-o" => call.options.push(value()?),
            // The joined form `-oName=value` is an option as well, and is checked as one.
            joined if joined.starts_with("-o") && joined.len() > 2 => {
                call.options.push(joined[2..].to_owned());
                index += 1;
                continue;
            }
            other => return Err(format!("an argument the crate should not pass: {other}")),
        }
        index += 2;
    }
    Err("no `--` before the host".to_owned())
}

fn check(ctx: &Ctx, call: &Call) {
    // No configuration file is read: `-F none`, exactly once.
    if call.config_files != ["none"] {
        ctx.violation(&format!(
            "the client was not told to read no configuration file: -F {:?}",
            call.config_files
        ));
    }
    // The messages of the client go to a file of their own, apart from what the machine says.
    if call.logs.len() != 1 {
        ctx.violation(&format!(
            "the client was not told to write its messages to one file: -E {:?}",
            call.logs
        ));
    }
    // The machine key is looked up by the name the client would form itself.
    let host = call.host.to_lowercase();
    let alias = match call.port.as_deref() {
        None | Some("22") => host,
        Some(port) => format!("[{host}]:{port}"),
    };
    let hostname = format!("HostName={}", call.host.replace('%', "%%"));
    let alias = format!("HostKeyAlias={alias}");
    let needed = [
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "VerifyHostKeyDNS=no",
        "UpdateHostKeys=no",
        "CheckHostIP=no",
        "NoHostAuthenticationForLocalhost=no",
        "PreferredAuthentications=publickey",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "LocalCommand=none",
        "KnownHostsCommand=none",
        "ProxyCommand=none",
        "ProxyJump=none",
        "PKCS11Provider=none",
        "ControlMaster=no",
        "ControlPath=none",
        "ControlPersist=no",
        "CanonicalizeHostname=no",
        hostname.as_str(),
        alias.as_str(),
    ];
    for needed in needed {
        if !call.options.iter().any(|option| option == needed) {
            ctx.violation(&format!("the option {needed} is missing"));
        }
    }
    let mut names: Vec<String> = Vec::new();
    for option in &call.options {
        let lower = option.to_lowercase();
        let name = lower.split('=').next().unwrap_or("").to_owned();
        if names.contains(&name) {
            ctx.violation(&format!("the option {name} is given twice"));
        }
        names.push(name.clone());
        // These decide which key is accepted or where the connection goes: only the one
        // value this crate pins is allowed.
        let decides = [
            "knownhostscommand",
            "hostkeyalias",
            "hostname",
            "globalknownhostsfile",
            "proxycommand",
            "proxyjump",
            "localcommand",
            "pkcs11provider",
            "nohostauthenticationforlocalhost",
            "controlmaster",
            "controlpath",
            "controlpersist",
        ];
        let pinned = needed.contains(&option.as_str()) || lower == "globalknownhostsfile=none";
        if (lower.starts_with("stricthostkeychecking=") && option != "StrictHostKeyChecking=yes")
            || lower.contains("password")
            || lower.starts_with("userknownhostsfile=/dev/null")
            || lower.starts_with("userknownhostsfile=nul")
            || lower.starts_with("userknownhostsfile=none")
            || (decides.contains(&name.as_str()) && !pinned)
        {
            ctx.violation(&format!("the option {option} weakens the checks"));
        }
    }
    if !call.no_terminal {
        ctx.violation("-T is missing");
    }
    if call.command.is_empty() {
        ctx.violation("there is no command");
    }
    let expected = &ctx.scenario;
    let same = |what: &str, wanted: &str, found: Option<&str>| {
        if !wanted.is_empty() && found != Some(wanted) {
            ctx.violation(&format!("{what}: expected {wanted:?}, got {found:?}"));
        }
    };
    same("user", &expected.user, call.user.as_deref());
    same("port", &expected.port, call.port.as_deref());
    same("key", &expected.key, call.key.as_deref());
    same("host", &expected.host, Some(&call.host));
}

/// The faults of the connection itself. `Some(exit code)` if the call ends here.
fn connection_fault(ctx: &Ctx, call: &Call) -> Option<u8> {
    let (host, user, port) = (
        &call.host,
        call.user.as_deref().unwrap_or(""),
        call.port.as_deref().unwrap_or("22"),
    );
    if ctx.scenario.noisy_key {
        let key = call.key.as_deref().unwrap_or("");
        ctx.client_says(&format!(
            "Connection closed by 10.0.0.7 port {port}\r\nWarning: Identity file {key} not accessible: No such file or directory.\r\nLoad key \"{}\": invalid format\r\nno such identity: {}: No such file or directory\r\n",
            key.replace('\\', "\\\\"),
            key.replace('\\', "/"),
        ));
        if ctx.scenario.noisy_key_upper {
            ctx.client_says(&format!(
                "Warning: Identity file {} not accessible: No such file or directory.\r\n",
                key.to_uppercase()
            ));
        }
        return Some(255);
    }
    if ctx.scenario.unreachable {
        ctx.client_says(&format!(
            "ssh: connect to host {host} port {port}: Connection refused\r\n"
        ));
        return Some(255);
    }
    match ctx.scenario.host_key.as_str() {
        "unknown" => {
            ctx.client_says(&format!(
                "No ED25519 host key is known for {host} and you have requested strict checking.\r\nHost key verification failed.\r\n"
            ));
            return Some(255);
        }
        "changed" => {
            ctx.client_says(&format!(
                "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\r\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\r\n@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\r\nHost key for {host} has changed and you have requested strict checking.\r\nHost key verification failed.\r\n"
            ));
            return Some(255);
        }
        _ => {}
    }
    if !ctx.scenario.banner.is_empty() {
        warn(&format!("{}\r\n", ctx.scenario.banner));
    }
    match ctx.scenario.auth.as_str() {
        "rejected" => {
            ctx.client_says(&format!(
                "{user}@{host}: Permission denied (publickey).\r\n"
            ));
            Some(255)
        }
        "password_only" => {
            ctx.client_says(&format!("{user}@{host}: Permission denied (password).\r\n"));
            Some(255)
        }
        _ => None,
    }
}

/// Waits at the call the scenario names until the test lets it go on (see
/// `Scenario::hold_call`). `Some(exit code)` if the call ends here as a broken connection.
fn hold(ctx: &Ctx) -> Option<u8> {
    let number = std::fs::read_to_string(ctx.home.join("invocations.jsonl"))
        .unwrap_or_default()
        .lines()
        .count() as u64;
    if ctx.scenario.hold_call == 0 || number != ctx.scenario.hold_call {
        return None;
    }
    append(&ctx.home.join("held.txt"), &format!("{number}\n"));
    // The test answers at once; the bound only keeps a forgotten double from waiting
    // for ever.
    let started = std::time::Instant::now();
    while !ctx.home.join("release.txt").exists() {
        if started.elapsed() > std::time::Duration::from_secs(120) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    if ctx.scenario.hold_then == "break" {
        ctx.client_says("client_loop: send disconnect: Connection reset\r\n");
        return Some(255);
    }
    None
}

/// The working folder and the names of the variables of the environment this process got.
fn surroundings() -> (String, Vec<String>) {
    let folder = std::env::current_dir()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    (folder, names)
}

/// A question about the client itself, not a session: `-V` (the version) or `-G` (the
/// configuration in force). It is written to `probes.jsonl`, not to `invocations.jsonl`,
/// so that it counts as no call of a session.
fn probe(ctx: &Ctx, args: &[String]) -> Option<u8> {
    let first = args.first()?.as_str();
    if first != "-V" && first != "-G" {
        return None;
    }
    let (folder, env) = surroundings();
    let record = serde_json::json!({ "args": args, "cwd": folder, "env": env });
    append(&ctx.home.join("probes.jsonl"), &format!("{record}\n"));
    if first == "-V" {
        let version = if ctx.scenario.client_version.is_empty() {
            "OpenSSH_9.9p1, test double"
        } else {
            ctx.scenario.client_version.as_str()
        };
        warn(&format!("{version}\r\n"));
        return Some(0);
    }
    if ctx.scenario.no_print_config {
        warn("unknown option -- G\r\n");
        return Some(255);
    }
    let config = args
        .windows(2)
        .find(|pair| pair[0] == "-F")
        .map(|pair| pair[1].clone());
    let host = args
        .iter()
        .position(|arg| arg == "--")
        .and_then(|at| args.get(at + 1))
        .cloned()
        .unwrap_or_default();
    let mut hostname = host;
    let read_as_file = match config.as_deref() {
        Some("none") => ctx.scenario.none_is_a_file,
        Some(_) => true,
        None => false,
    };
    if read_as_file {
        let file = std::path::Path::new(&folder).join(config.as_deref().unwrap_or(""));
        let Ok(text) = std::fs::read_to_string(&file) else {
            warn("Can't open user config file\r\n");
            return Some(255);
        };
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("HostName ") {
                hostname = value.trim().to_owned();
            }
        }
    }
    say(&format!("user anna\nhostname {hostname}\nport 22\n"));
    Some(0)
}

fn session(ctx: &Ctx, args: &[String]) -> u8 {
    if let Some(code) = probe(ctx, args) {
        return code;
    }
    let (folder, env) = surroundings();
    let record = serde_json::json!({ "args": args, "cwd": folder, "env": env });
    append(&ctx.home.join("invocations.jsonl"), &format!("{record}\n"));
    let call = match parse(args) {
        Ok(call) => call,
        Err(reason) => {
            ctx.violation(&reason);
            warn(&format!("easylabs-fake-ssh: {reason}\n"));
            return 97;
        }
    };
    check(ctx, &call);
    if let Some(code) = hold(ctx) {
        return code;
    }
    if let Some(code) = connection_fault(ctx, &call) {
        return code;
    }
    remote::run(ctx, &call.command)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let Some(home) = home else {
        warn("easylabs-fake-ssh: its own folder is unknown\n");
        return ExitCode::from(96);
    };
    // A lock that lives exactly as long as this process: a test can tell from it that
    // no call of the client is left running.
    let alive = home.join("alive");
    let _ = std::fs::create_dir_all(&alive);
    let lock = std::fs::File::create(alive.join(format!("{}.lock", std::process::id())));
    if let Ok(file) = &lock {
        let _ = file.try_lock();
    }
    let dashes = args.iter().position(|arg| arg == "--");
    let log = args[..dashes.unwrap_or(args.len())]
        .windows(2)
        .find(|pair| pair[0] == "-E")
        .map(|pair| PathBuf::from(&pair[1]));
    let ctx = Ctx {
        scenario: Scenario::load(&home),
        home,
        log,
    };
    let code = session(&ctx, &args);
    drop(lock);
    ExitCode::from(code)
}
