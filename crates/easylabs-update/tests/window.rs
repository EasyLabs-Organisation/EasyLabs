//! What the program with the window does around its window: how it begins, with what it says
//! when an update did not happen, and how it ends once the person agreed to an update.

mod power_cut;
mod support;

use easylabs_components::CancelSignal;
use easylabs_update::{
    AFTER_UPDATE, Begun, InUse, InstallError, Installation, LIST_FILE, Machine, Note, Open, Opened,
    Prepared, Releases, System, SystemClock, Version,
};
use power_cut::cut_at;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::Path,
    sync::Mutex,
    thread::{self, JoinHandle},
    time::Duration,
};
use support::{FakeMachine, MemoryTransport, Release, Reply, Scratch, Window, source};

const SHORT: Duration = Duration::from_millis(60);

/// How long one waits for something that comes.
const LONG: Duration = Duration::from_secs(60);

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn arguments(texts: &[&str]) -> Vec<OsString> {
    texts.iter().map(OsString::from).collect()
}

/// A folder with the version 0.1.0.
struct Home {
    scratch: Scratch,
    installation: Installation,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::new(test);
        for (path, content) in Release::new("0.1.0").folder() {
            scratch.write(&path, &content);
        }
        let installation = Installation::new(scratch.folder(), System::WINDOWS);
        Self {
            scratch,
            installation,
        }
    }

    /// The first step of a window of the version `own` with the arguments `given`.
    fn before(
        &self,
        own: &str,
        given: &[OsString],
        machine: &dyn Machine,
    ) -> Result<Open, InstallError> {
        self.installation
            .before_window(&version(own), given, machine, SHORT)
    }

    /// What a window of 0.1.0 holds that has begun.
    fn begun(&self) -> InUse {
        match self.installation.begin(&version("0.1.0"), SHORT).unwrap() {
            Begun::Go {
                in_use: Ok(in_use), ..
            } => in_use,
            other => panic!("it did not begin: {other:?}"),
        }
    }

    /// A window of 0.1.0 that got 0.2.0 ready and is closed now, holding the folder alone.
    fn agreed(&self, machine: &dyn Machine) -> (Prepared, InUse) {
        let mut in_use = self.begun();
        let release = Release::new("0.2.0");
        let package = release.package();
        let transport = MemoryTransport::new(move |_, _| Reply::ok(package.clone()));
        let prepared = self
            .installation
            .prepare(
                &mut in_use,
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
            .unwrap();
        in_use.alone(SHORT).unwrap();
        (prepared, in_use)
    }

    /// Every file but those of the update itself.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = self.scratch.files("");
        files.retain(|path, _| !path.starts_with("easylabs-update/"));
        files
    }
}

/// The note an old program starts its window with after `error`.
fn told(error: &InstallError) -> Vec<OsString> {
    Note::of(error).arguments()
}

// --- What the window is told ---------------------------------------------------------------

#[test]
fn a_note_comes_through_the_arguments_as_it_was() {
    for error in [
        InstallError::Interrupted,
        InstallError::Held {
            path: "assets/fonts/letters.ttf".to_owned(),
            detail: "Zugriff verweigert (os error 5) = \"nein\"".to_owned(),
        },
        InstallError::NoSpace {
            needed_mib: 300,
            free_mib: 12,
        },
    ] {
        let note = Note::of(&error);
        assert_eq!(note.code(), error.code());
        let fields = error.fields().into_iter();
        let fields: Vec<_> = fields
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        assert_eq!(note.fields(), fields);
        assert_eq!(Note::read(&note.arguments()), Some(note));
    }
    for none in [
        &[][..],
        &["--after-update"],
        &["notes.txt"],
        &["--update-note"],
    ] {
        assert_eq!(Note::read(&arguments(none)), None, "{none:?}");
    }
}

/// Anybody can start the window with any arguments. Only a code of ours is a note, and its
/// values are texts like any other from outside.
#[test]
fn a_note_somebody_made_up_shows_nothing_strange() {
    for code in [
        "",
        "EL-UPDATE",
        "EL-UPDATE-07",
        "EL-UPDATE-0744",
        "EL-CORE-001",
        "el-update-074",
    ] {
        assert_eq!(
            Note::read(&arguments(&["--update-note", code])),
            None,
            "{code}"
        );
    }
    let long = format!("detail={}", "x".repeat(5_000));
    let strange = "path=a\u{202e}b\nc\u{7}";
    let mut given = vec!["--update-note", "EL-UPDATE-074", strange, "no value", &long];
    given.extend(["more=1"; 50]);
    let note = Note::read(&arguments(&given)).unwrap();
    let path = &note.fields()[0];
    assert_eq!(path.0, "path");
    assert!(
        !path
            .1
            .chars()
            .any(|sign| sign.is_control() || sign == '\u{202e}'),
        "{path:?}"
    );
    assert!(note.fields().len() <= 8, "{}", note.fields().len());
    assert!(
        note.fields()
            .iter()
            .all(|(_, value)| value.chars().count() <= 400)
    );
}

// --- Before the window ---------------------------------------------------------------------

#[test]
fn a_window_opens_and_holds_the_folder() {
    let home = Home::new("opens");
    let machine = FakeMachine::new(Window::Opens);
    let open = home.before("0.1.0", &[], &machine).unwrap();
    let Open::Now {
        in_use: Ok(in_use),
        note: None,
    } = open
    else {
        panic!("{open:?}");
    };
    assert_eq!(home.begun().alone(SHORT), Err(InstallError::InUse));
    drop(in_use);
    home.begun().alone(SHORT).unwrap();
    assert!(machine.started.lock().unwrap().is_empty());
}

#[test]
fn a_version_somebody_built_opens_as_ever() {
    let home = Home::new("built");
    fs::remove_file(home.scratch.path(LIST_FILE)).unwrap();
    let open = home.before("0.1.0", &[], &FakeMachine::new(Window::Opens));
    assert!(
        matches!(
            open,
            Ok(Open::Now {
                in_use: Err(InstallError::SelfBuilt),
                note: None
            })
        ),
        "{open:?}"
    );
}

#[test]
fn a_window_waits_for_an_update_and_gives_up_when_it_takes_too_long() {
    let home = Home::new("waits");
    let mut in_use = home.begun();
    in_use.alone(SHORT).unwrap();
    let machine = FakeMachine::new(Window::Opens);
    let error = home.before("0.1.0", &[], &machine).unwrap_err();
    assert_eq!(error, InstallError::BeingReplaced);
}

/// The argument of the window an exchange opens means nothing without an exchange: somebody
/// gave it by hand, and no program waits for that window.
#[test]
fn a_window_nobody_waits_for_begins_like_every_other() {
    let home = Home::new("by-hand");
    let machine = FakeMachine::new(Window::Opens);
    let open = home.before("0.1.0", &arguments(&[AFTER_UPDATE]), &machine);
    assert!(
        matches!(
            open,
            Ok(Open::Now {
                in_use: Ok(_),
                note: None
            })
        ),
        "{open:?}"
    );
}

/// An update was cut short in the middle of the exchange. Whichever of the two windows is
/// started, the old one runs in the end and says what happened.
#[test]
fn a_window_after_a_power_cut_says_what_happened() {
    let home = Home::new("cut");
    let machine = FakeMachine::new(Window::Ends);
    let (prepared, in_use) = home.agreed(&machine);
    drop(in_use);
    let ready = home.scratch.files("");
    let (mut opened, mut handed_on) = (0, 0);
    for at in 1.. {
        // The folder as it was when everything lay ready.
        fs::remove_dir_all(home.scratch.folder()).unwrap();
        fs::create_dir_all(home.scratch.folder()).unwrap();
        for (path, content) in &ready {
            home.scratch.write(path, content);
        }
        let mut in_use = open_lock(&home);
        in_use.alone(SHORT).unwrap();
        let cut = cut_at(at, || {
            prepared.exchange(&in_use, &machine, SHORT).unwrap_err();
        });
        drop(in_use);
        if !cut {
            break;
        }
        let unfinished = ["journal.json", "back.json"]
            .iter()
            .any(|name| home.scratch.path("easylabs-update").join(name).exists());
        let own = window_version(&home);
        let note = unfinished.then(|| Note::of(&InstallError::Interrupted));
        machine.started.lock().unwrap().clear();
        match home.before(&own, &[], &machine).unwrap() {
            Open::Now {
                in_use: Ok(_),
                note: said,
            } => {
                opened += 1;
                assert_eq!(own, "0.1.0", "step {at}");
                assert_eq!(said, note, "step {at}");
                assert!(machine.started.lock().unwrap().is_empty(), "step {at}");
            }
            Open::Elsewhere => {
                handed_on += 1;
                assert_eq!(own, "0.2.0", "step {at}");
                let started = machine.started.lock().unwrap().clone();
                let old = "easylabs-gui 0.1.0".to_owned();
                assert_eq!(started, [(old, note.unwrap().arguments())], "step {at}");
            }
            other => panic!("step {at}: {other:?}"),
        }
        assert_eq!(home.files(), Release::new("0.1.0").folder(), "step {at}");
    }
    assert!(opened > 5 && handed_on > 1, "{opened} and {handed_on}");
}

/// What the lock of the folder is for a window that got a new version ready, without tidying
/// that version up as a new start would.
fn open_lock(home: &Home) -> InUse {
    // The new version is moved out of the way of the start, and back.
    let (new, aside) = (
        home.scratch.path("easylabs-update/new"),
        home.scratch.path("aside"),
    );
    fs::rename(&new, &aside).unwrap();
    let in_use = home.begun();
    fs::rename(&aside, &new).unwrap();
    in_use
}

fn window_version(home: &Home) -> String {
    let said = fs::read_to_string(home.installation.window()).unwrap();
    said.trim_end().rsplit(' ').next().unwrap().to_owned()
}

/// The exchange went back before the window it opened got here. The version of that window is gone,
/// and it must not run among the files of the old one.
#[test]
fn a_window_that_comes_after_the_way_back_hands_on_to_the_old_version() {
    let home = Home::new("too-late");
    let machine = FakeMachine::new(Window::Opens);
    let open = home
        .before("0.2.0", &arguments(&[AFTER_UPDATE]), &machine)
        .unwrap();
    assert!(matches!(open, Open::Elsewhere), "{open:?}");
    let old = "easylabs-gui 0.1.0".to_owned();
    assert_eq!(*machine.started.lock().unwrap(), [(old, arguments(&[]))]);
}

/// The window that is started after a failure shows the reason it was given.
#[test]
fn a_window_shows_the_note_it_was_started_with() {
    let home = Home::new("note");
    let why = InstallError::Held {
        path: "README.txt".to_owned(),
        detail: "somebody holds it".to_owned(),
    };
    let open = home
        .before("0.1.0", &told(&why), &FakeMachine::new(Window::Opens))
        .unwrap();
    let Open::Now {
        note: Some(note), ..
    } = open
    else {
        panic!("{open:?}");
    };
    assert_eq!(note, Note::of(&why));
}

// --- After the window ----------------------------------------------------------------------

#[test]
fn an_update_ends_the_old_program_and_opens_the_new_window() {
    let home = Home::new("done");
    let machine = FakeMachine::new(Window::Opens);
    let (prepared, in_use) = home.agreed(&machine);
    prepared.replace(in_use, &machine, SHORT).unwrap();
    assert_eq!(*machine.opened.lock().unwrap(), ["easylabs-gui 0.2.0"]);
    assert!(machine.started.lock().unwrap().is_empty());
    assert_eq!(home.files(), Release::new("0.2.0").folder());
}

/// A computer on which every window that is started begins at once, as the version its file is.
struct Beginning<'a> {
    fake: FakeMachine,
    home: &'a Home,
    began: Mutex<Vec<Result<Open, InstallError>>>,
}

impl Machine for Beginning<'_> {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.fake.free_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        self.fake.version(program, stop)
    }

    fn start(&self, program: &Path, given: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        let began = self
            .home
            .before(&window_version(self.home), given, &self.fake);
        self.began.lock().unwrap().push(began);
        self.fake.start(program, given)
    }
}

/// The window an exchange opens does not wait for the folder, which the old program has until
/// that window is open. If the update does not happen, the person has the old window again, and
/// it says why. That one can begin at once: the program that opens it holds nothing any more.
#[test]
fn an_update_that_fails_opens_the_old_window_with_the_reason() {
    let home = Home::new("failed");
    let machine = Beginning {
        fake: FakeMachine::new(Window::Ends),
        home: &home,
        began: Mutex::new(Vec::new()),
    };
    let (prepared, in_use) = home.agreed(&machine);
    prepared.replace(in_use, &machine, SHORT).unwrap();
    assert_eq!(*machine.fake.opened.lock().unwrap(), ["easylabs-gui 0.2.0"]);
    assert_eq!(home.files(), Release::new("0.1.0").folder());
    let started = machine.fake.started.lock().unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].0, "easylabs-gui 0.1.0");
    let began = machine.began.lock().unwrap();
    let [
        Ok(Open::Awaited),
        Ok(Open::Now {
            in_use: Ok(_),
            note: Some(note),
        }),
    ] = &began[..]
    else {
        panic!("{began:?}");
    };
    assert_eq!(note.code(), "EL-UPDATE-072");
}

/// A computer on which the new window cannot be drawn at first. Its program starts itself once
/// more, to draw it in another way, and stays for that start.
struct DrawsAnew {
    fake: FakeMachine,
    installation: Installation,
    /// Whether the window can be drawn in the other way.
    opens: bool,
}

impl Machine for DrawsAnew {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.fake.free_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        self.fake.version(program, stop)
    }

    fn start(&self, program: &Path, given: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        if given != [AFTER_UPDATE] {
            return self.fake.start(program, given);
        }
        let installation = self.installation.clone();
        let mut second = SecondStart {
            installation: installation.clone(),
            opens: self.opens,
            looks: 0,
        };
        let first = thread::spawn(move || installation.stay_for(&mut second));
        Ok(Box::new(FirstStart(first)))
    }
}

/// The program the exchange started. It has nothing to do but to stay.
struct FirstStart(JoinHandle<()>);

impl Opened for FirstStart {
    fn has_ended(&mut self) -> bool {
        self.0.is_finished()
    }

    fn end(&mut self) {
        panic!("the window was open in time, or its program ended by itself");
    }
}

/// The program that one started. It takes a while until its window is open, or until it gives up.
struct SecondStart {
    installation: Installation,
    opens: bool,
    looks: u32,
}

impl Opened for SecondStart {
    fn has_ended(&mut self) -> bool {
        self.looks += 1;
        let done = self.looks >= 5;
        if done && self.opens {
            self.installation.window_is_open().unwrap();
        }
        done && !self.opens
    }

    fn end(&mut self) {
        unreachable!("nobody but the system could end it");
    }
}

/// The old program sees only the window it started. If that one starts itself once more, because a
/// graphics driver fails, the update is not over: it counts as soon as the second one is open, and
/// goes back once that one has given up as well.
#[test]
fn a_window_that_has_to_be_drawn_in_another_way_still_counts() {
    for (opens, version) in [(true, "0.2.0"), (false, "0.1.0")] {
        let home = Home::new("draws-anew");
        let machine = DrawsAnew {
            fake: FakeMachine::new(Window::Opens),
            installation: home.installation.clone(),
            opens,
        };
        let (prepared, in_use) = home.agreed(&machine);
        prepared.replace(in_use, &machine, LONG).unwrap();
        assert_eq!(home.files(), Release::new(version).folder());
        let started = machine.fake.started.lock().unwrap();
        let codes: Vec<String> = started
            .iter()
            .filter_map(|(_, given)| Note::read(given))
            .map(|note| note.code().to_owned())
            .collect();
        let expected: &[&str] = if opens { &[] } else { &["EL-UPDATE-072"] };
        assert_eq!(codes, expected);
        assert_eq!(started.len(), expected.len(), "{started:?}");
    }
}

/// A computer that goes to sleep while the new window opens, for longer than anybody waits for
/// one.
struct FallsAsleep {
    fake: FakeMachine,
    installation: Installation,
}

impl Machine for FallsAsleep {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.fake.free_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        self.fake.version(program, stop)
    }

    fn start(&self, program: &Path, given: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        if given != [AFTER_UPDATE] {
            return self.fake.start(program, given);
        }
        Ok(Box::new(Awakes {
            installation: self.installation.clone(),
            is_awake: false,
        }))
    }
}

/// Its new window: the first look at it lasts as long as the computer sleeps, and then it opens.
struct Awakes {
    installation: Installation,
    is_awake: bool,
}

impl Opened for Awakes {
    fn has_ended(&mut self) -> bool {
        if self.is_awake {
            self.installation.window_is_open().unwrap();
        } else {
            thread::sleep(PATIENCE + SHORT);
            self.is_awake = true;
        }
        false
    }

    fn end(&mut self) {}
}

/// How long the old program waits for a window in the test about that computer.
const PATIENCE: Duration = Duration::from_millis(200);

/// The clock goes on while the computer sleeps, and the new window does not. It has all of its
/// time to open once the computer is awake again.
#[test]
fn a_computer_that_sleeps_takes_no_time_from_the_new_window() {
    let home = Home::new("falls-asleep");
    let machine = FallsAsleep {
        fake: FakeMachine::new(Window::Opens),
        installation: home.installation.clone(),
    };
    let (prepared, in_use) = home.agreed(&machine);
    prepared.replace(in_use, &machine, PATIENCE).unwrap();
    assert_eq!(home.files(), Release::new("0.2.0").folder());
    assert!(machine.fake.started.lock().unwrap().is_empty());
}

/// Nobody waits any more: the old program gave up and went back. Then the first start of the new
/// window ends as well, whatever the second one does.
#[test]
fn a_window_stays_for_another_start_only_as_long_as_somebody_waits() {
    struct Hangs;
    impl Opened for Hangs {
        fn has_ended(&mut self) -> bool {
            false
        }
        fn end(&mut self) {
            unreachable!("nobody but the system could end it");
        }
    }
    let home = Home::new("nobody-waits");
    home.installation.stay_for(&mut Hangs);
}

/// A command of an agent began after the new version was ready, and still runs.
#[test]
fn an_update_beside_another_program_does_not_happen() {
    let home = Home::new("beside");
    let machine = FakeMachine::new(Window::Opens);
    let (prepared, mut in_use) = home.agreed(&machine);
    in_use.shared().unwrap();
    let other = home.begun();
    assert_eq!(in_use.alone(SHORT), Err(InstallError::InUse));
    prepared.replace(in_use, &machine, SHORT).unwrap();
    assert!(machine.opened.lock().unwrap().is_empty());
    let old = "easylabs-gui 0.1.0".to_owned();
    assert_eq!(
        *machine.started.lock().unwrap(),
        [(old, told(&InstallError::InUse))]
    );
    assert_eq!(home.files(), Release::new("0.1.0").folder());
    drop(other);
}

/// Not even the old window starts again: then there is only the message without a window.
#[test]
fn an_old_window_that_does_not_open_again_is_told() {
    struct Nothing;
    impl Machine for Nothing {
        fn free_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
            Ok(1 << 40)
        }
        fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
            FakeMachine::new(Window::Ends).version(program, stop)
        }
        fn start(&self, _: &Path, _: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
            Err(std::io::ErrorKind::PermissionDenied.into())
        }
    }
    let home = Home::new("nothing-starts");
    let (prepared, in_use) = home.agreed(&Nothing);
    let error = prepared.replace(in_use, &Nothing, SHORT).unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-072");
    assert_eq!(home.files(), Release::new("0.1.0").folder());
}
