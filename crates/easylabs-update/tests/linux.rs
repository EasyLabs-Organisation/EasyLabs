//! An update under Linux, from the click to the new window. The files are exchanged as under
//! Windows. What differs is the package, and that a program needs a right to be started: whichever
//! version is there in the end, its programs have it.

mod power_cut;
mod support;

use easylabs_components::CancelSignal;
use easylabs_update::{Begun, Failed, InUse, Installation, Releases, System, SystemClock, Version};
use power_cut::cut_at;
use std::{collections::BTreeMap, fs, time::Duration};
use support::{FakeMachine, MemoryTransport, Release, Reply, Scratch, Window, address, source};

const SHORT: Duration = Duration::from_millis(60);

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A version with the worker for other machines, which is a program, too.
fn release(own: &str) -> Release {
    Release::of(System::LINUX, own)
        .with("assets/fonts/letters.ttf", "letters")
        .with(
            "remote/linux-x86_64/easylabs-worker",
            &format!("easylabs-worker {own}\n"),
        )
}

/// A folder with the version 0.1.0 and a file of the person.
struct Home {
    scratch: Scratch,
    installation: Installation,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::in_memory(test);
        let installation = Installation::new(scratch.folder(), System::LINUX);
        let home = Self {
            scratch,
            installation,
        };
        home.unpack();
        home
    }

    /// Puts the version 0.1.0 there, as somebody does who unpacks its package.
    fn unpack(&self) {
        fs::remove_dir_all(self.scratch.folder()).unwrap();
        for (path, content) in release("0.1.0").folder() {
            let file = self.scratch.write(&path, &content);
            let_it_start(&file, is_program(&path));
        }
        self.scratch.write("my notes.txt", b"mine");
    }

    fn begin(&self, own: &str) -> InUse {
        match self.installation.begin(&version(own), SHORT).unwrap() {
            Begun::Go {
                in_use: Ok(in_use), ..
            } => in_use,
            other => panic!("it did not begin: {other:?}"),
        }
    }

    /// All of an update to 0.2.0, from the click to the new window.
    fn update(&self, machine: &FakeMachine) -> Result<(), Box<Failed>> {
        let new = release("0.2.0");
        let package = new.package();
        let transport = MemoryTransport::new(move |request, _| {
            let asked = address(request);
            assert!(
                asked.ends_with("/EasyLabs-0.2.0-linux-x86_64.tar.gz"),
                "{asked}"
            );
            Reply::ok(package.clone())
        });
        let mut in_use = self.begin("0.1.0");
        let releases = Releases {
            source: &source(),
            transport: &transport,
            clock: &SystemClock,
            stop: &CancelSignal::new(),
        };
        let prepared = self
            .installation
            .prepare(
                &mut in_use,
                &version("0.1.0"),
                &new.statement(),
                &releases,
                machine,
                &mut |_| {},
            )
            .unwrap();
        in_use.alone(SHORT).unwrap();
        prepared.exchange(&in_use, machine, SHORT)
    }

    /// Starts the window whose file is there, and again if it says so. Returns its version.
    fn start(&self) -> String {
        for _ in 0..2 {
            let said = fs::read_to_string(self.installation.window()).unwrap();
            let own = said.trim_end().strip_prefix("easylabs-gui ").unwrap();
            let begun = self.installation.begin(&version(own), SHORT).unwrap();
            if let Begun::Go { .. } = begun {
                return own.to_owned();
            }
        }
        panic!("it wants to start again and again");
    }

    /// Every file is as in the version `own`, the one of the person stayed, nothing of the update
    /// is left, and exactly the programs can be started.
    #[track_caller]
    fn is(&self, own: &str) {
        let mut found = self.scratch.files("");
        found.remove("easylabs-update/use.lock");
        let mut wanted: BTreeMap<_, _> = release(own).folder();
        wanted.insert("my notes.txt".to_owned(), b"mine".to_vec());
        let names = |files: &BTreeMap<String, Vec<u8>>| files.keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&found), names(&wanted));
        for (path, content) in &wanted {
            assert!(&found[path] == content, "{path} is another file");
            let rights = may_start(&self.scratch.path(path));
            assert_eq!(
                rights.unwrap_or(is_program(path)),
                is_program(path),
                "{path}"
            );
        }
    }
}

fn is_program(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap();
    ["easylabs", "easylabs-gui", "easylabs-worker"].contains(&name)
}

/// Gives `file` the right to be started, or takes it.
#[cfg(unix)]
fn let_it_start(file: &std::path::Path, may: bool) {
    use std::os::unix::fs::PermissionsExt as _;
    let rights = if may { 0o755 } else { 0o644 };
    fs::set_permissions(file, fs::Permissions::from_mode(rights)).unwrap();
}

#[cfg(not(unix))]
fn let_it_start(_file: &std::path::Path, _may: bool) {}

/// Whether `file` can be started; `None` where a file needs no right for that.
#[cfg(unix)]
fn may_start(file: &std::path::Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(fs::metadata(file).unwrap().permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn may_start(_file: &std::path::Path) -> Option<bool> {
    None
}

#[test]
fn a_click_brings_the_new_version_with_programs_that_start() {
    let home = Home::new("linux-click");
    home.is("0.1.0");
    let machine = FakeMachine::new(Window::Opens);
    home.update(&machine).unwrap();
    assert_eq!(*machine.opened.lock().unwrap(), ["easylabs-gui 0.2.0"]);
    assert_eq!(home.start(), "0.2.0");
    home.is("0.2.0");
}

#[test]
fn a_window_that_does_not_open_brings_the_old_programs_back() {
    for window in [Window::Ends, Window::Hangs, Window::IsNotStarted] {
        let home = Home::new("linux-back");
        let failed = home.update(&FakeMachine::new(window)).unwrap_err();
        assert_eq!(failed.why.code(), "EL-UPDATE-072", "{window:?}");
        assert_eq!(failed.back, Ok(()), "{window:?}");
        assert_eq!(home.start(), "0.1.0", "{window:?}");
        home.is("0.1.0");
    }
}

/// A power cut before every single step of an update. The next start finds one whole version, and
/// every program of it can be started.
#[test]
fn after_a_power_cut_at_any_step_the_programs_can_be_started() {
    let home = Home::new("linux-cut");
    let mut seen = Vec::new();
    for at in 1.. {
        home.unpack();
        let machine = FakeMachine::new(Window::Opens);
        let was_cut = cut_at(at, || home.update(&machine).unwrap());
        let own = home.start();
        home.is(&own);
        seen.push(own);
        if !was_cut {
            break;
        }
    }
    // The old version up to the new window, and the new one from then on.
    assert!(seen.is_sorted(), "{seen:?}");
    assert_eq!(seen.first().unwrap(), "0.1.0");
    assert_eq!(seen.last().unwrap(), "0.2.0");
    assert!(seen.len() > 20, "{} steps", seen.len());
}
