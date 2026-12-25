//! The update with one click. What the person reads before they agree is signed; one click
//! loads the new version and closes the window; and the new one takes the place of the old one.
//! Whatever goes wrong, EasyLabs stays the version it is and says why.

mod common;
mod library_support;
mod self_update_support;
mod update_support;

use common::VERSION;
use common::recording::{RecordingArea, Shared};
use common::wait_until_idle;
use easylabs_gui::{App, Areas};
use easylabs_i18n::Language;
use easylabs_update::{
    AFTER_UPDATE, Begun, InUse, InstallError, Installation, Machine, Note, Opened, Prepared,
    Releases, System, SystemClock, Version,
};
use easylabs_workbench::{AppSettings, Area};
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    PATIENCE, all_labels, calm, click, expect, shows, technical_details, wait_for, wait_for_text,
};
use self_update_support::parts::{FakeMachine, MemoryTransport, Release, Reply, Scratch, Window};
use self_update_support::parts::{TestSignatures, sha256, source};
use self_update_support::{Began, CHANGES, Home, NEWER, UNSIGNED, text_about};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use update_support::{Gate, PAGE, ask_for_updates, click_exact, show_what_changed, window_open};

fn english(settings: &mut AppSettings) {
    settings.language = Some(Language::En);
}

fn german(settings: &mut AppSettings) {
    settings.language = Some(Language::De);
}

fn asking_at_start(settings: &mut AppSettings) {
    settings.updates.check_at_start = true;
}

/// The address of the signed text of [`NEWER`].
fn signed_text() -> String {
    format!("{PAGE}/download/v{NEWER}/EasyLabs-{NEWER}-windows-x86_64.zip.signed")
}

#[track_caller]
fn nothing_missing(harness: &Harness<'static, App>) {
    let labels = all_labels(harness).into_iter();
    let missing: Vec<String> = labels.filter(|label| label.contains("[missing")).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

// --- The offer -----------------------------------------------------------------------------

/// Only what we signed is shown. The list of releases is not signed: whoever took over the page
/// of the project could write anything into it.
#[test]
fn a_newer_version_is_shown_as_it_was_signed() {
    let mut lab = Home::new("offer").open(english);
    assert!(lab.list.requests().is_empty(), "nothing without a click");
    lab.ask();
    // What a person has to know before they click, and one button that does it.
    expect(&lab.harness, &format!("You have version {VERSION}."));
    expect(
        &lab.harness,
        "closes and opens again with the new version. Your projects and settings stay as they are.",
    );
    let button = lab
        .harness
        .get_by_role_and_label(Role::Button, "Update now");
    assert!(button.accesskit_node().is_focused());
    // The page is for whoever cannot update with one click.
    assert!(!lab.has_button("Open download page"));
    // The rest stands behind one line.
    assert!(!shows(&lab.harness, "Training starts faster."));
    show_what_changed(&mut lab.harness);
    expect(&lab.harness, "Training starts faster.");
    expect(
        &lab.harness,
        "from releases.example. Our signature is valid.",
    );
    assert!(!shows(&lab.harness, UNSIGNED));
    assert!(!shows(&lab.harness, PAGE));
    // Up to here only the small text was loaded, and the folder is as it was.
    assert_eq!(lab.files.asked(), [signed_text()]);
    assert_eq!(lab.installed(), Release::new(VERSION).folder());
    nothing_missing(&lab.harness);
}

/// The window shows only the beginning of a long text and says where the whole of it stands. So
/// the way there is beside that sentence, also for a person who needs the page for nothing else.
#[test]
fn a_shortened_text_comes_with_the_way_to_the_whole_of_it() {
    let mut home = Home::new("shortened");
    let changes: Vec<String> = (1..=60)
        .map(|line| format!("- Change number {line}."))
        .collect();
    let package = &home.files.package;
    let text = text_about(NEWER, package.len(), &sha256(package), &changes.join("\n"));
    home.files.signed = Some(TestSignatures::OURS.sign(&text));
    let mut lab = home.open(english);
    lab.ask();
    assert!(
        !lab.has_button("Open download page"),
        "it is no way to the new version"
    );
    show_what_changed(&mut lab.harness);
    expect(&lab.harness, "The download page shows the whole text.");
    expect(&lab.harness, PAGE);
    click(&mut lab.harness, "Open download page");
    wait_until_idle(&mut lab.harness);
    assert_eq!(*lab.opener.opened.lock().unwrap(), [PathBuf::from(PAGE)]);
    assert!(lab.has_button("Update now"));
    nothing_missing(&lab.harness);
}

#[test]
fn a_version_without_our_signature_is_not_taken_and_its_page_is_not_shown() {
    let theirs = |text: &str| Some(TestSignatures::THEIRS.sign(text));
    let ours = |text: &str| Some(TestSignatures::OURS.sign(text));
    let sha256 = "0".repeat(64);
    let text = text_about(NEWER, 1_000, &sha256, CHANGES);
    let changed = ours(&text).map(|mut file| {
        *file.last_mut().unwrap() ^= 1;
        file
    });
    for (test, signed, code) in [
        ("nobody", None, "EL-UPDATE-060"),
        ("theirs", theirs(&text), "EL-UPDATE-060"),
        ("changed", changed, "EL-UPDATE-060"),
        (
            "renamed",
            ours(&text_about("0.1.0", 1_000, &sha256, CHANGES)),
            "EL-UPDATE-062",
        ),
    ] {
        let mut home = Home::new(test);
        home.files.signed = signed;
        let mut lab = home.open(english);
        ask_for_updates(&mut lab.harness);
        wait_for_text(&mut lab.harness, "EasyLabs does not take version 0.2.0");
        expect(&lab.harness, "Do not download it by hand either.");
        let details = technical_details(&mut lab.harness);
        assert!(details.contains(code), "{test}: {details}");
        for button in ["Update now", "Open download page", "Try again"] {
            assert!(!lab.has_button(button), "{test}: {button}");
        }
        assert!(!shows(&lab.harness, PAGE), "{test}");
        assert!(!shows(&lab.harness, UNSIGNED), "{test}");
        assert_eq!(lab.files.asked(), [signed_text()], "{test}");
        assert_eq!(lab.installed(), Release::new(VERSION).folder(), "{test}");
        nothing_missing(&lab.harness);
    }
}

/// A release that is ours and made for a later way to update is the one that has to be loaded by
/// hand once more.
#[test]
fn a_release_for_a_later_way_to_update_leads_to_its_page() {
    let mut home = Home::new("later-way");
    home.files.signed = Some(TestSignatures::OURS.sign("EasyLabs update 2\nsomething else\n"));
    let mut lab = home.open(english);
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "EasyLabs does not take version 0.2.0");
    expect(&lab.harness, "it is made for a later way to update");
    expect(&lab.harness, PAGE);
    click_exact(&mut lab.harness, "Open download page");
    wait_until_idle(&mut lab.harness);
    assert_eq!(*lab.opener.opened.lock().unwrap(), [PathBuf::from(PAGE)]);
}

#[test]
fn where_easylabs_cannot_replace_itself_it_says_why_and_shows_the_page() {
    let not_writable = InstallError::NotWritable {
        detail: "access is denied".to_owned(),
    };
    for (test, why, said) in [
        (
            "built",
            InstallError::SelfBuilt,
            "it did not come from one of our packages",
        ),
        (
            "no-rights",
            not_writable,
            "it may not write to the place it lies in",
        ),
    ] {
        let mut home = Home::new(test);
        home.began = Began::Alone(Err(why), None);
        let mut lab = home.open(english);
        lab.ask();
        expect(&lab.harness, said);
        assert!(!lab.has_button("Update now"), "{test}");
        show_what_changed(&mut lab.harness);
        // What is new is signed here, too.
        expect(&lab.harness, "Training starts faster.");
        assert!(!shows(&lab.harness, UNSIGNED), "{test}");
        expect(&lab.harness, PAGE);
        click_exact(&mut lab.harness, "Open download page");
        wait_until_idle(&mut lab.harness);
        assert_eq!(*lab.opener.opened.lock().unwrap(), [PathBuf::from(PAGE)]);
        nothing_missing(&lab.harness);
    }
}

/// A person who may only read the folder of EasyLabs learns that before anything is loaded, and
/// not from a load that fails.
#[test]
fn where_the_folder_may_only_be_read_it_says_so_before_anything_is_loaded() {
    let mut home = Home::new("only-read");
    home.may_only_read();
    let mut lab = home.open(english);
    lab.ask();
    expect(&lab.harness, "it may not write to the place it lies in");
    assert!(lab.has_button("Open download page"));
    assert!(!lab.has_button("Update now"));
    assert_eq!(lab.files.asked(), [signed_text()]);
}

/// The start brings one button and opens no window. A click on it shows what is new at once, and
/// the next one is the update: two clicks from the start of EasyLabs to its new version.
#[test]
fn a_start_that_finds_a_newer_version_brings_a_button() {
    for (language, button, now) in [
        (Language::En, "Update to 0.2.0", "Update now"),
        (Language::De, "Update auf 0.2.0", "Jetzt aktualisieren"),
    ] {
        let mut lab = Home::new("start").open(|settings| {
            settings.language = Some(language);
            asking_at_start(settings);
        });
        wait_for_text(&mut lab.harness, button);
        assert!(!window_open(&lab.harness), "no window nobody asked for");
        click_exact(&mut lab.harness, button);
        assert_eq!(lab.list.requests().len(), 1, "nothing is asked twice");
        assert_eq!(lab.files.asked(), [signed_text()]);
        lab.press(now);
        lab.wait_for_close();
        assert!(lab.lets_close());
        assert_eq!(lab.end().installed(), Release::new(NEWER).folder());
    }
}

/// Nobody is told of a version that is not ours without having asked.
#[test]
fn a_start_stays_quiet_about_a_version_that_is_not_ours() {
    let mut home = Home::new("start-not-ours");
    home.files.signed = None;
    let mut lab = home.open(|settings| {
        english(settings);
        asking_at_start(settings);
    });
    wait_until_idle(&mut lab.harness);
    calm(&mut lab.harness);
    assert_eq!(lab.files.asked(), [signed_text()]);
    assert!(!window_open(&lab.harness));
    assert!(!shows(&lab.harness, "Update to"));
    assert!(!shows(&lab.harness, NEWER));
}

/// Without an answer nobody knows more than before: the button for the version that was found
/// stays where it is.
#[test]
fn a_check_without_an_answer_keeps_the_button() {
    let mut lab = Home::new("keeps-button").open(|settings| {
        english(settings);
        asking_at_start(settings);
    });
    wait_for_text(&mut lab.harness, "Update to 0.2.0");
    click_exact(&mut lab.harness, "Update to 0.2.0");
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    lab.list
        .now_answers(update_support::Reply::Fails("no network".to_owned()));
    click_exact(&mut lab.harness, "Update to 0.2.0");
    wait_for_text(&mut lab.harness, "No answer about updates");
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    assert!(lab.has_button("Update to 0.2.0"));
}

// --- The update ----------------------------------------------------------------------------

#[test]
fn one_click_puts_the_new_version_in_the_place_of_the_old_one() {
    let mut lab = Home::new("one-click").open(english);
    lab.ask();
    lab.press("Update now");
    lab.wait_for_close();
    assert_eq!(lab.installed(), Release::new(VERSION).folder());
    assert!(lab.lets_close());
    let ended = lab.end();
    assert_eq!(ended.installed(), Release::new(NEWER).folder());
    assert_eq!(ended.opened(), ["easylabs-gui 0.2.0"]);
}

/// While the new version is loaded the window says how far it is and what comes then. Nothing
/// of the old one is touched, and "Cancel" leaves nothing of the new one.
#[test]
fn a_load_shows_how_far_it_is_and_can_be_cancelled() {
    let gate = Gate::new();
    let mut home = Home::new("cancel");
    home.files.gate = Some(gate.clone());
    let mut lab = home.open(english);
    lab.ask();
    click(&mut lab.harness, "Update now");
    wait_for(&mut lab.harness, "half of the package is there", |_| {
        gate.waiting() == 1
    });
    expect(&lab.harness, "Downloading version 0.2.0…");
    expect(
        &lab.harness,
        "When it is ready, EasyLabs closes and opens again with it.",
    );
    // A click beside the window stops nothing that goes on.
    let beside = lab.harness.ctx.content_rect().left_center() + egui::vec2(4.0, 0.0);
    lab.harness.hover_at(beside);
    lab.harness.drag_at(beside);
    lab.harness.drop_at(beside);
    calm(&mut lab.harness);
    assert!(window_open(&lab.harness), "the download goes on");
    // One progress and one way out of it: the status bar does not say the same once more.
    assert!(!shows(&lab.harness, "Updating EasyLabs"));
    assert_eq!(lab.harness.query_all_by_label("Cancel").count(), 1);
    nothing_missing(&lab.harness);
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    assert!(!window_open(&lab.harness));
    expect(
        &lab.harness,
        "The update was cancelled. Your EasyLabs stays as it is.",
    );
    gate.open();
    wait_until_idle(&mut lab.harness);
    for left in ["new", "package.zip"] {
        let left = lab.folder.path("easylabs-update").join(left);
        assert!(!left.exists(), "{left:?}");
    }
    // Whoever closes the window now only closes it.
    assert!(lab.lets_close());
    let ended = lab.end();
    assert_eq!(ended.installed(), Release::new(VERSION).folder());
    assert!(ended.opened().is_empty());
}

/// A second click after a cancel begins anew.
#[test]
fn after_a_cancel_the_update_can_be_started_again() {
    let gate = Gate::new();
    let mut home = Home::new("again");
    home.files.gate = Some(gate.clone());
    let mut lab = home.open(english);
    lab.ask();
    click(&mut lab.harness, "Update now");
    wait_for(&mut lab.harness, "half of the package is there", |_| {
        gate.waiting() == 1
    });
    click_exact(&mut lab.harness, "Cancel");
    gate.open();
    click_exact(&mut lab.harness, "Update to 0.2.0");
    wait_for_text(&mut lab.harness, "Update now");
    lab.press("Update now");
    lab.wait_for_close();
    assert!(lab.lets_close());
    assert_eq!(lab.end().installed(), Release::new(NEWER).folder());
}

/// The questions of closing come before the update as before every close. Whoever goes on
/// working keeps the version they have until they want the new one, which lies ready.
#[test]
fn a_version_that_is_ready_waits_until_the_person_wants_it() {
    let log = Shared::default();
    log.get().unsaved = true;
    let mut home = Home::new("ready");
    home.areas = Areas::standard().with(Box::new(RecordingArea::new(Area::Design, &log)));
    let mut lab = home.open(english);
    lab.ask();
    lab.press("Update now");
    lab.wait_for_close();
    assert!(!lab.lets_close(), "unsaved changes are asked about");
    calm(&mut lab.harness);
    expect(&lab.harness, "Save your changes?");
    click_exact(&mut lab.harness, "Keep working");
    expect(&lab.harness, "Version 0.2.0 is ready");
    expect(
        &lab.harness,
        "As soon as EasyLabs closes, the new version takes its place and opens.",
    );
    click_exact(&mut lab.harness, "Not now");
    assert!(!window_open(&lab.harness));

    // It is not loaded twice.
    let asked = lab.files.asked();
    click_exact(&mut lab.harness, "Update to 0.2.0");
    expect(&lab.harness, "Version 0.2.0 is ready");
    assert_eq!(lab.files.asked(), asked);

    // The window does not say that the new version comes: closing is closing. The cross says the
    // same as "Not now".
    click_exact(&mut lab.harness, "Close");
    assert!(!window_open(&lab.harness));
    log.get().unsaved = false;
    assert!(lab.lets_close());
    let ended = lab.end();
    assert_eq!(ended.installed(), Release::new(VERSION).folder());
    assert!(ended.opened().is_empty());
}

/// It says that the new version comes as soon as EasyLabs closes, so that is what happens,
/// whichever way the person closes it.
#[test]
fn a_window_that_says_the_new_version_is_ready_keeps_its_word() {
    let log = Shared::default();
    log.get().unsaved = true;
    let mut home = Home::new("word");
    home.areas = Areas::standard().with(Box::new(RecordingArea::new(Area::Design, &log)));
    let mut lab = home.open(english);
    lab.ask();
    lab.press("Update now");
    lab.wait_for_close();
    assert!(!lab.lets_close());
    calm(&mut lab.harness);
    click_exact(&mut lab.harness, "Keep working");
    log.get().unsaved = false;
    // The button asks for the close once more.
    lab.press("Update now");
    lab.wait_for_close();
    assert!(lab.lets_close());
    let ended = lab.end();
    assert_eq!(ended.installed(), Release::new(NEWER).folder());
    assert_eq!(ended.opened(), ["easylabs-gui 0.2.0"]);
}

// --- When it does not happen ---------------------------------------------------------------

#[test]
fn a_failure_keeps_the_version_and_can_be_tried_again() {
    let mut home = Home::new("no-space");
    home.machine.free = 3 << 20;
    let mut lab = home.open(english);
    lab.ask();
    click(&mut lab.harness, "Update now");
    wait_for_text(
        &mut lab.harness,
        &format!("The update failed. You still have {VERSION}."),
    );
    expect(&lab.harness, "3 MiB are free");
    nothing_missing(&lab.harness);
    assert!(!lab.has_button("Open download page"));
    assert_eq!(lab.installed(), Release::new(VERSION).folder());
    click_exact(&mut lab.harness, "Try again");
    wait_for_text(&mut lab.harness, "Update now");
    // Closing now is closing.
    assert!(lab.lets_close());
    assert!(lab.end().opened().is_empty());
}

/// What arrives is not what we signed. Nobody is sent to the page of such a release.
#[test]
fn a_package_that_is_not_the_signed_one_is_not_used() {
    let mut home = Home::new("other-package");
    *home.files.package.last_mut().unwrap() ^= 1;
    let mut lab = home.open(english);
    lab.ask();
    click(&mut lab.harness, "Update now");
    wait_for_text(&mut lab.harness, "What arrived is not the file we signed.");
    assert!(lab.has_button("Try again"));
    assert!(!lab.has_button("Open download page"));
    assert!(!shows(&lab.harness, PAGE));
    assert_eq!(lab.installed(), Release::new(VERSION).folder());
}

/// An update that failed after its window was closed is told by the window that opens instead.
#[test]
fn the_window_after_an_update_that_failed_says_why() {
    let why = InstallError::Held {
        path: "assets/fonts/letters.ttf".to_owned(),
        detail: "somebody holds it".to_owned(),
    };
    for (language, title, what) in [
        (
            Language::En,
            format!("The update failed. You still have {VERSION}."),
            "“assets/fonts/letters.ttf” could not be exchanged.",
        ),
        (
            Language::De,
            format!("Das Update hat nicht geklappt, du hast weiter {VERSION}."),
            "„assets/fonts/letters.ttf“ ließ sich nicht austauschen.",
        ),
    ] {
        let mut home = Home::new("note");
        let Began::Alone(_, note) = &mut home.began else {
            unreachable!();
        };
        *note = Some(Note::of(&why));
        let mut lab = home.open(|settings| {
            settings.language = Some(language);
            // The start looks for a newer version and does not take this away.
            asking_at_start(settings);
        });
        wait_until_idle(&mut lab.harness);
        assert!(window_open(&lab.harness));
        expect(&lab.harness, &title);
        expect(&lab.harness, what);
        nothing_missing(&lab.harness);
        let details = technical_details_in(&mut lab.harness, language);
        assert!(details.contains("EL-UPDATE-074"), "{details}");
        let retry = match language {
            Language::En => "Try again",
            Language::De => "Noch einmal versuchen",
        };
        click_exact(&mut lab.harness, retry);
        let offered = match language {
            Language::En => "Update now",
            Language::De => "Jetzt aktualisieren",
        };
        wait_for_text(&mut lab.harness, offered);
    }
}

fn technical_details_in(harness: &mut Harness<'static, App>, language: Language) -> String {
    let title = match language {
        Language::En => "Technical details",
        Language::De => "Technische Einzelheiten",
    };
    click(harness, title);
    let fields = harness.query_all_by_label(title);
    fields.filter_map(|node| node.value()).collect()
}

// --- The window of the new version ---------------------------------------------------------

/// A computer on which the window an exchange opens is the one of the test.
struct WindowOfTheTest {
    computer: FakeMachine,
    /// Whether that window is to open now.
    wanted: Arc<AtomicBool>,
}

impl Machine for WindowOfTheTest {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.computer.free_bytes(folder)
    }

    fn version(
        &self,
        program: &Path,
        stop: &easylabs_components::CancelSignal,
    ) -> Result<String, String> {
        self.computer.version(program, stop)
    }

    fn start(&self, _: &Path, arguments: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        assert_eq!(arguments, [AFTER_UPDATE]);
        self.wanted.store(true, Ordering::SeqCst);
        Ok(Box::new(Lives))
    }
}

/// A window that goes on.
struct Lives;

impl Opened for Lives {
    fn has_ended(&mut self) -> bool {
        false
    }

    fn end(&mut self) {
        panic!("the window was open in time");
    }
}

/// A folder with 0.0.9 in which the version the window names lies ready, and what the program
/// of 0.0.9 holds once its window is closed.
fn ready(test: &str) -> (Scratch, Prepared, InUse) {
    let folder = Scratch::new(test);
    for (path, content) in Release::new("0.0.9").folder() {
        folder.write(&path, &content);
    }
    let installation = Installation::new(folder.folder(), System::WINDOWS);
    let old = Version::parse("0.0.9").unwrap();
    let begun = installation.begin(&old, Duration::ZERO).unwrap();
    let Begun::Go {
        in_use: Ok(mut in_use),
        ..
    } = begun
    else {
        panic!("{begun:?}");
    };
    let new = Release::new(VERSION);
    let package = new.package();
    let transport = MemoryTransport::new(move |_, _| Reply::ok(package.clone()));
    let prepared = installation
        .prepare(
            &mut in_use,
            &old,
            &new.statement(),
            &Releases {
                source: &source(),
                transport: &transport,
                clock: &SystemClock,
                stop: &easylabs_components::CancelSignal::new(),
            },
            &FakeMachine::new(Window::Opens),
            &mut |_| {},
        )
        .unwrap();
    in_use.alone(Duration::ZERO).unwrap();
    (folder, prepared, in_use)
}

/// Some drivers break down only with the second picture. If the window had said by then that it
/// is open, a version nobody can see would count: the old program is gone, and this one ends.
#[test]
fn a_window_says_that_it_is_open_only_after_its_first_pictures() {
    let waits = Arc::new(AtomicBool::new(false));
    let mut home = Home::new("pictures");
    home.began = Began::Awaited(waits.clone());
    let mut lab = home.open_for_two_frames(english);
    // Whatever these frames began has ended, and nobody was told.
    let started = Instant::now();
    while !lab.harness.state().running_tasks().is_empty() {
        assert!(started.elapsed() < PATIENCE, "a task never ended");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(waits.load(Ordering::SeqCst), "nobody was told yet");
    wait_until_idle(&mut lab.harness);
    assert!(!waits.load(Ordering::SeqCst), "and then somebody was");
}

/// The window an update opened says that it is open once it was drawn. From then on its version
/// counts and the old program ends; this window goes on like every other.
#[test]
fn the_window_an_update_opened_makes_its_version_count() {
    let (folder, prepared, in_use) = ready("arrives");
    let wanted = Arc::new(AtomicBool::new(false));
    let machine = WindowOfTheTest {
        computer: FakeMachine::new(Window::Opens),
        wanted: wanted.clone(),
    };
    let old = std::thread::spawn(move || prepared.replace(in_use, &machine, PATIENCE));
    // Once the files are exchanged the old program waits for this window.
    let started = Instant::now();
    while !wanted.load(Ordering::SeqCst) {
        assert!(started.elapsed() < PATIENCE, "no window was opened");
        std::thread::sleep(Duration::from_millis(5));
    }
    let waits = Arc::new(AtomicBool::new(false));
    let mut home = Home::new("new-window");
    home.folder = folder;
    home.began = Began::Awaited(waits.clone());
    let mut lab = home.open(english);
    expect(&lab.harness, &format!("You now have EasyLabs {VERSION}."));
    wait_until_idle(&mut lab.harness);
    old.join().unwrap().unwrap();
    assert!(!waits.load(Ordering::SeqCst), "nobody waits any more");
    assert_eq!(lab.installed(), Release::new(VERSION).folder());
    // It can be replaced itself.
    lab.ask();
    assert!(lab.has_button("Update now"));
    assert!(lab.lets_close());
}

/// If the window cannot say that it is open, its version does not count: it closes at once, and
/// the old program opens its own again. No message stands in the way of that.
#[test]
fn a_window_whose_version_does_not_count_closes() {
    let waits = Arc::new(AtomicBool::new(false));
    let mut home = Home::new("not-counted");
    // The folder in which it would say so is gone.
    home.began = Began::Awaited(waits.clone());
    std::fs::remove_dir_all(home.folder.path("easylabs-update")).unwrap();
    std::fs::write(home.folder.path("easylabs-update"), "in the way").unwrap();
    let mut lab = home.open_unseen(english);
    lab.wait_for_close();
    assert!(waits.load(Ordering::SeqCst), "nobody was told");
    assert!(lab.lets_close());
}

// --- In German -----------------------------------------------------------------------------

#[test]
fn the_update_is_in_german_with_du() {
    let gate = Gate::new();
    let mut home = Home::new("german");
    home.files.gate = Some(gate.clone());
    let mut lab = home.open(german);
    lab.ask();
    expect(
        &lab.harness,
        "Deine Projekte und Einstellungen bleiben, wie sie sind.",
    );
    show_what_changed(&mut lab.harness);
    expect(
        &lab.harness,
        "von releases.example. Unsere Unterschrift stimmt.",
    );
    nothing_missing(&lab.harness);
    click(&mut lab.harness, "Jetzt aktualisieren");
    wait_for(&mut lab.harness, "half of the package is there", |_| {
        gate.waiting() == 1
    });
    expect(&lab.harness, "Version 0.2.0 wird heruntergeladen …");
    nothing_missing(&lab.harness);
    lab.harness.key_press(Key::Escape);
    calm(&mut lab.harness);
    expect(
        &lab.harness,
        "Das Update wurde abgebrochen. Dein EasyLabs bleibt, wie es ist.",
    );
    gate.open();
    wait_until_idle(&mut lab.harness);
}

#[test]
fn every_control_of_the_offer_has_a_name() {
    let mut lab = Home::new("names").open(english);
    lab.ask();
    show_what_changed(&mut lab.harness);
    let unnamed = lab
        .harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter(|node| node.accesskit_node().label().is_none_or(|it| it.is_empty()))
        .count();
    assert_eq!(unnamed, 0);
}
