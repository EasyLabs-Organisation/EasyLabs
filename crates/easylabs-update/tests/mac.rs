//! An update on a Mac, from the click to the new window. The program is one folder there, with a
//! seal over everything in it, so a new version takes its place as a whole.
//!
//! What only the system of a Mac can do a computer of the tests plays: it opens the disk image and
//! says whether the seal is whole. Everything else is real, also the step in which the two programs
//! take each other's place. Linux has that step as well, so these tests run there, too.
#![cfg(any(target_os = "macos", target_os = "linux"))]

mod mac_support;
mod power_cut;
mod support;

use easylabs_components::CancelSignal;
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_update::{
    Begun, Failed, InUse, InstallError, Installation, Prepared, Progress, Releases, Statement,
    System, SystemClock, UpdateError, Version,
};
use mac_support::{APP, App, FakeMac, Image, LICENCE, LIST, Part, SEAL, WINDOW, check_seal};
use power_cut::cut_at;
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::Path,
    time::Duration,
};
use support::{MemoryTransport, Reply, Scratch, Window, address, files_below, source};

const SHORT: Duration = Duration::from_millis(60);

/// The folder a person keeps programs in, and the one of an update in it.
const PLACE: &str = "Applications";
const UPDATE: &str = "Applications/.EasyLabs.app-update";

const OLD: &str = "0.1.0";
const NEW: &str = "0.2.0";

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A folder for programs with the version 0.1.0 and a file of the person beside it.
struct Home {
    scratch: Scratch,
    installation: Installation,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::in_memory(test);
        let app = scratch.path(&format!("{PLACE}/{APP}"));
        let home = Self {
            scratch,
            installation: Installation::new(&app, System::MACOS),
        };
        home.begin_anew();
        home
    }

    /// Puts everything back as it was before the first update.
    fn begin_anew(&self) {
        let _ = fs::remove_dir_all(self.scratch.path(PLACE));
        self.put(&App::new(OLD));
        self.write("my notes.txt", "mine");
    }

    /// Puts `app` in its place, as a person does who draws it out of its disk image.
    fn put(&self, app: &App) {
        let _ = fs::remove_dir_all(self.app());
        for (path, content) in app.folder() {
            let file = self
                .scratch
                .write(&format!("{PLACE}/{APP}/{path}"), &content);
            let rights = if is_program(&path) { 0o755 } else { 0o644 };
            fs::set_permissions(&file, fs::Permissions::from_mode(rights)).unwrap();
        }
    }

    fn write(&self, path: &str, content: &str) {
        self.scratch
            .write(&format!("{PLACE}/{path}"), content.as_bytes());
    }

    /// The program in its place.
    fn app(&self) -> &Path {
        self.installation.folder()
    }

    /// The version the window in that place says it is.
    fn window(&self) -> String {
        let said = fs::read_to_string(self.installation.window()).unwrap();
        let own = said.trim_end().strip_prefix("easylabs-gui ").unwrap();
        own.to_owned()
    }

    fn begin(&self, own: &str) -> InUse {
        match self.installation.begin(&version(own), SHORT).unwrap() {
            Begun::Go {
                in_use: Ok(in_use), ..
            } => in_use,
            other => panic!("it did not begin: {other:?}"),
        }
    }

    /// Gets the version of `statement` ready, whose package is answered with `image`.
    fn prepare(
        &self,
        statement: &Statement,
        image: Vec<u8>,
        machine: &FakeMac,
        stop: &CancelSignal,
        told: &mut dyn FnMut(Progress),
    ) -> Result<(InUse, Prepared), InstallError> {
        let transport = MemoryTransport::new(move |request, _| {
            let asked = address(request);
            assert!(
                asked.ends_with("/EasyLabs-0.2.0-macos-arm64.dmg"),
                "{asked}"
            );
            Reply::ok(image.clone())
        });
        let releases = Releases {
            source: &source(),
            transport: &transport,
            clock: &SystemClock,
            stop,
        };
        let mut in_use = self.begin(OLD);
        let current = version(OLD);
        let prepared = self.installation.prepare(
            &mut in_use,
            &current,
            statement,
            &releases,
            machine,
            told,
        )?;
        Ok((in_use, prepared))
    }

    /// The same for `new` in the disk image `image`.
    fn ready(
        &self,
        new: &App,
        image: &Image,
        machine: &FakeMac,
    ) -> Result<(InUse, Prepared), InstallError> {
        let image = image.bytes();
        let statement = new.statement_for(&image);
        let stop = CancelSignal::new();
        self.prepare(&statement, image, machine, &stop, &mut |_| {})
    }

    /// All of an update to 0.2.0, from the click to the new window.
    fn update(&self, machine: &FakeMac) -> Result<(), Box<Failed>> {
        let new = App::new(NEW);
        let (mut in_use, prepared) = self.ready(&new, &new.image(), machine).unwrap();
        in_use.alone(SHORT).unwrap();
        prepared.exchange(&in_use, machine, SHORT)
    }

    /// Cuts an update to 0.2.0 short when the new program is in its place and its window is not open.
    fn cut_before_the_new_window(&self) {
        for at in 1.. {
            self.begin_anew();
            let machine = FakeMac::new(Window::Opens);
            assert!(
                cut_at(at, || self.update(&machine).unwrap()),
                "it came to its end"
            );
            if self.window() == NEW {
                return;
            }
        }
    }

    /// Starts the window whose file is there, and again if it says so. Returns its version.
    fn start(&self) -> String {
        for _ in 0..2 {
            let own = self.window();
            let begun = self.installation.begin(&version(&own), SHORT).unwrap();
            if let Begun::Go { .. } = begun {
                return own;
            }
        }
        panic!("it wants to start again and again");
    }

    /// What lies in the folder for programs, hidden or not.
    fn beside(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.scratch.path(PLACE))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// `app` is in its place with every file it has and no other, its seal is whole, exactly its
    /// programs can be started, and nothing else but the file of the person is there.
    #[track_caller]
    fn is(&self, app: &App) {
        assert_eq!(self.beside(), [APP, "my notes.txt"]);
        let (found, wanted) = (files_below(self.app()), app.folder());
        let names = |files: &std::collections::BTreeMap<String, Vec<u8>>| {
            files.keys().cloned().collect::<Vec<_>>()
        };
        assert_eq!(names(&found), names(&wanted));
        assert!(found == wanted, "a file is another one");
        check_seal(self.app()).unwrap();
        for path in wanted.keys() {
            let rights = fs::metadata(self.app().join(path)).unwrap().permissions();
            assert_eq!(rights.mode() & 0o111 != 0, is_program(path), "{path}");
        }
    }
}

fn is_program(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap();
    ["easylabs", "easylabs-gui", "easylabs-worker"].contains(&name)
}

/// Whether this account may do everything, whatever the rights of a folder say.
fn is_superuser(scratch: &Scratch) -> bool {
    fs::metadata(scratch.folder()).unwrap().uid() == 0
}

// --- The way to the new version ------------------------------------------------------------

#[test]
fn a_click_puts_the_whole_new_program_in_the_place_of_the_old_one() {
    let home = Home::new("mac-click");
    let machine = FakeMac::new(Window::Opens);
    home.update(&machine).unwrap();
    let opened = machine.machine.opened.lock().unwrap().clone();
    assert_eq!(opened, ["easylabs-gui 0.2.0"]);
    assert_eq!(home.start(), NEW);
    home.is(&App::new(NEW));
    // The seal of the new program is looked at when it comes out of its image, before it takes its
    // place and in that place.
    let asked = machine.asked();
    let wanted = ["open", "close", "check in new", "check in new"];
    assert_eq!(asked[..4], wanted, "{asked:?}");
    assert_eq!(asked[4..], ["check in Applications"], "{asked:?}");
}

#[test]
fn it_tells_how_far_it_is_with_every_file_of_the_program() {
    let home = Home::new("mac-told");
    let new = App::new(NEW);
    let image = new.image().bytes();
    let statement = new.statement_for(&image);
    let machine = FakeMac::new(Window::Opens);
    let mut told = Vec::new();
    let ready = home.prepare(
        &statement,
        image,
        &machine,
        &CancelSignal::new(),
        &mut |progress| told.push(progress),
    );
    drop(ready.unwrap());
    let whole: usize = new.folder().values().map(Vec::len).sum();
    let whole = whole as u64;
    let unpacking = |done| Progress::Unpacking { done, total: whole };
    assert!(told.contains(&unpacking(0)), "{told:?}");
    assert!(told.contains(&unpacking(whole)), "{told:?}");
}

/// The person calls it what they like, and it keeps that name.
#[test]
fn a_program_with_another_name_keeps_it() {
    let home = Home::new("mac-name");
    let renamed = home.scratch.path("Applications/Mein EasyLabs é.app");
    fs::rename(home.app(), &renamed).unwrap();
    let home = Home {
        installation: Installation::new(&renamed, System::MACOS),
        scratch: home.scratch,
    };
    home.update(&FakeMac::new(Window::Opens)).unwrap();
    assert_eq!(home.start(), NEW);
    assert_eq!(home.beside(), ["Mein EasyLabs é.app", "my notes.txt"]);
    assert!(files_below(home.app()) == App::new(NEW).folder());
}

// --- What can stand against it -------------------------------------------------------------

#[test]
fn a_window_that_does_not_open_brings_the_old_program_back() {
    for window in [Window::Ends, Window::Hangs, Window::IsNotStarted] {
        let home = Home::new("mac-back");
        let failed = home.update(&FakeMac::new(window)).unwrap_err();
        assert_eq!(failed.why.code(), "EL-UPDATE-072", "{window:?}");
        // The person knows the program by its name, not by its place in the folder.
        let (name, program) = failed.why.fields().swap_remove(0);
        assert_eq!((name, &*program), ("program", "easylabs-gui"));
        assert_eq!(failed.back, Ok(()), "{window:?}");
        assert_eq!(home.window(), OLD, "{window:?}");
        assert_eq!(home.start(), OLD, "{window:?}");
        home.is(&App::new(OLD));
    }
}

/// Only what is known to be ours is given to the system to open.
#[test]
fn nobody_opens_an_image_that_is_not_the_signed_one() {
    let home = Home::new("mac-other-image");
    let new = App::new(NEW);
    let signed = new.statement_for(&new.image().bytes());
    let other = App::new(NEW).with(LICENCE, "TIM\n").image().bytes();
    assert_eq!(
        other.len() as u64,
        signed.bytes,
        "it differs in its content only"
    );
    let machine = FakeMac::new(Window::Opens);
    let refused = home.prepare(&signed, other, &machine, &CancelSignal::new(), &mut |_| {});
    assert_eq!(refused.unwrap_err(), InstallError::OtherFile);
    assert!(machine.asked().is_empty(), "{:?}", machine.asked());
    assert_eq!(home.start(), OLD);
    home.is(&App::new(OLD));
}

#[test]
fn an_image_with_anything_but_the_files_of_its_list_is_refused() {
    let home = Home::new("mac-image");
    let new = App::new(NEW);
    let image = new.image();
    let at = |path: &str| format!("{APP}/{path}");
    let fonts = at("Contents/Resources/assets");
    let nothing = || Image::default().with("README.txt", Part::File, "Read me\n");
    let refused = [
        (
            "a link",
            image.clone().with(&at(LICENCE), Part::Link, "/etc/hosts"),
        ),
        (
            "a link to a folder",
            image.clone().with(&fonts, Part::Link, "/usr"),
        ),
        (
            "a file too many",
            image
                .clone()
                .with(&at("Contents/Resources/more"), Part::File, "more"),
        ),
        (
            "a file beside",
            image.clone().with(&at("more"), Part::File, "more"),
        ),
        (
            "a folder too many",
            image
                .clone()
                .with(&at("Contents/Resources/empty"), Part::Folder, ""),
        ),
        ("a file too few", image.clone().without(&at(LICENCE))),
        (
            "another file",
            image.clone().with(&at(LICENCE), Part::File, "TIM\n"),
        ),
        (
            "a longer file",
            image.clone().with(&at(LICENCE), Part::File, "MIT\n\n"),
        ),
        ("no window", image.clone().without(&at(WINDOW))),
        ("no seal", image.clone().without(&at(SEAL))),
        // The list says nothing about these two; the seal does.
        (
            "another window",
            image
                .clone()
                .with(&at(WINDOW), Part::File, "easylabs-gui 0.2.0 \n"),
        ),
        (
            "another seal",
            image.clone().with(&at(SEAL), Part::File, "seal"),
        ),
        ("no list", image.clone().without(&at(LIST))),
        (
            "a list that is none",
            image.clone().with(&at(LIST), Part::File, "{}"),
        ),
        (
            "a folder for a list",
            image.clone().with(&at(LIST), Part::Folder, ""),
        ),
        ("no program", nothing()),
        (
            "a file for a program",
            nothing().with(APP, Part::File, "program"),
        ),
        (
            "a link for a program",
            nothing().with(APP, Part::Link, "/Applications/EasyLabs.app"),
        ),
    ];
    for (what, image) in refused {
        let machine = FakeMac::new(Window::Opens);
        let error = home.ready(&new, &image, &machine).unwrap_err();
        assert_eq!(error.code(), "EL-UPDATE-063", "{what}: {error}");
        assert_eq!(machine.asked()[..2], ["open", "close"], "{what}");
        // Nothing of it stays, also before the next start.
        home.is(&App::new(OLD));
    }
    // Without a fault the same image is taken.
    home.ready(&new, &image, &FakeMac::new(Window::Opens))
        .unwrap();
}

#[test]
fn an_image_of_another_release_is_refused() {
    let home = Home::new("mac-release");
    let new = App::new(NEW);
    let list = format!("{APP}/{LIST}");
    let of_linux = new.list().replace("macos-arm64", "linux-x86_64");
    for image in [
        App::new("0.3.0").image(),
        new.image().with(&list, Part::File, &of_linux),
    ] {
        let machine = FakeMac::new(Window::Opens);
        let error = home.ready(&new, &image, &machine).unwrap_err();
        assert_eq!(error, InstallError::OtherRelease);
        home.is(&App::new(OLD));
    }
}

#[test]
fn an_image_the_system_does_not_open_says_why() {
    let home = Home::new("mac-closed");
    let new = App::new(NEW);
    let machine = FakeMac {
        refuses: Some("hdiutil: attach failed - image not recognized"),
        ..FakeMac::new(Window::Opens)
    };
    let error = home.ready(&new, &new.image(), &machine).unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-064");
    assert!(
        error.to_string().contains("image not recognized"),
        "{error}"
    );
    // It may have opened just when nobody waited for it any more.
    assert_eq!(machine.asked(), ["open", "close"]);
    home.is(&App::new(OLD));
}

#[test]
fn a_program_that_answers_with_another_version_is_refused() {
    let home = Home::new("mac-answers");
    let new = App::new(NEW).with("Contents/MacOS/easylabs", "easylabs 0.1.9\n");
    let machine = FakeMac::new(Window::Opens);
    let error = home.ready(&new, &new.image(), &machine).unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-072", "{error}");
    assert_eq!(error.fields()[0], ("program", "easylabs".to_owned()));
    home.is(&App::new(OLD));
}

#[test]
fn a_stop_while_the_program_is_copied_leaves_nothing_of_it() {
    let home = Home::new("mac-stop");
    let new = App::new(NEW);
    let image = new.image().bytes();
    let statement = new.statement_for(&image);
    let machine = FakeMac::new(Window::Opens);
    let stop = CancelSignal::new();
    let refused = home.prepare(&statement, image, &machine, &stop, &mut |progress| {
        if let Progress::Unpacking { done, .. } = progress
            && done > 0
        {
            stop.cancel();
        }
    });
    let error = refused.unwrap_err();
    assert_eq!(error, InstallError::Net(UpdateError::Cancelled));
    assert_eq!(machine.asked(), ["open", "close"]);
    home.is(&App::new(OLD));
}

/// An update that was cut short may have left its image open, and nothing can be tidied up then.
#[test]
fn an_image_that_was_left_open_is_closed_first() {
    let home = Home::new("mac-left-open");
    let mut in_use = home.begin(OLD);
    // What a start could not remove.
    home.scratch
        .write(&format!("{UPDATE}/image/README.txt"), b"old");
    let new = App::new(NEW);
    let machine = FakeMac::new(Window::Opens);
    let stop = CancelSignal::new();
    let image = new.image().bytes();
    let statement = new.statement_for(&image);
    let transport = MemoryTransport::always(image);
    let releases = Releases {
        source: &source(),
        transport: &transport,
        clock: &SystemClock,
        stop: &stop,
    };
    let current = version(OLD);
    let prepared = home.installation.prepare(
        &mut in_use,
        &current,
        &statement,
        &releases,
        &machine,
        &mut |_| {},
    );
    prepared.unwrap();
    assert_eq!(machine.asked(), ["close", "open", "close", "check in new"]);
}

// --- Places where it cannot replace itself -------------------------------------------------

/// Without a click on "Update" nothing is written beside the program: a Mac asks the person before a
/// program may write into some folders.
#[test]
fn a_start_leaves_nothing_beside_the_program() {
    let home = Home::new("mac-start");
    let in_use = home.begin(OLD);
    assert!(in_use.hindrance().is_none());
    home.is(&App::new(OLD));
    drop(in_use);
    home.is(&App::new(OLD));
}

#[test]
fn from_a_place_of_the_system_it_says_where_it_belongs() {
    let home = Home::new("mac-moved");
    let place = home.scratch.path("T/AppTranslocation/2F9A/d");
    fs::create_dir_all(&place).unwrap();
    let app = place.join(APP);
    fs::rename(home.app(), &app).unwrap();
    let installation = Installation::new(&app, System::MACOS);
    let begun = installation.begin(&version(OLD), SHORT).unwrap();
    let Begun::Go { in_use, .. } = begun else {
        panic!("{begun:?}");
    };
    let mut in_use = in_use.unwrap();
    assert_eq!(in_use.hindrance(), Some(&InstallError::NotInPlace));
    // It runs all the same, and keeps an update of somebody else away.
    assert!(!in_use.is_alone());
    assert_eq!(in_use.alone(SHORT), Err(InstallError::NotInPlace));
}

#[test]
fn without_the_right_to_write_it_says_so_before_anything_is_loaded() {
    for (what, closed) in [("around", PLACE), ("itself", "Applications/EasyLabs.app")] {
        let home = Home::new("mac-rights");
        if is_superuser(&home.scratch) {
            return;
        }
        let closed = home.scratch.path(closed);
        let set = |rights| fs::set_permissions(&closed, fs::Permissions::from_mode(rights));
        set(0o555).unwrap();
        let begun = home.installation.begin(&version(OLD), SHORT);
        set(0o755).unwrap();
        let Ok(Begun::Go { in_use, .. }) = begun else {
            panic!("{what}: {begun:?}");
        };
        let in_use = in_use.unwrap();
        let why = in_use.hindrance().expect(what);
        assert_eq!(why.code(), "EL-UPDATE-051", "{what}: {why}");
        home.is(&App::new(OLD));
    }
}

#[test]
fn a_drive_that_cannot_exchange_two_folders_is_found_before_anything_is_loaded() {
    let home = Home::new("mac-drive");
    let new = App::new(NEW);
    let machine = FakeMac::new(Window::Opens);
    let drive = FileSystem {
        exchange: Box::new(|_, _| Err(ErrorKind::Unsupported.into())),
        ..FileSystem::default()
    };
    let image = new.image();
    let error = on_this_thread(drive, || home.ready(&new, &image, &machine).unwrap_err());
    assert_eq!(error.code(), "EL-UPDATE-052", "{error}");
    assert!(machine.asked().is_empty());
    home.is(&App::new(OLD));
}

#[test]
fn too_little_space_is_found_before_anything_is_loaded() {
    let home = Home::new("mac-space");
    let new = App::new(NEW);
    let mut machine = FakeMac::new(Window::Opens);
    machine.machine.free = 1 << 20;
    let error = home.ready(&new, &new.image(), &machine).unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-053", "{error}");
    assert!(machine.asked().is_empty());
    home.is(&App::new(OLD));
}

/// macOS keeps programs from being changed by others until the person allows it. Nothing says so
/// before it is tried.
#[test]
fn where_the_system_does_not_allow_it_the_old_program_stays_and_says_so() {
    let home = Home::new("mac-allowed");
    let new = App::new(NEW);
    let machine = FakeMac::new(Window::Opens);
    let (mut in_use, prepared) = home.ready(&new, &new.image(), &machine).unwrap();
    in_use.alone(SHORT).unwrap();
    let guarded = FileSystem {
        exchange: Box::new(|_, _| Err(ErrorKind::PermissionDenied.into())),
        ..FileSystem::default()
    };
    let failed = on_this_thread(guarded, || {
        prepared.exchange(&in_use, &machine, SHORT).unwrap_err()
    });
    assert_eq!(failed.why.code(), "EL-UPDATE-075", "{}", failed.why);
    assert_eq!(failed.back, Ok(()));
    drop(in_use);
    assert_eq!(home.start(), OLD);
    home.is(&App::new(OLD));
}

// --- Power cuts ----------------------------------------------------------------------------

/// A power cut before every single step of an update. At once a whole program lies there, before
/// anything has looked after it, and the next start leaves one of the two and nothing else.
#[test]
fn after_a_power_cut_at_any_step_a_whole_program_is_there() {
    let home = Home::new("mac-cut");
    let mut seen = Vec::new();
    for at in 1.. {
        home.begin_anew();
        let machine = FakeMac::new(Window::Opens);
        let was_cut = cut_at(at, || home.update(&machine).unwrap());
        check_seal(home.app()).unwrap_or_else(|why| panic!("step {at}: {why}"));
        let own = home.start();
        home.is(&App::new(&own));
        seen.push(own);
        if !was_cut {
            break;
        }
    }
    // The old version up to the new window, and the new one from then on.
    assert!(seen.is_sorted(), "{seen:?}");
    assert_eq!(seen.first().unwrap(), OLD);
    assert_eq!(seen.last().unwrap(), NEW);
    assert!(seen.len() > 15, "{} steps", seen.len());
}

/// The power goes a second time while the old version is put back.
#[test]
fn a_power_cut_on_the_way_back_changes_nothing() {
    let home = Home::new("mac-cut-back");
    for at in 1.. {
        home.cut_before_the_new_window();
        let was_cut = cut_at(at, || {
            home.start();
        });
        check_seal(home.app()).unwrap_or_else(|why| panic!("step {at}: {why}"));
        assert_eq!(home.start(), OLD, "step {at}");
        home.is(&App::new(OLD));
        if !was_cut {
            assert!(at > 5, "{at} steps");
            return;
        }
    }
}

/// macOS may keep the new program from touching the old one, today and at every later start. Nobody is
/// left without EasyLabs then: on a Mac what is there is always one whole version.
#[test]
fn a_whole_new_program_goes_on_where_the_old_one_may_not_come_back() {
    let home = Home::new("mac-not-back");
    let guarded = || FileSystem {
        exchange: Box::new(|_, _| Err(ErrorKind::PermissionDenied.into())),
        ..FileSystem::default()
    };
    home.cut_before_the_new_window();
    assert_eq!(on_this_thread(guarded(), || home.start()), NEW);
    home.is(&App::new(NEW));
    // Half of one does not, and the next start tries again.
    home.cut_before_the_new_window();
    fs::remove_file(home.app().join(LICENCE)).unwrap();
    let begun = on_this_thread(guarded(), || home.installation.begin(&version(NEW), SHORT));
    let error = begun.unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-081", "{error}");
    assert_eq!(home.start(), OLD);
    home.is(&App::new(OLD));
}

/// The new window is told that the update did not happen.
#[test]
fn the_next_start_after_a_power_cut_says_that_the_old_version_is_back() {
    let home = Home::new("mac-says");
    home.cut_before_the_new_window();
    let begun = home.installation.begin(&version(NEW), SHORT).unwrap();
    assert!(
        matches!(begun, Begun::Again { interrupted: true }),
        "{begun:?}"
    );
    assert_eq!(home.window(), OLD);
}

/// What was left lies beside a version the person put there since: that one counts.
#[test]
fn a_version_the_person_put_there_since_stays() {
    let home = Home::new("mac-by-hand");
    home.cut_before_the_new_window();
    home.put(&App::new("0.3.0"));
    assert_eq!(home.start(), "0.3.0");
    home.is(&App::new("0.3.0"));
}

/// Somebody cleaned up between the power cut and the next start.
#[test]
fn without_the_old_program_a_whole_new_one_counts_and_half_of_one_does_not() {
    let home = Home::new("mac-lost");
    for lost in ["new", "new/EasyLabs.app/Contents/MacOS"] {
        home.cut_before_the_new_window();
        fs::remove_dir_all(home.scratch.path(&format!("{UPDATE}/{lost}"))).unwrap();
        assert_eq!(home.start(), NEW, "without {lost}");
        home.is(&App::new(NEW));
    }
    home.cut_before_the_new_window();
    fs::remove_dir_all(home.scratch.path(&format!("{UPDATE}/new"))).unwrap();
    fs::remove_file(home.app().join(LICENCE)).unwrap();
    let begun = home.installation.begin(&version(NEW), SHORT);
    let error = begun.unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-081", "{error}");
    assert_eq!(error.fields()[0], ("path", APP.to_owned()));
    assert!(home.scratch.path(&format!("{UPDATE}/back.json")).is_file());
}

// --- What an update leaves ------------------------------------------------------------------

/// macOS may keep the new program from removing the old one, which would then be in the way of every
/// later update. The old one may do with itself what it likes.
#[test]
fn the_old_program_takes_itself_away() {
    let home = Home::new("mac-itself");
    home.update(&FakeMac::new(Window::Opens)).unwrap();
    assert!(!home.scratch.path(&format!("{UPDATE}/new")).exists());
    assert_eq!(home.start(), NEW);
    home.is(&App::new(NEW));
}

/// The same after an update that was cut short, when nobody else could take it away. It is not space
/// that is missing then.
#[test]
fn an_old_program_that_may_not_be_removed_says_what_helps() {
    let home = Home::new("mac-left");
    if is_superuser(&home.scratch) {
        return;
    }
    let left = format!("{UPDATE}/new/{APP}/Contents");
    home.scratch.write(&format!("{left}/Info.plist"), b"old");
    let set = |rights| {
        let rights = fs::Permissions::from_mode(rights);
        fs::set_permissions(home.scratch.path(&left), rights).unwrap();
    };
    set(0o555);
    let new = App::new(NEW);
    let ready = home.ready(&new, &new.image(), &FakeMac::new(Window::Opens));
    set(0o755);
    let error = ready.unwrap_err();
    assert_eq!(error.code(), "EL-UPDATE-075", "{error}");
    assert_eq!(home.start(), OLD);
    home.is(&App::new(OLD));
}

// --- Who runs, and what belongs to the person ----------------------------------------------

/// The lock of a program goes along with it when the two take each other's place. Whoever begins right
/// then, in the program that is there now, has to wait all the same.
#[test]
fn nobody_begins_until_it_is_decided_which_version_counts() {
    let home = Home::new("mac-meanwhile");
    for window in [Window::Opens, Window::Ends] {
        home.begin_anew();
        let machine = FakeMac {
            meanwhile: Some(Box::new(|app| {
                let there = Installation::new(app, System::MACOS);
                let begun = there.begin(&version(NEW), SHORT);
                assert_eq!(begun.unwrap_err(), InstallError::BeingReplaced);
            })),
            ..FakeMac::new(window)
        };
        let updated = home.update(&machine);
        assert_eq!(updated.is_ok(), window == Window::Opens);
        // Afterwards everybody can.
        let own = home.window();
        let both = [home.begin(&own), home.begin(&own)];
        assert!(both.iter().all(|in_use| !in_use.is_alone()));
    }
}

#[test]
fn a_program_that_runs_keeps_the_update_away() {
    let home = Home::new("mac-runs");
    let new = App::new(NEW);
    let machine = FakeMac::new(Window::Opens);
    let (mut in_use, prepared) = home.ready(&new, &new.image(), &machine).unwrap();
    let command = home.begin(OLD);
    assert_eq!(in_use.alone(SHORT), Err(InstallError::InUse));
    let failed = prepared.exchange(&in_use, &machine, SHORT).unwrap_err();
    assert_eq!(failed.why, InstallError::InUse);
    assert_eq!(home.window(), OLD);
    // It has got ready for nothing only until that one ends.
    drop(command);
    in_use.alone(SHORT).unwrap();
    prepared.exchange(&in_use, &machine, SHORT).unwrap();
    drop(in_use);
    assert_eq!(home.start(), NEW);
}

#[test]
fn a_program_the_person_changed_is_kept_beside_the_new_one() {
    let theirs = "Contents/Resources/assets/my own.ttf";
    for (what, path) in [("a changed file", LICENCE), ("a file of their own", theirs)] {
        let home = Home::new("mac-changed");
        home.write(&format!("{APP}/{path}"), "mine");
        // Somebody has kept one like that before.
        home.write("EasyLabs-changed-0.1.0/theirs.txt", "kept");
        let before = files_below(home.app());
        home.update(&FakeMac::new(Window::Opens)).unwrap();
        assert_eq!(home.start(), NEW, "{what}");
        let kept = home.scratch.path("Applications/EasyLabs-changed-0.1.0-2");
        assert!(files_below(&kept) == before, "{what}");
        let earlier = home.scratch.path("Applications/EasyLabs-changed-0.1.0");
        assert_eq!(files_below(&earlier).len(), 1, "{what}");
        assert!(files_below(home.app()) == App::new(NEW).folder(), "{what}");
        assert!(!home.scratch.path(UPDATE).exists(), "{what}");
    }
}

/// The notes the Finder leaves in a folder somebody opens belong to nobody.
#[test]
fn a_program_somebody_only_looked_into_is_not_kept() {
    let home = Home::new("mac-looked");
    home.write(&format!("{APP}/Contents/.DS_Store"), "windows");
    home.write(&format!("{APP}/Contents/Resources/._LICENSE"), "colours");
    home.update(&FakeMac::new(Window::Opens)).unwrap();
    assert_eq!(home.start(), NEW);
    home.is(&App::new(NEW));
}
