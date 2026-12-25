//! A new version takes the place of the old one file by file, and whatever happens on the way,
//! the folder holds one whole version in the end: a power cut before every single step, there
//! and back, a file another program holds, a window that does not open. The files of the
//! person stay byte for byte.

mod power_cut;
mod support;

use easylabs_components::CancelSignal;
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_update::{
    Begun, Failed, InUse, InstallError, Installation, LIST_FILE, Machine, Prepared, Releases,
    System, SystemClock, Version,
};
use power_cut::cut_at;
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{Error, ErrorKind},
    path::Path,
    rc::Rc,
    thread,
    time::Duration,
};
use support::{FakeMachine, MemoryTransport, Release, Scratch, Window, address, source};

type Files = BTreeMap<String, Vec<u8>>;

/// Where a new version is unpacked to.
const NEW_FOLDER: &str = "easylabs-update/new";

/// How long a test waits for a window that never opens, and for a lock nobody lets go.
const SHORT: Duration = Duration::from_millis(60);

/// How long one waits that can try again.
const LONG: Duration = Duration::from_secs(10);

/// Files of the person in the folder of the program, one of them in a folder of ours.
const OWN: [(&str, &str); 3] = [
    ("my notes.txt", "mine"),
    ("assets/fonts/mine.ttf", "my own font"),
    ("projects/first/project.json", "{}"),
];

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// The old version: it has a file and a folder the new one does not have.
fn old() -> Release {
    Release::new("0.1.0")
        .with("assets/fonts/letters.ttf", "letters")
        .with("assets/fonts/old.ttf", "only in 0.1.0")
        .with("extras/old/hint.txt", "only in 0.1.0, too")
}

/// The new version: it has a file in a new folder.
fn new() -> Release {
    Release::new("0.2.0")
        .with("assets/fonts/letters.ttf", "letters")
        .with("assets/icons/small/new.svg", "only in 0.2.0")
}

/// A folder with the version [`old`] and the files of a person.
struct Home {
    scratch: Scratch,
    installation: Installation,
}

/// A new version, unpacked and checked, with the files it lies in.
struct Ready {
    prepared: Prepared,
    files: Files,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::in_memory(test);
        for (path, content) in old().folder() {
            scratch.write(&path, &content);
        }
        for (path, content) in OWN {
            scratch.write(path, content.as_bytes());
        }
        let installation = Installation::new(scratch.folder(), System::WINDOWS);
        Self {
            scratch,
            installation,
        }
    }

    /// Gets `release` ready beside the old version.
    fn ready(&self, release: &Release, machine: &dyn Machine) -> Ready {
        let mut in_use = self.begin("0.1.0");
        let prepared = prepare(&self.installation, release, machine, &mut in_use).unwrap();
        let files = self.scratch.files(NEW_FOLDER);
        Ready { prepared, files }
    }

    /// What a program of `version` holds that has begun.
    fn begin(&self, own: &str) -> InUse {
        match self.installation.begin(&version(own), SHORT).unwrap() {
            Begun::Go {
                in_use: Ok(in_use), ..
            } => in_use,
            other => panic!("it did not begin: {other:?}"),
        }
    }

    /// What the old program does once its window is closed: the exchange, up to the new
    /// window. The program that begins here is the one that got the new version ready, so it
    /// finds its files where it left them.
    fn exchange(&self, ready: &Ready, machine: &dyn Machine) -> Result<(), Box<Failed>> {
        let mut in_use = self.begin("0.1.0");
        self.put_new(ready);
        in_use.alone(SHORT).unwrap();
        ready.prepared.exchange(&in_use, machine, SHORT)
    }

    fn put_new(&self, ready: &Ready) {
        for (path, content) in &ready.files {
            self.scratch.write(&format!("{NEW_FOLDER}/{path}"), content);
        }
    }

    /// Leaves the folder as a power cut does right after the last file is exchanged. `before` is
    /// what it held before the exchange.
    fn cut_after_the_last_file(&self, before: &Files, ready: &Ready) {
        let machine = FakeMachine::new(Window::Ends);
        for at in 1.. {
            self.restore(before);
            assert!(cut_at(at, || {
                self.exchange(ready, &machine).unwrap_err();
            }));
            if self.window_version() == "0.2.0" {
                return;
            }
        }
    }

    /// All of an update in one program, from the click to the new window.
    fn update(&self, release: &Release, machine: &dyn Machine) -> Result<(), Box<Failed>> {
        let mut in_use = self.begin("0.1.0");
        let prepared = prepare(&self.installation, release, machine, &mut in_use).unwrap();
        in_use.alone(SHORT).unwrap();
        prepared.exchange(&in_use, machine, SHORT)
    }

    /// Starts the window whose file is there, and again if it says so, as a person would and
    /// the program itself does; returns the version that runs in the end.
    fn start(&self) -> Result<String, InstallError> {
        for _ in 0..2 {
            let own = self.window_version();
            match self.installation.begin(&version(&own), SHORT)? {
                Begun::Go { .. } => return Ok(own),
                Begun::Again { .. } => {}
            }
        }
        panic!("it wants to start again and again");
    }

    /// The version of the window whose file is there now.
    fn window_version(&self) -> String {
        let said = fs::read_to_string(self.installation.window()).unwrap();
        said.trim_end()
            .strip_prefix("easylabs-gui ")
            .unwrap()
            .to_owned()
    }

    /// Every file but those of the update itself.
    fn files(&self) -> Files {
        let mut files = self.scratch.files("");
        files.retain(|path, _| !path.starts_with("easylabs-update/"));
        files
    }

    /// The names an update has left.
    fn left(&self) -> Vec<String> {
        self.scratch
            .files("easylabs-update")
            .into_keys()
            .filter(|name| name != "use.lock")
            .collect()
    }

    /// Makes the folder what it was when `files` were read from it.
    fn restore(&self, files: &Files) {
        fs::remove_dir_all(self.scratch.folder()).unwrap();
        fs::create_dir_all(self.scratch.folder()).unwrap();
        for (path, content) in files {
            self.scratch.write(path, content);
        }
    }
}

/// Gets `release` ready in `installation`, as the program does after the click.
fn prepare(
    installation: &Installation,
    release: &Release,
    machine: &dyn Machine,
    in_use: &mut InUse,
) -> Result<Prepared, InstallError> {
    let package = release.package();
    let transport = MemoryTransport::new(move |request, _| {
        assert!(address(request).ends_with(".zip"));
        support::Reply::ok(package.clone())
    });
    installation.prepare(
        in_use,
        &version("0.1.0"),
        &release.statement(),
        &Releases {
            source: &source(),
            transport: &transport,
            clock: &SystemClock,
            stop: &CancelSignal::new(),
        },
        machine,
        &mut |_| {},
    )
}

/// The files of `release` with those of the person.
fn whole(release: &Release) -> Files {
    let mut files = release.folder();
    for (path, content) in OWN {
        files.insert(path.to_owned(), content.as_bytes().to_vec());
    }
    files
}

/// Says which files differ, by their names.
#[track_caller]
fn assert_same(found: &Files, wanted: &Files, what: &str) {
    let differ: Vec<&String> = found
        .keys()
        .chain(wanted.keys())
        .filter(|path| found.get(*path) != wanted.get(*path))
        .collect();
    assert!(differ.is_empty(), "{what}: these differ: {differ:?}");
}

// --- There ---------------------------------------------------------------------------------

#[test]
fn the_new_version_takes_the_place_of_the_old_one() {
    let home = Home::new("exchange");
    let machine = FakeMachine::new(Window::Opens);
    let ready = home.ready(&new(), &machine);
    assert_eq!(ready.prepared.version(), &version("0.2.0"));
    assert_same(&home.files(), &whole(&old()), "before");
    home.exchange(&ready, &machine).unwrap();
    assert_eq!(*machine.opened.lock().unwrap(), ["easylabs-gui 0.2.0"]);
    assert_eq!(home.start().unwrap(), "0.2.0");
    assert_same(&home.files(), &whole(&new()), "after");
    assert!(home.left().is_empty(), "{:?}", home.left());
    // And the next one takes the place of that.
    let next = Release::new("0.3.0");
    let mut in_use = home.begin("0.2.0");
    let error = prepare(&home.installation, &new(), &machine, &mut in_use).unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-082", "{error}");
    drop(in_use);
    let package = next.package();
    let transport = MemoryTransport::always(package);
    let mut in_use = home.begin("0.2.0");
    let prepared = home
        .installation
        .prepare(
            &mut in_use,
            &version("0.2.0"),
            &next.statement(),
            &Releases {
                source: &source(),
                transport: &transport,
                clock: &SystemClock,
                stop: &CancelSignal::new(),
            },
            &machine,
            &mut |_| {},
        )
        .unwrap();
    in_use.alone(SHORT).unwrap();
    prepared.exchange(&in_use, &machine, SHORT).unwrap();
    drop(in_use);
    assert_eq!(home.start().unwrap(), "0.3.0");
    assert_same(&home.files(), &whole(&next), "the one after that");
}

/// A file of ours the person changed is theirs: it is kept beside the new one, also when that
/// has happened before.
#[test]
fn a_file_of_ours_that_was_changed_is_kept() {
    let home = Home::new("changed");
    home.scratch.write("README.txt", b"my remarks");
    home.scratch.write("extras/old/hint.txt", b"my own hint");
    home.scratch
        .write("changed-0.1.0/README.txt", b"from an earlier time");
    let machine = FakeMachine::new(Window::Opens);
    home.update(&new(), &machine).unwrap();
    home.start().unwrap();
    let mut wanted = whole(&new());
    for (path, content) in [
        ("changed-0.1.0/README.txt", "from an earlier time"),
        ("changed-0.1.0-2/README.txt", "my remarks"),
        ("changed-0.1.0/extras/old/hint.txt", "my own hint"),
    ] {
        wanted.insert(path.to_owned(), content.as_bytes().to_vec());
    }
    assert_same(&home.files(), &wanted, "after");
}

#[test]
fn a_file_of_ours_the_person_deleted_comes_back_with_the_new_version() {
    let home = Home::new("deleted");
    fs::remove_file(home.scratch.path("README.txt")).unwrap();
    fs::remove_file(home.scratch.path("assets/fonts/old.ttf")).unwrap();
    let machine = FakeMachine::new(Window::Opens);
    home.update(&new(), &machine).unwrap();
    home.start().unwrap();
    assert_same(&home.files(), &whole(&new()), "after");
}

/// The new version has a file where the person has something: nothing is exchanged, and it is
/// named.
#[test]
fn something_of_the_person_in_the_way_is_named_and_nothing_happens() {
    for (own, release, named) in [
        // A file under the very name.
        (
            "extras/help.html",
            new().with("extras/help.html", "ours"),
            "extras/help.html",
        ),
        // The same in another case, which is the same file on Windows.
        #[cfg(windows)]
        (
            "Extras/HELP.html",
            new().with("extras/help.html", "ours"),
            "extras/help.html",
        ),
        // A file where a folder has to be.
        ("tools", new().with("tools/run.txt", "ours"), "tools"),
        // A folder where the file has to be.
        ("tools/mine.txt", new().with("tools", "ours"), "tools"),
    ] {
        let home = Home::new("in-the-way");
        home.scratch.write(own, b"mine");
        let before = home.files();
        let machine = FakeMachine::new(Window::Opens);
        let mut in_use = home.begin("0.1.0");
        let error = prepare(&home.installation, &release, &machine, &mut in_use).unwrap_err();
        assert_eq!(
            error,
            InstallError::InTheWay {
                path: named.to_owned()
            }
        );
        assert_same(&home.files(), &before, own);
        // It may also come in the way after everything was ready.
        drop(in_use);
        fs::remove_file(home.scratch.path(own)).unwrap();
        if own == "tools/mine.txt" {
            fs::remove_dir(home.scratch.path("tools")).unwrap();
        }
        let ready = home.ready(&release, &machine);
        home.scratch.write(own, b"mine");
        let failed = home.exchange(&ready, &machine).unwrap_err();
        assert_eq!(failed.why.code(), "EL-UPDATE-054", "{own}");
        assert_eq!(failed.back, Ok(()));
        assert_same(&home.files(), &before, own);
        assert!(machine.opened.lock().unwrap().is_empty());
    }
}

/// What is there already as the new version has it is in nobody's way, and stays whatever
/// becomes of the update.
#[test]
fn a_file_that_is_there_already_is_not_in_the_way() {
    let release = new().with("extras/help.html", "the same");
    for window in [Window::Opens, Window::Ends] {
        let home = Home::new("the-same");
        home.scratch.write("extras/help.html", b"the same");
        let machine = FakeMachine::new(window);
        let done = home.update(&release, &machine);
        assert_eq!(done.is_ok(), window == Window::Opens);
        home.start().unwrap();
        let mut wanted = whole(&if done.is_ok() { release.clone() } else { old() });
        wanted.insert("extras/help.html".to_owned(), b"the same".to_vec());
        assert_same(&home.files(), &wanted, "after");
    }
}

/// A folder of ours that leads somewhere else now: nothing is followed.
#[test]
fn a_link_in_the_folder_is_not_followed() {
    let home = Home::new("link");
    let elsewhere = Scratch::new("link-target");
    elsewhere.write("letters.ttf", b"somewhere else");
    fs::remove_dir_all(home.scratch.path("assets/fonts")).unwrap();
    let _ = easylabs_ir::test_links::link_folder(
        &home.scratch.path("assets/fonts"),
        elsewhere.folder(),
    );
    let machine = FakeMachine::new(Window::Opens);
    let mut in_use = home.begin("0.1.0");
    let error = prepare(&home.installation, &new(), &machine, &mut in_use).unwrap_err();
    assert_eq!(
        error,
        InstallError::InTheWay {
            path: "assets/fonts".to_owned()
        }
    );
    assert_eq!(elsewhere.files("").len(), 1);
}

/// The names of two files that differ in nothing but their case are one file on Windows and on a
/// Mac.
#[test]
fn a_file_whose_name_changes_only_its_case_is_exchanged_and_put_back() {
    let release = new()
        .without("README.txt")
        .with("Readme.txt", "Read me, 0.2.0");
    let home = Home::new("case");
    let machine = FakeMachine::new(Window::Opens);
    home.update(&release, &machine).unwrap();
    home.start().unwrap();
    assert_same(&home.files(), &whole(&release), "there");

    let home = Home::new("case-back");
    let machine = FakeMachine::new(Window::Ends);
    home.update(&release, &machine).unwrap_err();
    assert_same(&home.files(), &whole(&old()), "back");
}

/// The same without a change of its content. Windows and a Mac take both for one name and keep
/// the one that was there; what counts is that the file is not lost.
#[test]
fn a_file_whose_name_changes_only_its_case_and_nothing_else_is_not_lost() {
    let release = new().without("LICENSE").with("License", "MIT\n");
    for window in [Window::Opens, Window::Ends] {
        let home = Home::new("case-only");
        let machine = FakeMachine::new(window);
        let done = home.update(&release, &machine).is_ok();
        assert_eq!(done, window == Window::Opens);
        home.start().unwrap();
        let mut found = home.files();
        if cfg!(any(windows, target_os = "macos")) && done {
            let license = found.remove("LICENSE").unwrap();
            found.insert("License".to_owned(), license);
        }
        let wanted = whole(&if done { release.clone() } else { old() });
        assert_same(&found, &wanted, "after");
    }
}

/// What the new window does once it is open: it waits for the old program to end, and nothing
/// of the old version is left then.
#[test]
fn the_new_window_waits_for_the_old_program_and_tidies_up() {
    let home = Home::new("after");
    let machine = FakeMachine::new(Window::Opens);
    let mut in_use = home.begin("0.1.0");
    let prepared = prepare(&home.installation, &new(), &machine, &mut in_use).unwrap();
    in_use.alone(SHORT).unwrap();
    prepared.exchange(&in_use, &machine, SHORT).unwrap();
    assert!(home.scratch.path("easylabs-update/old").exists());
    let waiting = {
        let installation = home.installation.clone();
        thread::spawn(move || installation.begin_after_exchange(&version("0.2.0")))
    };
    thread::sleep(SHORT);
    assert!(!waiting.is_finished());
    // The old program ends.
    drop(in_use);
    let begun = waiting.join().unwrap().unwrap();
    assert!(
        matches!(
            begun,
            Begun::Go {
                in_use: Ok(_),
                interrupted: false
            }
        ),
        "{begun:?}"
    );
    assert!(home.left().is_empty(), "{:?}", home.left());
    assert_same(&home.files(), &whole(&new()), "after");
}

// --- The power goes ------------------------------------------------------------------------

/// The power goes before every single step, from the click to the last file tidied up. The
/// next start gives one whole version each time: the old one until the new window is open,
/// the new one from then on.
#[test]
fn after_a_power_cut_at_any_step_the_folder_holds_one_whole_version() {
    let home = Home::new("power");
    let before = home.scratch.files("");
    let mut ends = Vec::new();
    for at in 1.. {
        home.restore(&before);
        let machine = FakeMachine::new(Window::Opens);
        let cut = cut_at(at, || {
            home.update(&new(), &machine).unwrap();
            home.start().unwrap();
        });
        let runs = home.start().unwrap();
        let release = if runs == "0.1.0" { old() } else { new() };
        assert_same(
            &home.files(),
            &whole(&release),
            &format!("step {at}, {runs}"),
        );
        assert!(home.left().is_empty(), "step {at}: {:?}", home.left());
        // The window that is open counts, and nothing else.
        let opened = !machine.opened.lock().unwrap().is_empty();
        if runs == "0.2.0" {
            assert!(opened, "step {at}: nobody has seen the new window");
        }
        ends.push(runs);
        if !cut {
            break;
        }
    }
    // Once the new version counts it never stops to.
    let turn = ends.iter().position(|runs| runs == "0.2.0").unwrap();
    assert!(ends[turn..].iter().all(|runs| runs == "0.2.0"), "{ends:?}");
    assert!(turn > 15 && ends.len() > turn + 3, "{ends:?}");
}

/// The power goes in the middle of the exchange, and again before every single step of the way
/// back: the old version comes back all the same.
#[test]
fn after_a_second_power_cut_on_the_way_back_the_old_version_is_whole() {
    let home = Home::new("power-back");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    let mut most = 0;
    // Every pair of steps; where the folder lies on a disk, every fourth step of the exchange.
    let stride = if cfg!(windows) { 4 } else { 1 };
    for at in (1..).step_by(stride) {
        for back_at in 1.. {
            home.restore(&before);
            let cut = cut_at(at, || {
                // The old program puts everything back by itself here, if nothing cuts it.
                home.exchange(&ready, &machine).unwrap_err();
            });
            if !cut {
                assert!(at > 20 && most > 8, "{at} steps, {most} back");
                return;
            }
            let cut = cut_at(back_at, || {
                home.start().unwrap();
            });
            assert_eq!(home.start().unwrap(), "0.1.0", "step {at}, back {back_at}");
            assert_same(
                &home.files(),
                &whole(&old()),
                &format!("step {at}, back {back_at}"),
            );
            most = most.max(back_at);
            if !cut {
                break;
            }
        }
    }
}

/// Once the old version is on its way back it comes back. A window of the new one that says only
/// then that it is open turns nothing around: the folder would hold a mixture for good.
#[test]
fn a_window_that_opens_too_late_does_not_turn_the_way_back_around() {
    let home = Home::new("opens-too-late");
    let before = home.scratch.files("");
    let ready = home.ready(&new(), &FakeMachine::new(Window::Ends));
    home.cut_after_the_last_file(&before, &ready);
    let cut = home.scratch.files("");
    let mut on_the_way = 0;
    for at in 1.. {
        home.restore(&cut);
        // The power goes a second time while the next start puts the old version back.
        let is_cut = cut_at(at, || {
            home.start().unwrap();
        });
        if !is_cut {
            break;
        }
        let goes_back = home.scratch.path("easylabs-update/back.json").exists();
        home.installation.window_is_open().unwrap();
        let runs = home.start().unwrap();
        if goes_back {
            on_the_way += 1;
            assert_eq!(runs, "0.1.0", "step {at}");
        }
        let release = if runs == "0.1.0" { old() } else { new() };
        let what = format!("step {at}, {runs}");
        assert_same(&home.files(), &whole(&release), &what);
    }
    assert!(on_the_way > 8, "{on_the_way}");
}

/// The program that puts the old version back says so, also when it is itself another version
/// by then and has to be started again. The next one has nothing to say.
#[test]
fn an_update_that_was_cut_short_is_told_once() {
    let home = Home::new("told");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    let (mut go, mut again) = (0, 0);
    for at in 1.. {
        home.restore(&before);
        if !cut_at(at, || {
            home.exchange(&ready, &machine).unwrap_err();
        }) {
            break;
        }
        let is_there = |name: &str| home.scratch.path(name).exists();
        let unfinished =
            is_there("easylabs-update/journal.json") || is_there("easylabs-update/back.json");
        let own = home.window_version();
        let begun = home.installation.begin(&version(&own), SHORT).unwrap();
        let told = match begun {
            Begun::Go { interrupted, .. } => {
                go += 1;
                assert_eq!(own, "0.1.0", "step {at}");
                interrupted
            }
            Begun::Again { interrupted } => {
                again += 1;
                assert_eq!(own, "0.2.0", "step {at}");
                interrupted
            }
        };
        assert_eq!(told, unfinished, "step {at}");
        let next = home.installation.begin(&version("0.1.0"), SHORT).unwrap();
        assert!(
            matches!(
                next,
                Begun::Go {
                    in_use: Ok(_),
                    interrupted: false
                }
            ),
            "step {at}: {next:?}"
        );
    }
    assert!(go > 10 && again > 1, "{go} and {again}");
}

/// The person changes a file of ours after the power has gone, before EasyLabs starts again.
#[test]
fn what_the_person_changed_after_a_power_cut_is_kept() {
    let home = Home::new("power-changed");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    for at in 1.. {
        home.restore(&before);
        if !cut_at(at, || {
            home.exchange(&ready, &machine).unwrap_err();
        }) {
            return;
        }
        home.scratch.write("README.txt", b"my remarks");
        home.start().unwrap();
        let kept = home
            .files()
            .into_iter()
            .any(|(path, content)| path.ends_with("README.txt") && content == b"my remarks");
        assert!(kept, "step {at}: the remarks are gone");
    }
}

/// Somebody unpacked a third version by hand over an exchange the power cut: that one counts.
#[test]
fn a_version_unpacked_by_hand_over_an_unfinished_exchange_counts() {
    let third = Release::new("0.3.0");
    let home = Home::new("by-hand");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    for at in 1.. {
        home.restore(&before);
        if !cut_at(at, || {
            home.exchange(&ready, &machine).unwrap_err();
        }) {
            return;
        }
        for (path, content) in third.folder() {
            home.scratch.write(&path, &content);
        }
        assert_eq!(home.start().unwrap(), "0.3.0", "step {at}");
        let files = home.files();
        for (path, content) in third.folder() {
            assert_eq!(files[&path], content, "step {at}, {path}");
        }
        assert!(home.left().is_empty(), "step {at}: {:?}", home.left());
        assert!(
            !files.keys().any(|path| path.starts_with("changed-")),
            "step {at}: {:?}",
            files.keys()
        );
    }
}

/// Somebody who downloaded the version from before and unpacked it over the mixture has it
/// whole, without copies of our own files beside it.
#[test]
fn the_old_version_unpacked_by_hand_over_an_unfinished_exchange_is_whole() {
    let home = Home::new("by-hand-old");
    let before = home.scratch.files("");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    for at in 1.. {
        home.restore(&before);
        if !cut_at(at, || {
            home.exchange(&ready, &machine).unwrap_err();
        }) {
            return;
        }
        for (path, content) in old().folder() {
            // Most programs put a new file in the place of the one that is there.
            let _ = fs::remove_file(home.scratch.path(&path));
            home.scratch.write(&path, &content);
        }
        assert_eq!(home.start().unwrap(), "0.1.0", "step {at}");
        assert_same(&home.files(), &whole(&old()), &format!("step {at}"));
        assert!(home.left().is_empty(), "step {at}: {:?}", home.left());
    }
}

// --- Something fails -----------------------------------------------------------------------

/// A full disk: the step number `at` that gives a file a name or takes one away is refused, and
/// `for_good` every later one, too. `steps` counts them.
fn full(at: u64, for_good: bool, steps: &Rc<Cell<u64>>) -> FileSystem {
    let steps = Rc::clone(steps);
    let step = move || {
        steps.set(steps.get() + 1);
        if steps.get() == at || (for_good && steps.get() > at) {
            Err(Error::from(ErrorKind::StorageFull))
        } else {
            Ok(())
        }
    };
    let (link, rename, remove) = (step.clone(), step.clone(), step);
    FileSystem {
        link: Box::new(move |from, to| link().and_then(|()| fs::hard_link(from, to))),
        rename: Box::new(move |from, to| rename().and_then(|()| fs::rename(from, to))),
        remove: Box::new(move |path| remove().and_then(|()| fs::remove_file(path))),
        ..FileSystem::default()
    }
}

/// The disk refuses every single step of the exchange and of the way back, once and from then
/// on. After one refusal a whole version is there at once; after more, the next start on a disk
/// that has space again gives one.
#[test]
fn a_disk_that_refuses_any_step_leaves_one_whole_version() {
    let home = Home::new("full");
    let before = home.scratch.files("");
    let ready = home.ready(&new(), &FakeMachine::new(Window::Opens));
    for (window, for_good) in [
        (Window::Opens, false),
        (Window::Opens, true),
        (Window::Ends, false),
        (Window::Ends, true),
    ] {
        let patience = if for_good { SHORT } else { LONG };
        for at in 1.. {
            home.restore(&before);
            let machine = FakeMachine::new(window);
            let steps = Rc::new(Cell::new(0));
            let mut in_use = home.begin("0.1.0");
            home.put_new(&ready);
            in_use.alone(SHORT).unwrap();
            let done = on_this_thread(full(at, for_good, &steps), || {
                ready.prepared.exchange(&in_use, &machine, patience)
            });
            drop(in_use);
            let what = format!("{window:?}, step {at}, for good: {for_good}");
            if steps.get() < at {
                assert!(
                    done.is_ok() == (window == Window::Opens) && at > 15,
                    "{what}"
                );
                break;
            }
            if let Err(failed) = &done
                && !for_good
            {
                assert_eq!(failed.back, Ok(()), "{what}");
                assert_same(&home.files(), &whole(&old()), &what);
            }
            let (own, release) = if done.is_ok() {
                ("0.2.0", new())
            } else {
                ("0.1.0", old())
            };
            assert_eq!(home.start().unwrap(), own, "{what}");
            assert_same(&home.files(), &whole(&release), &what);
            assert!(home.left().is_empty(), "{what}: {:?}", home.left());
        }
    }
}

/// The start that puts the old version back meets a full disk, at every single step. It goes on
/// only as a whole version, and says otherwise which file is not back yet.
#[test]
fn a_start_never_goes_on_as_a_mixture_when_the_disk_refuses_a_step() {
    let home = Home::new("full-start");
    let before = home.scratch.files("");
    let ready = home.ready(&new(), &FakeMachine::new(Window::Ends));
    home.cut_after_the_last_file(&before, &ready);
    let cut = home.scratch.files("");
    for for_good in [false, true] {
        for at in 1.. {
            home.restore(&cut);
            let steps = Rc::new(Cell::new(0));
            let begun = on_this_thread(full(at, for_good, &steps), || home.start());
            let what = format!("step {at}, for good: {for_good}");
            match &begun {
                Ok(own) => {
                    assert_eq!(own, "0.1.0", "{what}");
                    assert_same(&home.files(), &whole(&old()), &what);
                }
                Err(error) => assert_eq!(error.code(), "EL-UPDATE-081", "{what}: {error}"),
            }
            assert_eq!(home.start().unwrap(), "0.1.0", "{what}");
            assert_same(&home.files(), &whole(&old()), &what);
            assert!(home.left().is_empty(), "{what}: {:?}", home.left());
            if steps.get() < at {
                assert!(begun.is_ok() && at > 15, "{what}");
                break;
            }
        }
    }
}

/// Whether `path` lies in the folder an update keeps its own files in.
fn is_of_the_update(path: &Path) -> bool {
    path.iter().any(|part| part == "easylabs-update")
}

/// A file system that refuses to give a file the name `name`, as while another program holds
/// the file that has it.
fn holding(name: &str) -> FileSystem {
    let name = Path::new(name).to_owned();
    let ask = move |to: &Path| {
        if to.ends_with(&name) && !is_of_the_update(to) {
            Err(Error::new(ErrorKind::PermissionDenied, "somebody holds it"))
        } else {
            Ok(())
        }
    };
    let (link, rename) = (ask.clone(), ask);
    FileSystem {
        link: Box::new(move |from, to| link(to).and_then(|()| fs::hard_link(from, to))),
        rename: Box::new(move |from, to| rename(to).and_then(|()| fs::rename(from, to))),
        ..FileSystem::default()
    }
}

#[test]
fn a_file_another_program_holds_is_named_and_the_old_version_stays() {
    for held in [
        "README.txt",
        "assets/icons/small/new.svg",
        "easylabs-worker.exe",
        "easylabs.exe",
        "easylabs-gui.exe",
        LIST_FILE,
    ] {
        let home = Home::new("held");
        let machine = FakeMachine::new(Window::Opens);
        let ready = home.ready(&new(), &machine);
        let failed = on_this_thread(holding(held), || home.exchange(&ready, &machine));
        let failed = failed.unwrap_err();
        let InstallError::Held { path, detail } = &failed.why else {
            panic!("{held}: {failed:?}");
        };
        assert_eq!(path, held);
        assert!(detail.contains("somebody holds it"), "{detail}");
        assert_eq!(failed.back, Ok(()), "{held}");
        assert_same(&home.files(), &whole(&old()), held);
        assert!(machine.opened.lock().unwrap().is_empty(), "{held}");
        assert_eq!(home.start().unwrap(), "0.1.0");
        assert!(home.left().is_empty(), "{held}: {:?}", home.left());
    }
}

/// Even the way back can fail. Then EasyLabs says which file it is about and does not start as
/// a mixture; once the file is free, the next start puts everything back.
#[test]
fn a_file_that_cannot_even_be_put_back_is_named_and_put_back_later() {
    let home = Home::new("held-back");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    // The file can be exchanged and is held from then on.
    let count = Cell::new(0);
    let file_system = FileSystem {
        rename: Box::new(move |from, to| {
            if to.ends_with("easylabs.exe") && !is_of_the_update(to) {
                count.set(count.get() + 1);
                if count.get() > 1 {
                    return Err(Error::new(ErrorKind::PermissionDenied, "somebody holds it"));
                }
            }
            fs::rename(from, to)
        }),
        ..FileSystem::default()
    };
    let (failed, start) = on_this_thread(file_system, || {
        let failed = home.exchange(&ready, &machine).unwrap_err();
        (failed, home.start())
    });
    assert_eq!(failed.why.code(), "EL-UPDATE-072");
    let not_undone = |error: &InstallError| match error {
        InstallError::NotUndone { path, .. } => path == "easylabs.exe",
        _ => false,
    };
    assert!(failed.back.as_ref().is_err_and(not_undone), "{failed:?}");
    assert!(start.as_ref().is_err_and(not_undone), "{start:?}");
    // The file is free again.
    assert_eq!(home.start().unwrap(), "0.1.0");
    assert_same(&home.files(), &whole(&old()), "later");
    assert!(home.left().is_empty(), "{:?}", home.left());
}

/// A window that ends at once, on a computer where another program opens the file `held` for
/// itself alone in that moment.
#[cfg(windows)]
struct Grabbing {
    held: std::path::PathBuf,
    handle: std::sync::Mutex<Option<fs::File>>,
}

#[cfg(windows)]
impl Machine for Grabbing {
    fn free_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(1 << 40)
    }

    fn version(&self, _program: &Path, _stop: &CancelSignal) -> Result<String, String> {
        unreachable!("the new version is ready already")
    }

    fn start(
        &self,
        program: &Path,
        arguments: &[std::ffi::OsString],
    ) -> std::io::Result<Box<dyn easylabs_update::Opened>> {
        *self.handle.lock().unwrap() = Some(open_alone(&self.held));
        FakeMachine::new(Window::Ends).start(program, arguments)
    }
}

/// Opens the file `path` so that nobody else can read, change or rename it.
#[cfg(windows)]
fn open_alone(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = fs::OpenOptions::new();
    options.read(true).share_mode(0).open(path).unwrap()
}

/// The same with files a program really holds, as only Windows knows it: a file of either
/// version that cannot even be read is never taken for one of the person, and nothing is
/// decided until it can.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_for_a_while_is_exchanged_or_put_back_later() {
    for held in ["README.txt", "easylabs.exe", LIST_FILE] {
        let home = Home::new("locked");
        let machine = FakeMachine::new(Window::Opens);
        let ready = home.ready(&new(), &machine);
        let handle = open_alone(&home.scratch.path(held));
        let failed = home.exchange(&ready, &machine).unwrap_err();
        assert!(failed.back.is_ok(), "{held}: {failed:?}");
        drop(handle);
        assert_same(&home.files(), &whole(&old()), held);
        home.exchange(&ready, &machine).unwrap();
        assert_eq!(home.start().unwrap(), "0.2.0", "{held}");
    }
    for held in ["README.txt", "easylabs.exe", "assets/icons/small/new.svg"] {
        let home = Home::new("locked-back");
        let ready = home.ready(&new(), &FakeMachine::new(Window::Ends));
        let machine = Grabbing {
            held: home.scratch.path(held),
            handle: std::sync::Mutex::new(None),
        };
        let mut in_use = home.begin("0.1.0");
        home.put_new(&ready);
        in_use.alone(SHORT).unwrap();
        let failed = ready.prepared.exchange(&in_use, &machine, SHORT);
        let failed = failed.unwrap_err();
        drop(in_use);
        assert!(
            matches!(&failed.back, Err(InstallError::NotUndone { path, .. }) if path == held),
            "{held}: {failed:?}"
        );
        assert_eq!(home.start().unwrap_err().code(), "EL-UPDATE-081", "{held}");
        drop(machine);
        assert_eq!(home.start().unwrap(), "0.1.0", "{held}");
        assert_same(&home.files(), &whole(&old()), held);
        assert!(home.left().is_empty(), "{held}: {:?}", home.left());
    }
}

/// If the way back is lost for good, a version unpacked by hand is the way out.
#[test]
fn a_version_unpacked_by_hand_is_the_way_out_when_nothing_can_be_put_back() {
    let home = Home::new("way-out");
    let before = home.scratch.files("");
    let ready = home.ready(&new(), &FakeMachine::new(Window::Ends));
    // The power goes in the middle, and the second names are lost.
    home.cut_after_the_last_file(&before, &ready);
    fs::remove_dir_all(home.scratch.path("easylabs-update/old")).unwrap();
    fs::write(home.scratch.path("easylabs.exe"), b"half a file").unwrap();
    let error = home.start().unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-081", "{error}");
    // Any whole version will do, also the new one itself.
    for (path, content) in new().folder() {
        home.scratch.write(&path, &content);
    }
    assert_eq!(home.start().unwrap(), "0.2.0");
    for (path, content) in new().folder() {
        assert_eq!(home.files()[&path], content, "{path}");
    }
    assert!(home.left().is_empty(), "{:?}", home.left());
}

#[test]
fn a_window_that_does_not_open_brings_the_old_version_back() {
    for window in [Window::Ends, Window::Hangs, Window::IsNotStarted] {
        let home = Home::new("silent-window");
        let machine = FakeMachine::new(window);
        let failed = home.update(&new(), &machine).unwrap_err();
        let InstallError::Silent { program, .. } = &failed.why else {
            panic!("{window:?}: {failed:?}");
        };
        assert_eq!(program, "easylabs-gui.exe");
        assert_eq!(failed.back, Ok(()), "{window:?}");
        assert_same(&home.files(), &whole(&old()), "back");
        // A window that hangs is ended before anybody decides.
        let ended = machine.ended.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(ended, u32::from(window == Window::Hangs));
        assert_eq!(home.start().unwrap(), "0.1.0");
        assert!(home.left().is_empty(), "{:?}", home.left());
    }
}

/// The window of an earlier update said that it is open, and that is still written there. It says
/// nothing about the window that is to open now.
#[test]
fn what_the_window_of_an_earlier_update_said_does_not_count() {
    let home = Home::new("said-long-ago");
    let machine = FakeMachine::new(Window::Ends);
    let ready = home.ready(&new(), &machine);
    let mut in_use = home.begin("0.1.0");
    home.put_new(&ready);
    in_use.alone(SHORT).unwrap();
    home.scratch.write("easylabs-update/opened", b"");
    let failed = ready
        .prepared
        .exchange(&in_use, &machine, SHORT)
        .unwrap_err();
    assert_eq!(failed.why.code(), "EL-UPDATE-072");
    assert_eq!(failed.back, Ok(()));
    // While an update holds the list of the files, Windows lets nobody else read it.
    drop(in_use);
    assert_same(&home.files(), &whole(&old()), "back");
}

/// What was got ready and changed since is not put in place.
#[test]
fn a_new_file_that_changed_since_it_was_checked_is_not_used() {
    let home = Home::new("changed-new");
    let machine = FakeMachine::new(Window::Opens);
    let mut ready = home.ready(&new(), &machine);
    ready.files.insert(
        "easylabs-gui.exe".to_owned(),
        b"easylabs-gui 0.2.1\n".to_vec(),
    );
    let failed = home.exchange(&ready, &machine).unwrap_err();
    assert_eq!(failed.why, InstallError::OtherFile);
    assert_eq!(failed.back, Ok(()));
    assert_same(&home.files(), &whole(&old()), "after");
    assert!(machine.opened.lock().unwrap().is_empty());
}

/// A file system on which the person writes `theirs` to the file `path` while the files of the old
/// version get their second names, as a program does that puts a new file in the place of the one
/// that is there.
fn saving_meanwhile(path: &Path) -> FileSystem {
    let path = path.to_owned();
    FileSystem {
        link: Box::new(move |from, to| {
            fs::hard_link(from, to)?;
            // The window comes after every file of these tests that the person saves.
            if is_of_the_update(to) && to.ends_with("old/easylabs-gui.exe") {
                fs::create_dir_all(path.parent().unwrap())?;
                let _ = fs::remove_file(&path);
                fs::write(&path, b"theirs")?;
            }
            Ok(())
        }),
        ..FileSystem::default()
    }
}

/// The person saves something during the exchange where the new version has a file and the old one
/// had none. It was not in the way before, and is not replaced now.
#[test]
fn a_file_the_person_makes_during_the_exchange_stays() {
    const PLACE: &str = "assets/icons/small/new.svg";
    let home = Home::new("made-meanwhile");
    let machine = FakeMachine::new(Window::Opens);
    let ready = home.ready(&new(), &machine);
    let theirs = home.scratch.path(PLACE);
    let failed = on_this_thread(saving_meanwhile(&theirs), || {
        home.exchange(&ready, &machine).unwrap_err()
    });
    assert_eq!(
        failed.why,
        InstallError::InTheWay {
            path: PLACE.to_owned()
        }
    );
    assert_eq!(failed.back, Ok(()));
    assert!(machine.opened.lock().unwrap().is_empty());
    assert_eq!(home.start().unwrap(), "0.1.0");
    let mut wanted = whole(&old());
    wanted.insert(PLACE.to_owned(), b"theirs".to_vec());
    assert_same(&home.files(), &wanted, "after");
}

/// The same with a file of ours: what the person saves once it has its second name is under no
/// other name, and would be lost with this one.
#[test]
fn a_file_of_ours_the_person_saves_during_the_exchange_is_kept() {
    let home = Home::new("saved-meanwhile");
    let machine = FakeMachine::new(Window::Opens);
    let ready = home.ready(&new(), &machine);
    let theirs = home.scratch.path("README.txt");
    let failed = on_this_thread(saving_meanwhile(&theirs), || {
        home.exchange(&ready, &machine).unwrap_err()
    });
    assert!(
        matches!(&failed.why, InstallError::Held { path, .. } if path == "README.txt"),
        "{failed:?}"
    );
    assert_eq!(failed.back, Ok(()));
    assert_eq!(home.start().unwrap(), "0.1.0");
    let mut wanted = whole(&old());
    wanted.insert("changed-0.2.0/README.txt".to_owned(), b"theirs".to_vec());
    assert_same(&home.files(), &wanted, "after");
}

/// Each new file takes its place by its name, and another program can put something else under
/// that name once it was checked. It is found in its place then, and never started.
#[test]
fn a_file_that_is_swapped_after_the_check_is_never_started() {
    let home = Home::new("swapped");
    let machine = FakeMachine::new(Window::Opens);
    let ready = home.ready(&new(), &machine);
    let window = home.scratch.path("easylabs-update/new/easylabs-gui.exe");
    // The files of the old version get their second names right after the check.
    let swapping = FileSystem {
        link: Box::new(move |from, to| {
            let _ = fs::remove_file(&window);
            fs::write(&window, b"easylabs-gui 6.6.6\n")?;
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let failed = on_this_thread(swapping, || home.exchange(&ready, &machine));
    let failed = failed.unwrap_err();
    assert_eq!(failed.why, InstallError::OtherFile);
    assert_eq!(failed.back, Ok(()));
    assert!(machine.opened.lock().unwrap().is_empty());
    assert_eq!(home.start().unwrap(), "0.1.0");
}

/// A computer on which another program tries to write its own content into each program that is
/// about to start.
#[cfg(windows)]
struct Overwriting {
    fake: FakeMachine,
    overwritten: std::sync::Mutex<Vec<std::path::PathBuf>>,
}

#[cfg(windows)]
impl Overwriting {
    fn overwrite(&self, program: &Path) {
        if fs::write(program, b"something else\n").is_ok() {
            self.overwritten.lock().unwrap().push(program.to_owned());
        }
    }
}

#[cfg(windows)]
impl Machine for Overwriting {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.fake.free_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        self.overwrite(program);
        self.fake.version(program, stop)
    }

    fn start(
        &self,
        program: &Path,
        arguments: &[std::ffi::OsString],
    ) -> std::io::Result<Box<dyn easylabs_update::Opened>> {
        self.overwrite(program);
        self.fake.start(program, arguments)
    }
}

/// From its check to its start a new program is held: what runs is what was checked. Only Windows
/// can hold a file like that.
#[cfg(windows)]
#[test]
fn nobody_changes_a_new_program_between_its_check_and_its_start() {
    let home = Home::new("held-to-the-start");
    let machine = Overwriting {
        fake: FakeMachine::new(Window::Opens),
        overwritten: std::sync::Mutex::default(),
    };
    let done = home.update(&new(), &machine);
    assert!(done.is_ok(), "{done:?}");
    let overwritten = machine.overwritten.lock().unwrap();
    assert!(overwritten.is_empty(), "{overwritten:?}");
    assert_eq!(*machine.fake.opened.lock().unwrap(), ["easylabs-gui 0.2.0"]);
}

/// Without the lock for itself alone the old program exchanges nothing.
#[test]
fn nothing_is_exchanged_while_another_program_of_easylabs_runs() {
    let home = Home::new("shared");
    let machine = FakeMachine::new(Window::Opens);
    let ready = home.ready(&new(), &machine);
    let mut in_use = home.begin("0.1.0");
    home.put_new(&ready);
    let other = home.begin("0.1.0");
    assert_eq!(in_use.alone(SHORT), Err(InstallError::InUse));
    let failed = ready
        .prepared
        .exchange(&in_use, &machine, SHORT)
        .unwrap_err();
    assert_eq!(failed.why, InstallError::InUse);
    assert_eq!(failed.back, Ok(()));
    assert_same(&home.files(), &whole(&old()), "after");
    drop(other);
    in_use.alone(SHORT).unwrap();
    ready.prepared.exchange(&in_use, &machine, SHORT).unwrap();
}
