//! An update with programs that really run. The old window gets the new version from a server on
//! 127.0.0.1, exchanges the files while its own is in use, and opens the new window; that one
//! says that it is open, or does not. What the other tests play through in one process happens
//! here between programs: the system starts them, ends them, and locks their files.
//!
//! This test program plays all of them. Behind the end of its file each of them has a line that
//! says which version it is and what its window does when an update opens it. They follow the
//! same steps as the programs of EasyLabs and write down what they do.
//!
//! On a Mac they lie in one folder with a signature over everything in it, and the new version comes
//! in a disk image. The system makes and checks both here, and it is asked for them as in every
//! update. It refuses a program whose file was changed after it was signed, so the line that says
//! what a program plays has a file of its own there.
//!
//! So it has its own `main` and a small runner that reports like the standard one; the first
//! argument runs only the tests whose names contain it.

mod real_mac;
mod support;

use easylabs_components::{CancelSignal, library::HttpsTransport};
use easylabs_update::{
    AFTER_UPDATE, Begun, InUse, InstallError, Installation, LIST_FILE, Machine, Open, Releases,
    System, SystemClock, ThisMachine, Version, crash_points, package_settings,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
    time::{Duration, Instant},
};
use support::{
    Answer, Content, LoopbackServer, Release, Scratch, Tar, TestSignatures, Zip, files_below,
    sha256, source, statement_for,
};

/// The version a person has, and the one that is published.
const OLD: &str = "0.1.0";
const NEW: &str = "0.2.0";

/// The variables that say what the person at the window wants: with the port of the server they
/// want the newer version. The old program ends for good at the point of the second one,
/// written as `<point>/<at which time>`, and gives the new window the seconds of the third one.
const PORT: &str = "EASYLABS_TEST_PORT";
const CUT: &str = "EASYLABS_TEST_CUT";
const WAIT: &str = "EASYLABS_TEST_WAIT";

/// Says to a window that it is the second start of one that could not be drawn.
const SECOND: &str = "EASYLABS_TEST_SECOND";

/// Whether the programs lie in one folder that is exchanged as a whole.
const IS_MAC: bool = cfg!(target_os = "macos");

/// The folder of the programs, and beside it the file in which they write down what they do.
const FOLDER: &str = if IS_MAC { "EasyLabs.app" } else { "EasyLabs" };
const TOLD: &str = "told.txt";

/// The folder of the update, and what stays in it when nothing is left of one.
const UPDATE: &str = if IS_MAC {
    ".EasyLabs.app-update"
} else {
    "EasyLabs/easylabs-update"
};
const STAYS: &[&str] = if IS_MAC { &[] } else { &["use.lock"] };

/// How long a program waits for another one, and how long a test waits for anything.
const PATIENCE: Duration = Duration::from_secs(10);
const LONG: Duration = Duration::from_secs(90);
const PAUSE: Duration = Duration::from_millis(20);

/// The system the programs are for: the one they run on, where EasyLabs can replace itself.
fn system() -> System {
    System::here().unwrap_or(System::WINDOWS)
}

fn main() -> ExitCode {
    match Program::here() {
        Some(program) => program.play(),
        None => run_tests(),
    }
}

// --- The programs --------------------------------------------------------------------------

/// How the line behind the end of a program begins, and the most bytes such a line has.
const MARK: &str = "\nplays EasyLabs ";
const MARK_BYTES: i64 = 64;

/// The file with that line in the program of a Mac.
const PLAYS: &str = "Contents/Resources/plays.txt";

/// Which version the program `path` plays and how; `None` for the tests themselves.
fn line_of(path: &Path) -> Option<String> {
    if IS_MAC {
        return fs::read_to_string(path.ancestors().nth(3)?.join(PLAYS)).ok();
    }
    let mut file = File::open(path).unwrap();
    file.seek(SeekFrom::End(-MARK_BYTES)).unwrap();
    let mut end = Vec::new();
    file.read_to_end(&mut end).unwrap();
    let end = String::from_utf8_lossy(&end);
    let (_, line) = end.rsplit_once(MARK)?;
    Some(line.to_owned())
}

/// What a window does when an update opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nature {
    Opens,
    /// It ends before it is open.
    Ends,
    /// It neither opens nor ends.
    Hangs,
    /// It cannot be drawn. Its program starts once more, and that window opens.
    DrawsAnew,
}

/// A program of EasyLabs as this file plays it.
struct Program {
    name: String,
    version: Version,
    nature: Nature,
    installation: Installation,
    told: PathBuf,
}

impl Program {
    /// The program this file plays; `None` for the tests themselves.
    fn here() -> Option<Self> {
        let path = std::env::current_exe().unwrap();
        let line = line_of(&path)?;
        let (version, nature) = line.trim_end().split_once(' ').unwrap();
        let natures = [
            Nature::Opens,
            Nature::Ends,
            Nature::Hangs,
            Nature::DrawsAnew,
        ];
        let nature = natures.into_iter().find(|it| format!("{it:?}") == nature);
        // Where it lies itself, as every program of EasyLabs asks.
        let installation = Installation::here().unwrap();
        Some(Self {
            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
            version: Version::parse(version).unwrap(),
            nature: nature.unwrap(),
            told: installation.folder().with_file_name(TOLD),
            installation,
        })
    }

    /// The file of this test program as the one that plays `version`.
    fn file(this: &[u8], version: &str, nature: Nature) -> Vec<u8> {
        let mut file = this.to_vec();
        file.extend_from_slice(format!("{MARK}{version} {nature:?}\n").as_bytes());
        file
    }

    /// Writes down what it does, for the test to read.
    fn tell(&self, what: &str) {
        let mut told = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.told)
            .unwrap();
        // In one piece: another program may write as well.
        let line = format!("{} {what}\n", self.version);
        told.write_all(line.as_bytes()).unwrap();
    }

    fn play(&self) -> ExitCode {
        let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
        if arguments == ["--version"] {
            println!("{} {}", self.name, self.version);
            return ExitCode::SUCCESS;
        }
        let done = if self.name == "easylabs" {
            self.compute()
        } else {
            self.show(&arguments)
        };
        match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                self.tell(&format!("stops with {}", why.code()));
                ExitCode::FAILURE
            }
        }
    }

    /// The command line with a command that takes long.
    fn compute(&self) -> Result<(), InstallError> {
        if let Begun::Go { in_use, .. } = self.installation.begin(&self.version, PATIENCE)? {
            let _in_use = in_use?;
            self.tell("computes");
            thread::sleep(LONG);
        }
        Ok(())
    }

    /// The window from its start to its end.
    fn show(&self, arguments: &[OsString]) -> Result<(), InstallError> {
        let installation = &self.installation;
        match installation.before_window(&self.version, arguments, &ThisMachine, PATIENCE)? {
            Open::Now { in_use, note: None } => {
                self.tell("opens");
                self.update(in_use?)
            }
            Open::Now {
                note: Some(note), ..
            } => {
                self.tell(&format!("opens and says {}", note.code()));
                Ok(())
            }
            Open::Awaited => self.arrive(),
            Open::Elsewhere => Ok(()),
        }
    }

    /// What follows on "Update now", if the test wants that.
    fn update(&self, mut in_use: InUse) -> Result<(), InstallError> {
        let Ok(port) = std::env::var(PORT) else {
            return Ok(());
        };
        let port = port.parse().unwrap();
        let releases = Releases {
            source: &source(),
            transport: &HttpsTransport::loopback_for_tests(package_settings(), port),
            clock: &SystemClock,
            stop: &CancelSignal::new(),
        };
        let statement = releases.statement(
            &Version::parse(NEW).unwrap(),
            &self.version,
            self.installation.system(),
            &TestSignatures::OURS,
        )?;
        let prepared = self.installation.prepare(
            &mut in_use,
            &self.version,
            &statement,
            &releases,
            &ThisMachine,
            &mut |_| {},
        )?;
        self.tell(&format!("has {} ready", prepared.version()));
        // Its window is closed now.
        in_use.alone(PATIENCE)?;
        if let Ok(cut) = std::env::var(CUT) {
            let (point, time) = cut.split_once('/').unwrap();
            crash_points::end_program_at(point, time.parse().unwrap());
        }
        let wait = std::env::var(WAIT).map_or(60, |seconds| seconds.parse().unwrap());
        prepared.replace(in_use, &ThisMachine, Duration::from_secs(wait))
    }

    /// The window an update opened.
    fn arrive(&self) -> Result<(), InstallError> {
        match self.nature {
            Nature::Opens => {}
            Nature::Ends => {
                self.tell("ends before it is open");
                return Ok(());
            }
            Nature::Hangs => {
                self.tell("hangs");
                thread::sleep(LONG);
                return Ok(());
            }
            Nature::DrawsAnew if std::env::var_os(SECOND).is_some() => {}
            Nature::DrawsAnew => {
                self.tell("starts once more");
                let mut second = Command::new(self.installation.window());
                second.arg(AFTER_UPDATE).env(SECOND, "1");
                self.installation.stay_for(&mut second.spawn().unwrap());
                return Ok(());
            }
        }
        self.installation.window_is_open()?;
        self.tell("is open");
        match self.installation.begin_after_exchange(&self.version)? {
            Begun::Go { in_use, .. } => {
                let _in_use = in_use?;
                self.tell("goes on");
            }
            Begun::Again { .. } => self.tell("does not count"),
        }
        Ok(())
    }
}

// --- The tests -----------------------------------------------------------------------------

/// What a person has, and what is published: a folder with [`OLD`], and a server with the
/// release of [`NEW`].
struct Stage {
    scratch: Scratch,
    installation: Installation,
    server: LoopbackServer,
    /// The files of the two versions with their checksums.
    old: BTreeMap<String, String>,
    new: BTreeMap<String, String>,
    /// How many lines of what the programs wrote down were looked at.
    seen: Cell<usize>,
}

impl Stage {
    /// The window of the new version does what `nature` says when the update opens it.
    fn new(test: &str, nature: Nature) -> Self {
        // Beside the test program: programs may be started there.
        let scratch = Scratch::below(Path::new(env!("CARGO_TARGET_TMPDIR")), test);
        let this = fs::read(std::env::current_exe().unwrap()).unwrap();
        let old = files_of(&scratch, &this, OLD, Nature::Opens);
        for (path, content) in &old {
            let file = scratch.write(&format!("{FOLDER}/{path}"), content);
            if system().programs().contains(&path.as_str()) {
                let_it_start(&file);
            }
        }
        let new = files_of(&scratch, &this, NEW, nature);
        let package = package_of(&scratch, NEW, &new);
        let signed = statement_for(system().name(), NEW, &package);
        Self {
            installation: Installation::new(&scratch.path(FOLDER), system()),
            scratch,
            server: LoopbackServer::start(move |request, _| {
                answer(&request.line, &signed, &package)
            }),
            old: checksums(&old),
            new: checksums(&new),
            seen: Cell::new(0),
        }
    }

    /// Starts the window that is there now, as a double click does, and waits until its program
    /// has ended. Returns its exit code. The person wants what the variables `wishes` say.
    fn open(&self, wishes: &[(&str, &str)]) -> Option<i32> {
        let mut command = Command::new(self.installation.window());
        for name in [PORT, CUT, WAIT] {
            command.env_remove(name);
        }
        for (name, value) in wishes {
            command.env(name, value);
        }
        command.status().unwrap().code()
    }

    /// The same for a person who wants the newer version.
    fn update(&self, wishes: &[(&str, &str)]) -> Option<i32> {
        let port = self.server.port().to_string();
        let mut all = vec![(PORT, port.as_str())];
        all.extend_from_slice(wishes);
        self.open(&all)
    }

    /// The version of the window that is there now, as it says itself.
    fn window(&self) -> String {
        let mut command = Command::new(self.installation.window());
        let said = command.arg("--version").output().unwrap().stdout;
        String::from_utf8(said).unwrap().trim_end().to_owned()
    }

    /// Waits until the programs have written down `lines`, and looks at what comes after them the
    /// next time.
    #[track_caller]
    fn expect(&self, lines: &[&str]) {
        let started = Instant::now();
        loop {
            let told = fs::read_to_string(self.scratch.path(TOLD)).unwrap_or_default();
            let told: Vec<&str> = told.lines().skip(self.seen.get()).collect();
            if told.starts_with(lines) {
                self.seen.set(self.seen.get() + lines.len());
                return;
            }
            let is_late = started.elapsed() >= LONG;
            assert!(!is_late, "the programs did {told:#?}, not {lines:#?}");
            thread::sleep(PAUSE);
        }
    }

    /// Waits until the last program has let go of the folder.
    #[track_caller]
    fn nobody_runs(&self) {
        let started = Instant::now();
        let place = if IS_MAC {
            self.installation.folder().join(system().list_file())
        } else {
            self.scratch.path(UPDATE).join("use.lock")
        };
        loop {
            // Another file each time: on a Mac a program takes its lock along to another place.
            let lock = File::open(&place).unwrap();
            if lock.try_lock().is_ok() {
                lock.unlock().unwrap();
                return;
            }
            assert!(started.elapsed() < LONG, "a program still runs");
            thread::sleep(PAUSE);
        }
    }

    /// From now on EasyLabs opens as `version` like on any other day: every file is as `files`
    /// says, and nothing of the update is left but its lock, which a Mac does not have.
    #[track_caller]
    fn is(&self, version: &str, files: &BTreeMap<String, String>) {
        // The system may hold the file of a program for a moment after its end. What does not go
        // at one start goes at a later one.
        let mut left = Vec::new();
        for _ in 0..20 {
            self.nobody_runs();
            assert_eq!(self.open(&[]), Some(0));
            self.expect(&[&format!("{version} opens")]);
            self.nobody_runs();
            let there = files_below(&self.scratch.path(UPDATE));
            left = there.into_keys().collect();
            if left.len() == STAYS.len() {
                break;
            }
            thread::sleep(PAUSE);
        }
        assert_eq!(left, STAYS);
        assert_eq!(self.scratch.path(UPDATE).exists(), !IS_MAC);
        let mut there = checksums(&files_below(self.installation.folder()));
        there.remove("easylabs-update/use.lock");
        assert_eq!(&there, files);
        if IS_MAC {
            ThisMachine.check_seal(self.installation.folder()).unwrap();
        }
        let told = fs::read_to_string(self.scratch.path(TOLD)).unwrap();
        assert_eq!(told.lines().count(), self.seen.get(), "{told}");
    }
}

impl Drop for Stage {
    /// The system lets go of the file of a program a moment after it has ended.
    fn drop(&mut self) {
        for _ in 0..100 {
            if fs::remove_dir_all(self.scratch.folder()).is_ok() {
                return;
            }
            thread::sleep(PAUSE);
        }
    }
}

/// Every file of `version`, whose programs are `this` one and whose window behaves like `nature`. On
/// a Mac they are put together in a folder of `scratch`, from which the package is made.
fn files_of(
    scratch: &Scratch,
    this: &[u8],
    version: &str,
    nature: Nature,
) -> BTreeMap<String, Vec<u8>> {
    if IS_MAC {
        let line = format!("{version} {nature:?}\n");
        let said = format!("Read me, {version}\n");
        let files = [
            (PLAYS, line.as_str()),
            ("Contents/Resources/LICENSE", "MIT\n"),
            ("Contents/Resources/README.txt", said.as_str()),
        ];
        let place = scratch.path(&format!("made/{version}"));
        return files_below(&real_mac::app(&place, version, this, &files));
    }
    let mut release = Release::of(system(), version);
    for program in system().programs() {
        let file = Program::file(this, version, nature);
        release.files.insert(program.to_owned(), file);
    }
    release.folder()
}

/// The package of `version` with `files`, every one of them as it is: packing whole programs takes
/// long here.
fn package_of(scratch: &Scratch, version: &str, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    if IS_MAC {
        let place = scratch.path(&format!("made/{version}"));
        return real_mac::image(&place, &scratch.path(&format!("made/{version}.dmg")));
    }
    let list = files[LIST_FILE].as_slice();
    let others: Vec<Content<'_>> = files
        .iter()
        .filter(|(path, _)| *path != LIST_FILE)
        .map(|(path, content)| (path.as_str(), content.as_slice()))
        .collect();
    if system() == System::LINUX {
        let mut tar = Tar::default();
        tar.folder("EasyLabs/");
        tar.file("EasyLabs/easylabs-files.json", list);
        tar.files(&others);
        return tar.finish_as_it_is();
    }
    let mut zip = Zip::default();
    for (path, content) in others {
        zip.store(&format!("EasyLabs/{path}"), content);
    }
    zip.store("EasyLabs/easylabs-files.json", list);
    zip.finish()
}

/// Answers the request `line` as GitHub does, which keeps the files of a release on a host of
/// their own.
fn answer(line: &str, signed: &[u8], package: &[u8]) -> Answer {
    let path = line.split(' ').nth(1).unwrap();
    let (_, name) = path.rsplit_once('/').unwrap();
    if path.starts_with("/releases.example/") {
        let place = format!("https://files.githubusercontent.com/{name}");
        return Answer::Full {
            status: 302,
            headers: vec![("Location".to_owned(), place)],
            body: Vec::new(),
        };
    }
    Answer::ok(if name.ends_with(".signed") {
        signed
    } else {
        package
    })
}

/// `files` with the checksum of each: whole programs are too much to show when they differ.
fn checksums(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    let files = files.iter();
    files
        .map(|(path, content)| (path.clone(), sha256(content)))
        .collect()
}

/// Gives the program `file` the right to be started, which it needs on Unix.
#[cfg(unix)]
fn let_it_start(file: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn let_it_start(_file: &Path) {}

/// Steps of an exchange before which the old version is still the one that lies there.
const IN_THE_MIDDLE: &[&str] = if IS_MAC {
    &["exchanging the programs/1"]
} else {
    &[
        "putting a file of the new version in its place/1",
        "putting a file of the new version in its place/4",
    ]
};

/// The old version until the exchange.
const TO_THE_EXCHANGE: [&str; 2] = ["0.1.0 opens", "0.1.0 has 0.2.0 ready"];

/// The old window puts the new version in the place of its own file while it runs, and ends once
/// the new window is open. From then on that is the version there is.
fn a_running_program_puts_the_new_version_in_its_own_place() {
    let stage = Stage::new("one-click", Nature::Opens);
    assert_eq!(stage.update(&[]), Some(0));
    stage.expect(&TO_THE_EXCHANGE);
    stage.expect(&["0.2.0 is open", "0.2.0 goes on"]);
    stage.is(NEW, &stage.new);
}

/// The driver of a graphics card can fail while the new window opens. The program starts itself
/// once more then, and the old one waits for that window.
fn a_new_window_that_starts_once_more_counts() {
    let stage = Stage::new("draws-anew", Nature::DrawsAnew);
    assert_eq!(stage.update(&[]), Some(0));
    stage.expect(&TO_THE_EXCHANGE);
    stage.expect(&["0.2.0 starts once more", "0.2.0 is open", "0.2.0 goes on"]);
    stage.is(NEW, &stage.new);
}

/// A new window that ends too early, or never opens, is no version anybody has to live with.
fn without_the_new_window_the_old_version_opens_again() {
    for (nature, said) in [
        (Nature::Ends, "0.2.0 ends before it is open"),
        (Nature::Hangs, "0.2.0 hangs"),
    ] {
        let stage = Stage::new("no-window", nature);
        assert_eq!(stage.update(&[(WAIT, "10")]), Some(0), "{nature:?}");
        stage.expect(&TO_THE_EXCHANGE);
        stage.expect(&[said, "0.1.0 opens and says EL-UPDATE-072"]);
        stage.is(OLD, &stage.old);
    }
}

/// The old program dies in the middle, as it does when the power goes. Whichever program lies
/// there then, a double click on it brings the old version back whole.
fn a_program_that_dies_in_the_exchange_leaves_the_old_version() {
    const BACK: &str = "0.1.0 opens and says EL-UPDATE-080";
    let in_the_middle = IN_THE_MIDDLE.iter().map(|cut| (*cut, OLD, BACK));
    for (cut, there, then) in [("writing the journal/1", OLD, "0.1.0 opens")]
        .into_iter()
        .chain(in_the_middle)
        .chain([("opening the new window/1", NEW, BACK)])
    {
        let stage = Stage::new("dies", Nature::Opens);
        assert_eq!(stage.update(&[(CUT, cut)]), Some(crash_points::ENDED));
        stage.expect(&TO_THE_EXCHANGE);
        assert_eq!(stage.window(), format!("easylabs-gui {there}"), "{cut}");
        assert_eq!(stage.open(&[]), Some(0), "{cut}");
        stage.expect(&[then]);
        stage.is(OLD, &stage.old);
    }
}

/// Once the new window was open its version counts, also if the old program dies before it has
/// taken note of that.
fn a_program_that_dies_after_the_new_window_is_open_leaves_the_new_version() {
    let stage = Stage::new("dies-late", Nature::Opens);
    let cut = [(CUT, "ending the exchange/1")];
    assert_eq!(stage.update(&cut), Some(crash_points::ENDED));
    stage.expect(&TO_THE_EXCHANGE);
    stage.expect(&["0.2.0 is open", "0.2.0 goes on"]);
    stage.is(NEW, &stage.new);
}

/// A command that computes keeps the update away for as long as it runs. The system ends its
/// lock with it, however it ends.
fn a_command_keeps_the_update_away_until_it_is_gone() {
    let stage = Stage::new("command", Nature::Opens);
    let mut command = Command::new(stage.installation.command_line());
    let mut command = command.spawn().unwrap();
    stage.expect(&["0.1.0 computes"]);
    assert_eq!(stage.update(&[]), Some(1));
    stage.expect(&["0.1.0 opens", "0.1.0 stops with EL-UPDATE-071"]);
    command.kill().unwrap();
    command.wait().unwrap();
    assert_eq!(stage.update(&[]), Some(0));
    stage.expect(&TO_THE_EXCHANGE);
    stage.expect(&["0.2.0 is open", "0.2.0 goes on"]);
    stage.is(NEW, &stage.new);
}

const TESTS: [(&str, fn()); 6] = [
    (
        "a_running_program_puts_the_new_version_in_its_own_place",
        a_running_program_puts_the_new_version_in_its_own_place,
    ),
    (
        "a_new_window_that_starts_once_more_counts",
        a_new_window_that_starts_once_more_counts,
    ),
    (
        "without_the_new_window_the_old_version_opens_again",
        without_the_new_window_the_old_version_opens_again,
    ),
    (
        "a_program_that_dies_in_the_exchange_leaves_the_old_version",
        a_program_that_dies_in_the_exchange_leaves_the_old_version,
    ),
    (
        "a_program_that_dies_after_the_new_window_is_open_leaves_the_new_version",
        a_program_that_dies_after_the_new_window_is_open_leaves_the_new_version,
    ),
    (
        "a_command_keeps_the_update_away_until_it_is_gone",
        a_command_keeps_the_update_away_until_it_is_gone,
    ),
];

/// Runs the tests one after the other: beside each other they would hold up the programs whose
/// time is measured.
fn run_tests() -> ExitCode {
    let filter = std::env::args().skip(1).find(|it| !it.starts_with('-'));
    let filter = filter.unwrap_or_default();
    // Where EasyLabs cannot replace itself there is nothing to play.
    let chosen: Vec<_> = TESTS
        .into_iter()
        .filter(|(name, _)| name.contains(&filter) && System::here().is_some())
        .collect();
    println!("\nrunning {} tests", chosen.len());
    let started = Instant::now();
    let mut failed = 0;
    for (name, test) in &chosen {
        let passed = std::panic::catch_unwind(*test).is_ok();
        println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
        failed += usize::from(!passed);
    }
    println!(
        "\ntest result: {}. {} passed; {failed} failed; 0 ignored; 0 measured; {} filtered out; finished in {:.2}s\n",
        if failed == 0 { "ok" } else { "FAILED" },
        chosen.len() - failed,
        TESTS.len() - chosen.len(),
        started.elapsed().as_secs_f64()
    );
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
