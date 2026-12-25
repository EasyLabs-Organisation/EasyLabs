//! The programs of the simulated machine.
//!
//! The fixed scripts of the crate (`sh -c ': easylabs-<tag>; ...'`) are recognised by their
//! tag and carried out here; their text is never run. A real shell would run it, so only a
//! real machine shows whether a script is right. The script of a measurement is at least read:
//! what it does not ask for is not answered.

use crate::{Ctx, append, say, shell, warn, worker};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

/// How long a simulated command may run at most, so that nothing is left behind when a
/// test goes wrong.
const LIFETIME: Duration = Duration::from_secs(120);

/// How `/proc/meminfo` of the machine begins.
const MEMORY: &str = "MemTotal:       16384000 kB\n\
                      MemFree:         1000000 kB\n\
                      MemAvailable:    8192000 kB\n";

pub fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn run(ctx: &Ctx, command: &str) -> u8 {
    let words = match shell::split(command) {
        Ok(words) => words,
        Err(reason) => {
            ctx.violation(&format!("{reason} in: {command}"));
            warn(&format!("easylabs-fake-ssh: refused: {reason}\n"));
            return 98;
        }
    };
    let Some((program, args)) = words.split_first() else {
        return 98;
    };
    if !ctx.scenario.shell_says.is_empty() {
        say(&ctx.scenario.shell_says);
    }
    match program.as_str() {
        "sh" => script(ctx, args),
        "uname" => uname(ctx),
        "mkdir" => mkdir(ctx, args),
        "mv" => mv(ctx, args),
        "rm" => rm(ctx, args),
        "tail" => tail(ctx, args),
        "nvidia-smi" => smi(ctx, "61"),
        "sha256sum" if ctx.scenario.no_sha256sum => {
            warn("sh: 1: sha256sum: not found\n");
            127
        }
        "sha256sum" => sha256sum(ctx, args.last().map_or("", String::as_str), true),
        "chmod" => chmod(ctx, args),
        "show-args" => show_args(args),
        "count" => count(args),
        "exit" => args.first().and_then(|code| code.parse().ok()).unwrap_or(1),
        "hang" => hang(ctx),
        "partial" => {
            say("no line break at the end");
            0
        }
        "cut-after" => cut_after(ctx, args),
        path if path.starts_with('/') => worker::run(ctx, path, args),
        other => {
            warn(&format!("sh: 1: {other}: not found\n"));
            127
        }
    }
}

fn script(ctx: &Ctx, args: &[String]) -> u8 {
    let [dash_c, text, name, rest @ ..] = args else {
        ctx.violation("sh without -c script sh");
        return 98;
    };
    if dash_c != "-c" || name != "sh" {
        ctx.violation("sh without -c script sh");
        return 98;
    }
    let tag = text
        .strip_prefix(": easylabs-")
        .and_then(|rest| rest.split(';').next())
        .unwrap_or("");
    let first = rest.first().map_or("", String::as_str);
    if !tag.is_empty() && tag == ctx.scenario.stderr_flood {
        return flood_stderr();
    }
    if !tag.is_empty() && tag == ctx.scenario.trickle {
        return trickle_stderr(ctx);
    }
    match tag {
        "probe" => probe(ctx, first),
        "size" => size(ctx, first),
        "put" => put(ctx, first),
        "hash" => sha256sum(ctx, first, false),
        // The script does not end as `ssh` does when it fails itself.
        "cards" => match smi(ctx, "61") {
            255 => 254,
            code => code,
        },
        "sample" => sample(ctx, text, first),
        other => {
            ctx.violation(&format!("an unknown script tag {other:?}"));
            98
        }
    }
}

/// Writes to standard error until nobody reads any more or the lifetime is over.
fn flood_stderr() -> u8 {
    let started = Instant::now();
    let line = b"a message on standard error that never ends\n";
    let mut err = std::io::stderr().lock();
    while started.elapsed() < LIFETIME {
        if err.write_all(line).is_err() || err.flush().is_err() {
            return 1;
        }
    }
    1
}

/// Writes one byte to standard error every 50 milliseconds, and nothing else, until nobody
/// reads any more or the lifetime is over. Each byte written is noted in `trickles.txt` next
/// to this program.
fn trickle_stderr(ctx: &Ctx) -> u8 {
    let started = Instant::now();
    while started.elapsed() < LIFETIME {
        let mut err = std::io::stderr().lock();
        if err.write_all(b".").is_err() || err.flush().is_err() {
            return 1;
        }
        drop(err);
        append(&ctx.home.join("trickles.txt"), ".");
        std::thread::sleep(Duration::from_millis(50));
    }
    1
}

fn uname(ctx: &Ctx) -> u8 {
    if ctx.scenario.system == "mingw" {
        say("MINGW64_NT-10.0-19045 x86_64\n");
        return 0;
    }
    if ctx.scenario.system == "banner" {
        say("Welcome to the lab machine. Be nice.\n");
    }
    if ctx.scenario.system == "powershell" {
        // PowerShell refuses two strings in a row and runs nothing.
        warn(
            "ParserError:\r\nLine |\r\n   1 |  'uname' '-sm'\r\n     |          ~~~~~\r\n     | Unexpected token ''-sm'' in expression or statement.\r\n",
        );
        return 1;
    }
    if ctx.scenario.system == "windows" {
        warn(
            "'uname' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n",
        );
        return 1;
    }
    if ctx.scenario.system == "mac" {
        say("Darwin arm64\n");
        return 0;
    }
    say("Linux x86_64\n");
    0
}

fn probe(ctx: &Ctx, folder: &str) -> u8 {
    if ctx.scenario.readonly_work {
        warn(&format!(
            "mkdir: cannot create directory '{folder}': Permission denied\n"
        ));
        return 1;
    }
    match ctx.scenario.map(folder) {
        Some(path) if std::fs::create_dir_all(&path).is_ok() => 0,
        _ => 1,
    }
}

fn size(ctx: &Ctx, file: &str) -> u8 {
    match ctx
        .scenario
        .map(file)
        .and_then(|path| std::fs::metadata(path).ok())
    {
        // As `wc -c -- <file>` prints it: the size, then the name.
        Some(meta) if meta.is_file() => say(&format!("{} {file}\n", meta.len())),
        _ => say("missing\n"),
    };
    0
}

fn put(ctx: &Ctx, file: &str) -> u8 {
    let Some(path) = ctx.scenario.map(file) else {
        return 97;
    };
    let Ok(mut target) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        warn(&format!(
            "sh: cannot create {file}: No such file or directory\n"
        ));
        return 2;
    };
    let cut = ctx.scenario.take(&ctx.home, "put_cut");
    let short = ctx.scenario.take(&ctx.home, "put_short");
    let limit = match ctx.scenario.put_cut_bytes {
        0 => 5000,
        bytes => bytes,
    };
    let mut input = std::io::stdin().lock();
    let mut buffer = vec![0u8; 8192];
    let mut kept: Vec<u8> = Vec::new();
    let mut written = 0u64;
    loop {
        let count = match input.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => count,
        };
        if short {
            kept.extend_from_slice(&buffer[..count]);
            continue;
        }
        let room = if cut {
            usize::try_from(limit - written).unwrap_or(0).min(count)
        } else {
            count
        };
        if target.write_all(&buffer[..room]).is_err() {
            return 1;
        }
        written += room as u64;
        if cut && written >= limit {
            let _ = target.flush();
            ctx.client_says("client_loop: send disconnect: Connection reset\r\n");
            return 255;
        }
    }
    if short {
        kept.truncate(kept.len().saturating_sub(7));
        let _ = target.write_all(&kept);
    }
    0
}

fn sha256sum(ctx: &Ctx, file: &str, plain: bool) -> u8 {
    let bytes = ctx
        .scenario
        .map(file)
        .and_then(|path| std::fs::read(path).ok());
    let Some(bytes) = bytes else {
        warn(&format!("sha256sum: {file}: No such file or directory\n"));
        return 1;
    };
    let mut digest = hex(&bytes);
    if !plain {
        // The script names the tool first (`command -v sha256sum`).
        say("/usr/bin/sha256sum\n");
    }
    if !plain && ctx.scenario.take(&ctx.home, "sha_wrong") {
        digest.replace_range(..1, if digest.starts_with('0') { "1" } else { "0" });
    }
    say(&format!("{digest}  {file}\n"));
    0
}

fn mkdir(ctx: &Ctx, args: &[String]) -> u8 {
    // `-m 700` makes the folder of a run for the account alone.
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (["-p", "--", folder] | ["-p", "-m", "700", "--", folder]) = words[..] else {
        ctx.violation("mkdir with other arguments than -p [-m 700] -- <folder>");
        return 98;
    };
    match ctx.scenario.map(folder) {
        Some(path) if std::fs::create_dir_all(&path).is_ok() => 0,
        _ => 1,
    }
}

fn mv(ctx: &Ctx, args: &[String]) -> u8 {
    let [flag, dashes, from, to] = args else {
        ctx.violation("mv with other arguments than -f -- <from> <to>");
        return 98;
    };
    if flag != "-f" || dashes != "--" {
        ctx.violation("mv with other arguments than -f -- <from> <to>");
        return 98;
    }
    let (Some(from), Some(to)) = (ctx.scenario.map(from), ctx.scenario.map(to)) else {
        return 1;
    };
    let _ = std::fs::remove_file(&to);
    match std::fs::rename(from, to) {
        Ok(()) => 0,
        Err(error) => {
            warn(&format!("mv: {error}\n"));
            1
        }
    }
}

fn rm(ctx: &Ctx, args: &[String]) -> u8 {
    let [flag, dashes, target] = args else {
        ctx.violation("rm with other arguments than -f|-rf -- <path>");
        return 98;
    };
    if !matches!(flag.as_str(), "-f" | "-rf") || dashes != "--" {
        ctx.violation("rm with other arguments than -f|-rf -- <path>");
        return 98;
    }
    let Some(path) = ctx.scenario.map(target) else {
        return 1;
    };
    if ctx.scenario.keep_part && target.ends_with(".part") {
        return 0;
    }
    if flag == "-rf" {
        let _ = std::fs::remove_dir_all(&path);
    }
    let _ = std::fs::remove_file(&path);
    0
}

fn tail(ctx: &Ctx, args: &[String]) -> u8 {
    let [dash_c, from, file] = args else {
        ctx.violation("tail with other arguments than -c +<n> <file>");
        return 98;
    };
    let start = from
        .strip_prefix('+')
        .and_then(|number| number.parse::<usize>().ok())
        .filter(|number| *number >= 1);
    let (true, Some(start)) = (dash_c == "-c", start) else {
        ctx.violation("tail with other arguments than -c +<n> <file>");
        return 98;
    };
    let bytes = ctx
        .scenario
        .map(file)
        .and_then(|path| std::fs::read(path).ok());
    let Some(mut bytes) = bytes else {
        warn(&format!(
            "tail: cannot open '{file}' for reading: No such file or directory\n"
        ));
        return 1;
    };
    if ctx.scenario.corrupt_get
        && let Some(first) = bytes.first_mut()
    {
        *first ^= 0xff;
    }
    let data = &bytes[(start - 1).min(bytes.len())..];
    let cut = ctx.scenario.take(&ctx.home, "get_cut");
    let short = ctx.scenario.take(&ctx.home, "get_short");
    let end = if cut || short {
        data.len() / 2
    } else {
        data.len()
    };
    for piece in data[..end].chunks(4096) {
        let mut out = std::io::stdout().lock();
        if out.write_all(piece).is_err() || out.flush().is_err() {
            return 1;
        }
        drop(out);
        if ctx.scenario.slow_get_ms > 0 {
            std::thread::sleep(Duration::from_millis(ctx.scenario.slow_get_ms));
        }
    }
    if cut {
        ctx.client_says("client_loop: send disconnect: Connection reset\r\n");
        return 255;
    }
    0
}

/// The program of the driver, which gives the temperature of the card as `temperature`.
fn smi(ctx: &Ctx, temperature: &str) -> u8 {
    let scenario = &ctx.scenario;
    if scenario.smi_hangs {
        return hang(ctx);
    }
    if scenario.gpu_broken {
        say("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.\n");
        return 9;
    }
    if !scenario.smi_says.is_empty() {
        say(&scenario.smi_says);
        return scenario.smi_code;
    }
    if scenario.gpu.is_empty() {
        warn("sh: 1: nvidia-smi: not found\n");
        return 127;
    }
    say(&format!(
        "0, {}, 3000, 15360, 88, {temperature}\n",
        scenario.gpu
    ));
    0
}

/// Carries out the statements of the script `text` one after the other. `asked` is what it is
/// called with: `cards` if it is to ask the driver, too.
fn sample(ctx: &Ctx, text: &str, asked: &str) -> u8 {
    for statement in text.split(';') {
        let words: Vec<&str> = statement.split_whitespace().collect();
        match words[..] {
            ["cat", file] => cat(ctx, file),
            ["echo", word] => {
                say(&format!("{word}\n"));
            }
            ["nvidia-smi", ..] => {
                smi(ctx, "[N/A]");
            }
            ["then", "nvidia-smi", ..] if asked == "cards" => {
                smi(ctx, "[N/A]");
            }
            _ => {}
        }
    }
    0
}

/// The files of the system that a measurement reads.
fn cat(ctx: &Ctx, file: &str) {
    let text = match file {
        "/proc/meminfo" => MEMORY,
        "/sys/fs/cgroup/memory.max" if !ctx.scenario.older_container => "2147483648\n",
        "/sys/fs/cgroup/memory/memory.limit_in_bytes" if ctx.scenario.older_container => {
            "3221225472\n"
        }
        _ => return warn(&format!("cat: {file}: No such file or directory\n")),
    };
    say(text);
}

fn chmod(ctx: &Ctx, args: &[String]) -> u8 {
    let [mode, file] = args else {
        return 1;
    };
    let path = ctx.scenario.map(file);
    match path {
        Some(path) if mode == "700" && path.is_dir() => 0,
        Some(path) if mode == "755" && path.is_file() => {
            let mut marker = path.into_os_string();
            marker.push(".exec");
            if std::fs::write(marker, b"").is_ok() {
                0
            } else {
                1
            }
        }
        _ => {
            warn(&format!(
                "chmod: cannot access '{file}': No such file or directory\n"
            ));
            1
        }
    }
}

/// One line per argument: its position and its bytes as hex, so that a test can compare
/// every byte that arrived.
fn show_args(args: &[String]) -> u8 {
    for (index, argument) in args.iter().enumerate() {
        if !say(&format!("arg{index}={}\n", hex_bytes(argument.as_bytes()))) {
            return 1;
        }
    }
    0
}

pub fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn count(args: &[String]) -> u8 {
    let lines: usize = args.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    for line in 1..=lines {
        let alive = if line % 4 == 0 {
            std::io::stderr()
                .lock()
                .write_all(format!("note {line}\n").as_bytes())
                .is_ok()
        } else {
            say(&format!("line {line}\n"))
        };
        if !alive {
            return 1;
        }
    }
    0
}

fn hang(ctx: &Ctx) -> u8 {
    ctx.fall_silent("hang");
    let started = Instant::now();
    while started.elapsed() < LIFETIME {
        std::thread::sleep(Duration::from_millis(50));
    }
    0
}

/// Prints some lines and then breaks the connection in the middle of the next one.
fn cut_after(ctx: &Ctx, args: &[String]) -> u8 {
    let lines: usize = args.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    for line in 1..=lines {
        say(&format!("line {line}\n"));
    }
    say("half a li");
    ctx.client_says("client_loop: send disconnect: Connection reset\r\n");
    255
}
