//! A path written in a file of a project is text. Listing the runs of a project, reading
//! one or naming the folders in one of its messages never opens such a path: not a file,
//! not a pipe, not a share on another machine.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::Core;
use std::fs;

/// A failure message that names `path`, as the last event of a log written by hand.
fn log_naming(path: &str) -> String {
    let started = serde_json::json!({
        "event": "started",
        "schema_version": 1,
        "run_id": "run-x",
        "step": 0,
        "device": "cpu",
    });
    let failed = serde_json::json!({
        "event": "failed",
        "step": 0,
        "code": "EL-CORE-013",
        "message": format!("could not read \"{path}\""),
    });
    format!("{started}\n{failed}\n")
}

/// A pipe server of this machine, started as a separate program: it counts the clients
/// that connect to it until one sends `end`, and then reports the count of the others.
#[cfg(windows)]
struct PipeServer {
    child: std::process::Child,
    output: std::io::BufReader<std::process::ChildStdout>,
    name: String,
}

#[cfg(windows)]
impl PipeServer {
    /// Two ways to write the path of the pipe `name`.
    fn paths(_scratch: &Scratch, name: &str) -> [String; 2] {
        [
            format!(r"\\.\pipe\{name}"),
            format!(r"\\.\pipe\{name}\..\{name}"),
        ]
    }

    fn start(_scratch: &Scratch, name: &str) -> Self {
        use std::io::BufRead;
        let script = format!(
            r#"$ErrorActionPreference = 'Stop'
$foreign = 0
while ($true) {{
  $server = New-Object System.IO.Pipes.NamedPipeServerStream('{name}', [System.IO.Pipes.PipeDirection]::InOut, 1)
  [Console]::Out.WriteLine('ready'); [Console]::Out.Flush()
  $server.WaitForConnection()
  $reader = New-Object System.IO.StreamReader($server)
  $line = $null
  try {{ $line = $reader.ReadLine() }} catch {{ }}
  $server.Dispose()
  if ($line -eq 'end') {{ break }}
  $foreign += 1
}}
[Console]::Out.WriteLine("foreign=$foreign"); [Console]::Out.Flush()"#
        );
        let mut child = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("Windows PowerShell starts");
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "ready", "the pipe server did not start");
        Self {
            child,
            output,
            name: name.to_owned(),
        }
    }

    /// Ends the server and returns how many clients other than this test connected.
    fn foreign_clients(mut self) -> String {
        use std::io::{BufRead, Write};
        // After a foreign client the server makes a new end of the pipe; until then the
        // pipe is busy or gone for a moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut own = loop {
            match fs::OpenOptions::new()
                .write(true)
                .open(format!(r"\\.\pipe\{}", self.name))
            {
                Ok(own) => break own,
                Err(error) if std::time::Instant::now() > deadline => {
                    panic!("the test cannot connect to its own pipe: {error}")
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        };
        own.write_all(b"end\n").unwrap();
        drop(own);
        let mut reported = String::new();
        loop {
            reported.clear();
            if self.output.read_line(&mut reported).unwrap() == 0 {
                break;
            }
            if reported.starts_with("foreign=") {
                break;
            }
        }
        let _ = self.child.wait();
        reported.trim().to_owned()
    }
}

/// The same on Unix: a pipe in a folder of the test. A thread waits to write into it, and
/// the system lets it go on only once someone opens the pipe to read.
#[cfg(unix)]
struct PipeServer {
    path: std::path::PathBuf,
    opened: std::sync::mpsc::Receiver<()>,
    writer: std::thread::JoinHandle<()>,
}

#[cfg(unix)]
impl PipeServer {
    /// Two ways to write the path of the pipe `name`.
    fn paths(scratch: &Scratch, name: &str) -> [String; 2] {
        let folder = scratch.path("pipes");
        let folder = folder.display();
        [
            format!("{folder}/{name}"),
            format!("{folder}/../pipes/{name}"),
        ]
    }

    fn start(scratch: &Scratch, name: &str) -> Self {
        fs::create_dir_all(scratch.path("pipes")).unwrap();
        let path = scratch.path("pipes").join(name);
        let _ = fs::remove_file(&path);
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo starts");
        assert!(made.success(), "mkfifo made no pipe");
        let (tell, opened) = std::sync::mpsc::channel();
        let writer = std::thread::spawn({
            let path = path.clone();
            move || {
                let _pipe = fs::OpenOptions::new().write(true).open(path).unwrap();
                let _ = tell.send(());
            }
        });
        Self {
            path,
            opened,
            writer,
        }
    }

    /// Ends the wait of the thread and says whether someone other than this test opened the
    /// pipe before.
    fn foreign_clients(self) -> String {
        let moment = std::time::Duration::from_millis(200);
        let foreign = self.opened.recv_timeout(moment).is_ok();
        if !foreign {
            drop(fs::File::open(&self.path).unwrap());
        }
        self.writer.join().unwrap();
        format!("foreign={}", usize::from(foreign))
    }
}

/// A log of a project names a local pipe, with a short name mark in it; listing the runs,
/// reading the run and its events must not connect to it.
#[test]
fn listing_the_runs_of_a_project_opens_no_path_its_files_name() {
    let scratch = Scratch::new("foreign-pipe");
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let project = core
        .create_project(&scratch.path("lab"), "", "tiny-bytes")
        .unwrap();
    let name = format!("easylabs~probe-{}", std::process::id());
    let run = scratch.path("lab").join("runs").join("run-x");
    fs::create_dir_all(&run).unwrap();
    for path in PipeServer::paths(&scratch, &name) {
        fs::write(run.join("events.jsonl"), log_naming(&path)).unwrap();
        let server = PipeServer::start(&scratch, &name);
        let runs = core.runs(&project).unwrap();
        assert_eq!(runs.len(), 1);
        let _ = core.run_detail(&project, "run-x");
        let _ = core.run_events(&project, "run-x", &mut |_| {});
        assert_eq!(server.foreign_clients(), "foreign=0", "{path}");
    }
}

/// The run name a manifest states is shown in the message that it names another run; a
/// path in it is never opened either.
#[test]
fn a_path_in_a_manifest_is_never_opened() {
    let scratch = Scratch::new("foreign-record");
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let project = core
        .create_project(&scratch.path("lab"), "", "tiny-bytes")
        .unwrap();
    let name = format!("easylabs~record-{}", std::process::id());
    let run = scratch.path("lab").join("runs").join("run-y");
    fs::create_dir_all(&run).unwrap();
    let [pipe, _] = PipeServer::paths(&scratch, &name);
    let manifest = easylabs_ir::RunManifest {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        run_id: pipe,
        created_utc: "2026-12-21T00:00:00Z".to_owned(),
        recipe_sha256: "0".repeat(64),
        graph_sha256: "0".repeat(64),
        dataset_sha256: "0".repeat(64),
        blocks: Vec::new(),
        engine: easylabs_ir::EngineInfo {
            name: "fake".to_owned(),
            version: "1".to_owned(),
        },
        device: "cpu".to_owned(),
        profile: easylabs_ir::SafetyProfile::Learning,
        free_profile_confirmed: false,
        limits: easylabs_ir::SafetyProfile::Learning.limits(&common::hardware()),
        start: None,
        files: Vec::new(),
    };
    use easylabs_ir::JsonFile;
    fs::write(run.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    let server = PipeServer::start(&scratch, &name);
    let _ = core.runs(&project);
    let _ = core.run_detail(&project, "run-y");
    assert_eq!(server.foreign_clients(), "foreign=0");
}
