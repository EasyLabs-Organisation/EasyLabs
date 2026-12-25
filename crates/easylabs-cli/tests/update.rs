//! The command line and an update of EasyLabs, from the outside: the program `easylabs` in a
//! folder that a package was unpacked to, on Windows and on Linux. On a Mac it lies in a bundle;
//! what differs there is tested in `easylabs-update`, like the rules themselves.
#![cfg(any(windows, target_os = "linux"))]

use easylabs_ir::fingerprint;
use easylabs_update::{
    Begun, CURRENT_VERSION, InUse, InstallError, Installation, LIST_FILE, System, Version,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

const SHORT: Duration = Duration::from_millis(100);
const LONG: Duration = Duration::from_secs(60);

/// The system the package is for.
const SYSTEM: System = if cfg!(windows) {
    System::WINDOWS
} else {
    System::LINUX
};

/// The files of the package, without the list of them.
fn files() -> [&'static str; 4] {
    let [window, command_line, worker] = SYSTEM.programs();
    [window, worker, command_line, "README.txt"]
}

/// Gives the file of a program the right to be started, which it needs on Linux.
#[cfg(unix)]
fn let_it_start(file: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn let_it_start(_file: &Path) {}

/// A folder that a package of this version was unpacked to, with the real command line.
struct Package {
    root: PathBuf,
}

impl Package {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-cli-update-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let package = Self { root };
        fs::create_dir_all(package.folder()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_easylabs"), package.program()).unwrap();
        let [window, worker, _, text] = files();
        for (path, content) in [
            (window, "the window"),
            (worker, "the worker"),
            (text, "the old text"),
        ] {
            fs::write(package.file(path), content).unwrap();
        }
        package.list(CURRENT_VERSION);
        package
    }

    fn folder(&self) -> PathBuf {
        self.root.join("EasyLabs")
    }

    fn file(&self, path: &str) -> PathBuf {
        self.folder().join(path)
    }

    /// The file of the command line.
    fn program(&self) -> PathBuf {
        self.file(SYSTEM.command_line())
    }

    /// Writes the list of the files that are there now, as that of `version`.
    fn list(&self, version: &str) {
        let files = files().map(|path| entry(path, &fs::read(self.file(path)).unwrap()));
        let list = json!({
            "schema_version": 1, "version": version, "system": SYSTEM.name(), "files": files,
        });
        fs::write(self.file(LIST_FILE), list.to_string()).unwrap();
    }

    /// Makes the folder what a power cut leaves in the middle of an exchange of `from` for
    /// `to`: each of `old` is a file with what it was before, and what is there now came with
    /// the new version. The journal is written out here, because every later version has to
    /// read it in this form.
    fn cut_short(&self, from: &str, to: &str, old: &[(&str, &[u8])]) {
        let second = self.file("easylabs-update/old");
        fs::create_dir_all(&second).unwrap();
        for (path, content) in old {
            fs::write(second.join(path), content).unwrap();
            if SYSTEM.programs().contains(path) {
                let_it_start(&second.join(path));
            }
        }
        let journal = json!({
            "schema_version": 1,
            "from": from,
            "to": to,
            "old": old.iter().map(|(path, content)| entry(path, content)).collect::<Vec<_>>(),
            "new": old
                .iter()
                .map(|(path, _)| entry(path, &fs::read(self.file(path)).unwrap()))
                .collect::<Vec<_>>(),
            "folders": [],
        });
        fs::write(
            self.file("easylabs-update/journal.json"),
            journal.to_string(),
        )
        .unwrap();
    }

    /// The command line of the package with a settings folder of its own.
    fn command(&self) -> Command {
        let mut command = Command::new(self.program());
        command
            .env("EASYLABS_HOME", self.root.join("home"))
            .env("LANG", "en")
            .stdin(Stdio::null());
        command
    }

    /// Runs the command line of the package with `arguments`.
    fn easylabs(&self, arguments: &[&str]) -> Output {
        self.command().args(arguments).output().unwrap()
    }

    /// The place of a project of the test, as an argument.
    fn lab(&self) -> String {
        self.root.join("lab").to_str().unwrap().to_owned()
    }

    /// Gives everybody the right to write the lock file, or takes it from everybody. Without it
    /// the folder is one somebody else unpacked EasyLabs to.
    fn let_write(&self, may_write: bool) {
        let lock = self.file("easylabs-update/use.lock");
        let mut rights = fs::metadata(&lock).unwrap().permissions();
        rights.set_readonly(!may_write);
        fs::set_permissions(&lock, rights).unwrap();
    }

    /// What a program of this version holds that has begun.
    fn begin(&self) -> InUse {
        let installation = Installation::new(&self.folder(), SYSTEM);
        let version = Version::parse(CURRENT_VERSION).unwrap();
        match installation.begin(&version, SHORT).unwrap() {
            Begun::Go {
                in_use: Ok(in_use), ..
            } => in_use,
            other => panic!("it did not begin: {other:?}"),
        }
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The file `path` with `content` as a list of files names it.
fn entry(path: &str, content: &[u8]) -> Value {
    json!({ "path": path, "bytes": content.len(), "sha256": fingerprint(content) })
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[track_caller]
fn assert_made_a_project(output: &Output, lab: &str) {
    assert!(output.status.success(), "{}", stderr(output));
    assert!(stdout(output).contains("made the project"), "{output:?}");
    assert!(Path::new(lab).join("easylabs.toml").is_file());
}

/// An agent that is connected keeps an update away until it is gone, also one of a person who may
/// only read the folder of EasyLabs.
#[test]
fn a_connected_agent_keeps_an_update_away() {
    for may_write in [true, false] {
        let package = Package::new("agent");
        let lab = package.lab();
        let made = package.easylabs(&["new", "--folder", &lab, "--name", "Lab"]);
        assert_made_a_project(&made, &lab);
        let opened = package.easylabs(&["open-to-agents", "--project", &lab]);
        assert!(opened.status.success(), "{}", stderr(&opened));
        let mut in_use = package.begin();
        // Every command so far has let go of the folder.
        in_use.alone(LONG).unwrap();
        in_use.shared().unwrap();
        package.let_write(may_write);
        let mut agent = package
            .command()
            .args(["mcp", "--project", &lab])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut answer = std::io::BufReader::new(agent.stdout.take().unwrap());
        let mut input = agent.stdin.take().unwrap();
        std::io::Write::write_all(
            &mut input,
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
        )
        .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut answer, &mut line).unwrap();
        assert!(line.contains("jsonrpc"), "{line}");
        package.let_write(true);
        let alone = in_use.alone(SHORT);
        assert_eq!(alone, Err(InstallError::InUse), "may write: {may_write}");
        // The agent goes, and with it what it held.
        drop(input);
        assert!(agent.wait().unwrap().success());
        in_use.alone(LONG).unwrap();
    }
}

/// While the files are exchanged no command begins. What needs nothing but the program itself
/// answers all the same: an update asks a new version for its number in that very moment.
#[test]
fn no_command_begins_while_the_files_are_exchanged() {
    let package = Package::new("exchanging");
    let mut in_use = package.begin();
    in_use.alone(SHORT).unwrap();
    let version = package.easylabs(&["--version"]);
    assert_eq!(
        stdout(&version).trim_end(),
        format!("easylabs {CURRENT_VERSION}")
    );
    let lab = package.lab();
    let refused = package.easylabs(&["new", "--folder", &lab, "--name", "Lab"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr(&refused).contains("error EL-UPDATE-073: "),
        "{refused:?}"
    );
    assert!(!Path::new(&lab).exists());
    drop(in_use);
    let made = package.easylabs(&["new", "--folder", &lab, "--name", "Lab"]);
    assert_made_a_project(&made, &lab);
}

/// A command that finds an update cut short puts the old version back, says so, and does what
/// it was asked to do.
#[test]
fn a_command_puts_back_what_an_update_that_was_cut_short_left() {
    let package = Package::new("cut-short");
    fs::write(package.file("README.txt"), "the new text").unwrap();
    package.cut_short(
        CURRENT_VERSION,
        "99.0.0",
        &[("README.txt", b"the old text")],
    );
    let lab = package.lab();
    let made = package.easylabs(&["new", "--folder", &lab, "--name", "Lab"]);
    assert_made_a_project(&made, &lab);
    let said = stderr(&made);
    assert!(said.contains("EL-UPDATE-080: "), "{said}");
    assert_eq!(
        fs::read(package.file("README.txt")).unwrap(),
        b"the old text"
    );
    let left: Vec<_> = fs::read_dir(package.file("easylabs-update"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["use.lock"]);
    // The next one has nothing to say.
    let again = package.easylabs(&["runs", "--project", &lab]);
    assert!(again.status.success(), "{}", stderr(&again));
    assert!(!stderr(&again).contains("EL-UPDATE"), "{again:?}");
}

/// The program that puts the old version back can be the new one itself: it replaces its own
/// file while it runs, starts what is there then, and passes on what that one says and how it
/// ends.
#[test]
fn a_command_of_the_new_version_goes_on_as_the_old_one() {
    for (project, code) in [(true, 0), (false, 1)] {
        let package = Package::new("again");
        // The same program with one byte more is another file, and runs like the first.
        let mut old_program = fs::read(package.program()).unwrap();
        old_program.push(0);
        let new_program = fs::read(package.program()).unwrap();
        fs::write(package.program(), &old_program).unwrap();
        package.list("0.0.9");
        let old_list = fs::read(package.file(LIST_FILE)).unwrap();
        fs::write(package.program(), &new_program).unwrap();
        package.list(CURRENT_VERSION);
        package.cut_short(
            "0.0.9",
            CURRENT_VERSION,
            &[
                (SYSTEM.command_line(), old_program.as_slice()),
                (LIST_FILE, old_list.as_slice()),
            ],
        );
        let lab = package.lab();
        let command = if project {
            vec!["new", "--folder", &lab, "--name", "Lab"]
        } else {
            vec!["runs", "--project", &lab]
        };
        let output = package.easylabs(&command);
        let said = stderr(&output);
        assert_eq!(output.status.code(), Some(code), "{said}");
        assert_eq!(said.matches("EL-UPDATE-080: ").count(), 1, "{said}");
        assert!(
            fs::read(package.program()).unwrap() == old_program,
            "the old program is not back"
        );
        assert_eq!(fs::read(package.file(LIST_FILE)).unwrap(), old_list);
        if project {
            assert_made_a_project(&output, &lab);
        } else {
            assert!(said.contains("error EL-"), "{said}");
        }
    }
}

/// A program that no package brought runs as ever and leaves nothing in its folder.
#[test]
fn a_command_somebody_built_leaves_nothing_beside_the_program() {
    let package = Package::new("built");
    fs::remove_file(package.file(LIST_FILE)).unwrap();
    let lab = package.lab();
    let made = package.easylabs(&["new", "--folder", &lab, "--name", "Lab"]);
    assert_made_a_project(&made, &lab);
    assert!(!package.file("easylabs-update").exists());
}
