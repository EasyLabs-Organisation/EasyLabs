//! A server on this computer that answers like the pages a release lies on, for a walk through an
//! update with two whole packages (`tools/package/try-update.sh`).
//!
//! ```text
//! local-releases <folder>
//! ```
//!
//! The folder holds the list of the releases, `releases.json`, and the files of the newest one. The
//! server says on its first line which port of 127.0.0.1 it listens on, and runs until it is ended.
//! Every address of EasyLabs comes as a path here, with its host in front:
//!
//! - `/api.releases.example/...` is the list,
//! - `/releases.example/.../<file>` sends on to where the file lies, as the page of a release does,
//! - `/files.githubusercontent.com/<file>` is the file.
//!
//! It takes nothing but the standard library, so `rustc` alone builds it
//! (`tools/package/linux-programs.sh`).

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The most bytes of the head of a request that are read.
const MAX_HEAD: u64 = 16 * 1024;

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("local-releases: the folder of the release is missing");
        return ExitCode::FAILURE;
    };
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(say_port) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("local-releases: {error}");
            return ExitCode::FAILURE;
        }
    };
    serve(&listener, &folder);
    ExitCode::SUCCESS
}

fn say_port(listener: TcpListener) -> io::Result<TcpListener> {
    let mut said = io::stdout();
    writeln!(said, "{}", listener.local_addr()?.port())?;
    said.flush()?;
    Ok(listener)
}

/// Answers every request that comes to `listener` from the files of `folder`.
pub fn serve(listener: &TcpListener, folder: &Path) {
    for stream in listener.incoming() {
        let answered = stream.and_then(|stream| answer(&stream, folder));
        match answered {
            Ok(line) => eprintln!("{line}"),
            Err(error) => eprintln!("note: {error}"),
        }
    }
}

/// What a request gets.
enum Answer {
    File(File),
    SentOn(String),
    Nothing,
}

/// Answers the one request of `stream`; returns a line about it.
fn answer(mut stream: &TcpStream, folder: &Path) -> io::Result<String> {
    let mut lines = BufReader::new(stream.take(MAX_HEAD)).lines();
    let asked = lines.next().transpose()?.unwrap_or_default();
    // The rest of the head ends with an empty line.
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let path = asked.split(' ').nth(1).unwrap_or_default();
    let (status, sent_on, file) = match find(path, folder) {
        Answer::File(file) => ("200 OK", String::new(), Some(file)),
        Answer::SentOn(to) => ("302 Found", format!("Location: {to}\r\n"), None),
        Answer::Nothing => ("404 Not Found", String::new(), None),
    };
    let length = match &file {
        Some(file) => file.metadata()?.len(),
        None => 0,
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{sent_on}Content-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    if let Some(mut file) = file {
        io::copy(&mut file, &mut stream)?;
    }
    stream.flush()?;
    Ok(format!("{status}: {path}"))
}

/// What lies at `path`, which begins with the host of its address.
fn find(path: &str, folder: &Path) -> Answer {
    let (host, rest) = path
        .trim_start_matches('/')
        .split_once('/')
        .unwrap_or_default();
    if host == "api.releases.example" {
        return opened(&folder.join("releases.json"));
    }
    // Only a file of the folder itself, whatever the path says.
    let name = rest.rsplit('/').next().unwrap_or_default();
    let is_plain = name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && !name.contains(['\\', ':']);
    let file = folder.join(name);
    if !is_plain || !file.is_file() {
        return Answer::Nothing;
    }
    match host {
        "releases.example" => Answer::SentOn(format!("https://files.githubusercontent.com/{name}")),
        "files.githubusercontent.com" => opened(&file),
        _ => Answer::Nothing,
    }
}

fn opened(file: &Path) -> Answer {
    File::open(file).map_or(Answer::Nothing, Answer::File)
}
