//! Getting a new version ready beside the old one: whatever stands against it is found before
//! anything is exchanged, and nothing of it stays.

mod support;

use easylabs_components::CancelSignal;
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_update::{
    Begun, InUse, InstallError, Installation, LIST_FILE, Machine, Opened, Prepared, Progress,
    Releases, System, SystemClock, UpdateError, Version,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Error, ErrorKind},
    path::Path,
    time::Duration,
};
use support::{FakeMachine, MemoryTransport, Release, Reply, Scratch, Window, names_below, source};

const SHORT: Duration = Duration::from_millis(60);

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A folder with the version 0.1.0 and a program of it that has begun. What that one holds goes
/// first, because Windows removes no file that is held.
struct Home {
    in_use: InUse,
    installation: Installation,
    scratch: Scratch,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::new(test);
        for (path, content) in Release::new("0.1.0").folder() {
            scratch.write(&path, &content);
        }
        let installation = Installation::new(scratch.folder(), System::WINDOWS);
        let begun = installation.begin(&version("0.1.0"), SHORT).unwrap();
        let Begun::Go { in_use, .. } = begun else {
            panic!("{begun:?}");
        };
        Self {
            in_use: in_use.unwrap(),
            installation,
            scratch,
        }
    }

    /// Gets 0.2.0 ready with `transport` on `machine`.
    fn prepare(
        &mut self,
        transport: &MemoryTransport,
        machine: &dyn Machine,
        stop: &CancelSignal,
        told: &mut dyn FnMut(Progress),
    ) -> Result<Prepared, InstallError> {
        let releases = Releases {
            source: &source(),
            transport,
            clock: &SystemClock,
            stop,
        };
        self.installation.prepare(
            &mut self.in_use,
            &version("0.1.0"),
            &Release::new("0.2.0").statement(),
            &releases,
            machine,
            told,
        )
    }

    /// The error of getting 0.2.0 ready, which leaves the folder as it was. `asks` says how
    /// many requests go out before.
    #[track_caller]
    fn refused(&mut self, machine: &dyn Machine, asks: usize) -> InstallError {
        let before = self.scratch.files("");
        let transport = MemoryTransport::always(Release::new("0.2.0").package());
        let error = self
            .prepare(&transport, machine, &CancelSignal::new(), &mut |_| {})
            .unwrap_err();
        assert_same(&self.scratch.files(""), &before);
        assert_eq!(transport.requests().len(), asks, "{error}");
        error
    }
}

#[track_caller]
fn assert_same(found: &BTreeMap<String, Vec<u8>>, wanted: &BTreeMap<String, Vec<u8>>) {
    let differ: Vec<&String> = found
        .keys()
        .chain(wanted.keys())
        .filter(|path| found.get(*path) != wanted.get(*path))
        .collect();
    assert!(differ.is_empty(), "these differ: {differ:?}");
}

#[test]
fn a_new_version_is_ready_beside_the_old_one() {
    let mut home = Home::new("ready");
    let before = home.scratch.files("");
    let transport = MemoryTransport::always(Release::new("0.2.0").package());
    let mut told = Vec::new();
    let machine = FakeMachine::new(Window::Opens);
    let prepared = home
        .prepare(
            &transport,
            &machine,
            &CancelSignal::new(),
            &mut |progress| {
                told.push(progress);
            },
        )
        .unwrap();
    assert_eq!(prepared.version(), &version("0.2.0"));
    assert_eq!(
        home.scratch.files("easylabs-update/new"),
        Release::new("0.2.0").folder()
    );
    let mut now = home.scratch.files("");
    now.retain(|path, _| !path.starts_with("easylabs-update/new/"));
    assert_same(&now, &before);
    // It tells what it does, in this order and each to its end.
    let order: Vec<u8> = told
        .iter()
        .map(|progress| match progress {
            Progress::Looking => 0,
            Progress::Loading { .. } => 1,
            Progress::Unpacking { .. } => 2,
            Progress::Trying => 3,
        })
        .collect();
    assert!(order.is_sorted(), "{told:?}");
    assert_eq!(told.first(), Some(&Progress::Looking));
    assert_eq!(told.last(), Some(&Progress::Trying));
    for whole in [1, 2] {
        let end = order.iter().rposition(|step| *step == whole).unwrap();
        let (Progress::Loading { done, total } | Progress::Unpacking { done, total }) = told[end]
        else {
            panic!("{:?}", told[end]);
        };
        assert_eq!(done, total);
    }
    // While it was made nobody was kept from starting, and nobody is now.
    assert!(!home.in_use.is_alone());
    // A second click begins anew.
    home.prepare(&transport, &machine, &CancelSignal::new(), &mut |_| {})
        .unwrap();
}

#[test]
fn a_version_that_came_from_no_package_for_this_system_is_not_replaced() {
    let machine = FakeMachine::new(Window::Opens);
    let mut home = Home::new("no-list");
    let list = home.scratch.path(LIST_FILE);
    let text = fs::read_to_string(&list).unwrap();
    fs::remove_file(&list).unwrap();
    assert_eq!(home.refused(&machine, 0), InstallError::SelfBuilt);
    fs::write(&list, text.replace("windows-x86_64", "plan9-mips")).unwrap();
    assert_eq!(home.refused(&machine, 0), InstallError::SelfBuilt);
    // A folder whose list is about another version holds a mixture already.
    fs::write(&list, text.replace("0.1.0", "0.1.1")).unwrap();
    assert_eq!(
        home.refused(&machine, 0),
        InstallError::Mixed {
            version: version("0.1.1")
        }
    );
    fs::write(&list, "something else").unwrap();
    let error = home.refused(&machine, 0);
    assert!(matches!(error, InstallError::Damaged { .. }), "{error}");
}

#[test]
fn a_disk_without_enough_space_is_told_before_anything_is_loaded() {
    let mut home = Home::new("space");
    let mut machine = FakeMachine::new(Window::Opens);
    machine.free = 3 << 20;
    let error = home.refused(&machine, 0);
    let InstallError::NoSpace {
        needed_mib,
        free_mib,
    } = error
    else {
        panic!("{error}");
    };
    assert_eq!(free_mib, 3);
    assert!(needed_mib > free_mib, "{needed_mib}");
}

#[test]
fn a_drive_that_gives_a_file_one_name_only_is_told_before_anything_is_loaded() {
    let mut home = Home::new("one-name");
    let machine = FakeMachine::new(Window::Opens);
    let error = on_this_thread(FileSystem::without_hard_links(), || {
        home.refused(&machine, 0)
    });
    assert!(matches!(error, InstallError::DriveCannot { .. }), "{error}");
    // The same for a drive that does not let a file be replaced in one step.
    let no_rename = FileSystem {
        rename: Box::new(|from, to| {
            if to.ends_with("easylabs-update-trial.tmp") {
                Err(Error::from(ErrorKind::Unsupported))
            } else {
                fs::rename(from, to)
            }
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(no_rename, || home.refused(&machine, 0));
    assert!(matches!(error, InstallError::DriveCannot { .. }), "{error}");
}

/// The person may write to the folder of the update, and not to that of the program.
#[test]
fn a_folder_that_takes_no_file_is_told_before_anything_is_loaded() {
    let mut home = Home::new("no-rights");
    let machine = FakeMachine::new(Window::Opens);
    let no_rights = FileSystem {
        link: Box::new(|_, _| Err(Error::from(ErrorKind::PermissionDenied))),
        ..FileSystem::default()
    };
    let error = on_this_thread(no_rights, || home.refused(&machine, 0));
    assert!(matches!(error, InstallError::NotWritable { .. }), "{error}");
}

/// A file that is marked as read-only cannot be exchanged on Windows, whatever the person may do
/// in the folder. The mark belongs to the file and so to every name of it: also the second name on
/// which an exchange is tried out would stay for good.
#[cfg(windows)]
#[test]
fn a_file_marked_as_read_only_is_named_before_anything_is_loaded() {
    for marked in ["easylabs-gui.exe", "easylabs-worker.exe", "README.txt"] {
        let mut home = Home::new("marked");
        let file = home.scratch.path(marked);
        let mark = |read_only| {
            let mut rights = fs::metadata(&file).unwrap().permissions();
            rights.set_readonly(read_only);
            fs::set_permissions(&file, rights).unwrap();
        };
        mark(true);
        let error = home.refused(&FakeMachine::new(Window::Opens), 0);
        mark(false);
        let InstallError::Held { path, detail } = &error else {
            panic!("{marked}: {error}");
        };
        assert_eq!(path, marked);
        assert!(detail.contains("read-only"), "{detail}");
    }
}

#[test]
fn another_program_of_easylabs_that_runs_is_told_before_anything_is_loaded() {
    let mut home = Home::new("in-use");
    let machine = FakeMachine::new(Window::Opens);
    let other = home.installation.begin(&version("0.1.0"), SHORT).unwrap();
    assert_eq!(home.refused(&machine, 0), InstallError::InUse);
    drop(other);
    let transport = MemoryTransport::always(Release::new("0.2.0").package());
    home.prepare(&transport, &machine, &CancelSignal::new(), &mut |_| {})
        .unwrap();
}

/// The signed text was read before the click; by now this program may be that version.
#[test]
fn only_a_newer_version_is_got_ready() {
    let mut home = Home::new("newer");
    let transport = MemoryTransport::always(Release::new("0.1.0").package());
    for old in ["0.1.0", "0.0.9"] {
        let error = home
            .installation
            .prepare(
                &mut home.in_use,
                &version("0.1.0"),
                &Release::new(old).statement(),
                &Releases {
                    source: &source(),
                    transport: &transport,
                    clock: &SystemClock,
                    stop: &CancelSignal::new(),
                },
                &FakeMachine::new(Window::Opens),
                &mut |_| {},
            )
            .unwrap_err();
        assert_eq!(error, InstallError::OtherRelease);
    }
    assert!(transport.requests().is_empty());
}

#[test]
fn a_load_that_fails_or_is_stopped_leaves_nothing() {
    let mut home = Home::new("load-fails");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Opens);
    let package = Release::new("0.2.0").package();
    let mut changed = package.clone();
    *changed.last_mut().unwrap() ^= 1;
    for (reply, code) in [
        (Reply::Status(503, Vec::new()), "EL-UPDATE-032"),
        (
            Reply::Breaks(package[..100].to_vec(), ErrorKind::ConnectionReset),
            "EL-UPDATE-043",
        ),
        (Reply::ok(changed), "EL-UPDATE-061"),
    ] {
        let reply = std::sync::Mutex::new(Some(reply));
        let transport = MemoryTransport::new(move |_, _| reply.lock().unwrap().take().unwrap());
        let error = home
            .prepare(&transport, &machine, &CancelSignal::new(), &mut |_| {})
            .unwrap_err();
        assert_eq!(error.code(), code);
        assert_same(&home.scratch.files(""), &before);
    }
    // Stopped at every single thing it tells.
    let transport = MemoryTransport::always(package);
    let mut at = 0;
    loop {
        let stop = CancelSignal::new();
        let mut told = 0;
        let ended = home.prepare(&transport, &machine, &stop.clone(), &mut |_| {
            if told == at {
                stop.cancel();
            }
            told += 1;
        });
        if told <= at {
            assert!(ended.is_ok() && at > 5, "{at}");
            break;
        }
        let error = ended.unwrap_err();
        assert_eq!(error, InstallError::Net(UpdateError::Cancelled), "{at}");
        assert_same(&home.scratch.files(""), &before);
        at += 1;
    }
}

/// The program dies while it loads, unpacks or tries the new version, and nobody tidies up. What
/// lies there in that moment is gone after the next start, and the old version is as it was.
#[test]
fn what_a_program_that_died_on_the_way_left_goes_at_the_next_start() {
    let mut home = Home::new("dies");
    let before = home.scratch.files("");
    let folder = home.scratch.folder().to_owned();
    let transport = MemoryTransport::always(Release::new("0.2.0").package());
    let mut moments = Vec::new();
    home.prepare(
        &transport,
        &FakeMachine::new(Window::Opens),
        &CancelSignal::new(),
        &mut |_| moments.push(names_below(&folder)),
    )
    .unwrap();
    // Some of them have a part of the package, some every file of the new version.
    assert!(moments.iter().any(|names| names.len() == before.len() + 1));
    assert!(moments.iter().any(|names| names.len() > before.len() + 5));
    for names in moments {
        let left = Scratch::new("died");
        for name in &names {
            let whole = before.get(name).map(Vec::as_slice);
            left.write(name, whole.unwrap_or(b"half a file"));
        }
        let installation = Installation::new(left.folder(), System::WINDOWS);
        let begun = installation.begin(&version("0.1.0"), SHORT).unwrap();
        assert!(
            matches!(
                begun,
                Begun::Go {
                    in_use: Ok(_),
                    interrupted: false
                }
            ),
            "{names:?}: {begun:?}"
        );
        assert_same(&left.files(""), &before);
    }
}

/// A computer whose program `program` says `said` when it is asked for its version.
struct Saying {
    program: &'static str,
    said: Result<&'static str, &'static str>,
}

impl Machine for Saying {
    fn free_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(1 << 40)
    }

    fn version(&self, program: &Path, _stop: &CancelSignal) -> Result<String, String> {
        if program.ends_with(self.program) {
            self.said.map(str::to_owned).map_err(str::to_owned)
        } else {
            let name = program.file_stem().unwrap().to_string_lossy();
            Ok(format!("{name} 0.2.0"))
        }
    }

    fn start(
        &self,
        _program: &Path,
        _arguments: &[std::ffi::OsString],
    ) -> std::io::Result<Box<dyn Opened>> {
        panic!("nothing is opened yet");
    }
}

/// Each of the three new programs starts once before the old ones go, as a virus scanner may
/// hold one of them back.
#[test]
fn a_new_program_that_does_not_say_its_version_is_named() {
    for (program, name) in [
        ("easylabs-gui.exe", "easylabs-gui"),
        ("easylabs.exe", "easylabs"),
        ("easylabs-worker.exe", "easylabs-worker"),
    ] {
        for said in [
            Err("access denied"),
            Ok(""),
            Ok("0.2.0"),
            Ok("easylabs 0.2"),
            Ok("easylabs-gui 0.1.0"),
            Ok("easylabs-worker 0.2.0 and more"),
        ] {
            let mut home = Home::new("silent");
            let error = home.refused(&Saying { program, said }, 1);
            let InstallError::Silent {
                program: named,
                detail,
            } = error
            else {
                panic!("{name}: {error}");
            };
            assert_eq!(named, program);
            assert!(!detail.is_empty());
        }
    }
}
