//! Taking a project of the earlier application over, in the area Start: from the button to
//! the report by keyboard alone, what the page says while it reads and writes, every refusal
//! with what helps, a take-over that is cancelled or fails and goes on, "Open project…" on an
//! old folder, and the same in German. The core is the fake one.

mod common;
mod data_support;

use common::{WIDE, create_project_in, harness_with, home, scratch_folder};
use data_support::{
    all_labels, cancel_in_pane, click, enabled, english, idle, keys, pointer, rest, shown,
    shown_containing, tab_to, tiny_template, until,
};
use easylabs_core::PROJECT_FILE;
use easylabs_egui_kit::a11y;
use easylabs_gui::{App, Areas, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_workbench::{
    AppSettings, Area, CopyPlan, CoreFailure, CoreMethod, FakeCore, FileOutcome, FileProblem,
    Handling, ImportReport, LEGACY_FOLDER, Migration, NoProject, OldProject, ReportItem,
    SkippedEntry, Survey, SurveyEntry,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::cell::Cell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const OPEN: &str = "Open project…";
const TAKE_OVER: &str = "Take over old project…";
const CHOOSE_OLD: &str = "Choose old folder…";
const CHOOSE_NEW: &str = "Choose new folder…";
const OTHER_NEW: &str = "Choose another new folder…";
const START: &str = "Take over project";
const GO_ON: &str = "Continue";
const HALF: &str = "The half-made new folder stays; nothing is deleted by itself.";
const CLOSE: &str = "Close the window and stop the take-over?";

/// Sentences of the import, as it writes them.
const NO_PLACE: &str = "the field mode (load, compose, attach, train) has no place; blocks with \
                        own ports or code are refused by the graph importer";
const NOT_OLD: &str = "no file of this name or extension was written by the old program";
const LEFT_OUT: &str = "build output or version control";
const NEVER_READ: &str = "the old graph trainer never read this field";
const NO_NAME: &str = "the file has no name; the graph importer gives it this one";

/// Dialogs that give these folders, one after another, and then none.
struct Folders(Mutex<VecDeque<PathBuf>>);

impl FileDialogs for Folders {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.0.lock().unwrap().pop_front()
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

fn entry(path: &str, handling: Handling) -> SurveyEntry {
    SurveyEntry {
        path: path.to_owned(),
        bytes: 1024,
        format: None,
        handling,
        cut: false,
    }
}

fn with_losses(path: &str) -> SurveyEntry {
    let lost = NO_PLACE.to_owned();
    entry(path, Handling::Partial { lost })
}

/// An old project with one file that loses something, one that is none of its files, and a
/// folder that is left out.
fn old_project() -> OldProject {
    let reason = NOT_OLD.to_owned();
    OldProject {
        folder: PathBuf::new(),
        survey: Survey {
            files: vec![
                with_losses("net.json"),
                entry("notes.txt", Handling::Unknown { reason }),
            ],
            skipped: vec![SkippedEntry {
                path: "target".to_owned(),
                reason: LEFT_OUT.to_owned(),
            }],
        },
        plan: CopyPlan {
            files: 2,
            bytes: 2048,
            ..CopyPlan::default()
        },
    }
}

fn item(field: &str, value: &str, reason: &str) -> ReportItem {
    ReportItem {
        field: field.to_owned(),
        value: value.to_owned(),
        reason: reason.to_owned(),
    }
}

fn outcome(path: &str) -> FileOutcome {
    FileOutcome {
        path: path.to_owned(),
        format: None,
        copied_to: None,
        not_copied: None,
        made: Vec::new(),
        reports: Vec::new(),
        problems: Vec::new(),
    }
}

/// What the take-over of [`old_project`] did: a loss, a value assumed, a text that names this
/// computer with two more that are only counted, and a file with a problem.
fn migration() -> Migration {
    let mut report = ImportReport::new("a graph");
    report.lost = vec![item("batch", "4", NEVER_READ)];
    report.assumed = vec![item("name", "\"net\"", NO_NAME)];
    report.places = vec![
        item("(graphs/net.json)", "3 values", ""),
        item(
            "graphs/net.json: nodes[0].params.source",
            "<home>/letters",
            "",
        ),
    ];
    report.omitted.places = 2;
    let survey = old_project().survey;
    Migration {
        before_sharing: "",
        survey,
        files: vec![
            FileOutcome {
                made: vec!["graphs/net.json".to_owned()],
                reports: vec![report],
                ..outcome("net.json")
            },
            FileOutcome {
                problems: vec![FileProblem {
                    code: "EL-LEGACY-005".to_owned(),
                    message: "line 3 holds no value".to_owned(),
                }],
                ..outcome("notes.txt")
            },
        ],
        written: vec!["graphs/net.json".to_owned()],
        left_over: Vec::new(),
    }
}

/// The window on the area Start, with a core that knows an old project.
struct Lab {
    harness: Harness<'static, App>,
    core: Arc<FakeCore>,
}

/// Services on a computer where the earlier application left its folder, or where it never was.
fn on_computer(scratch: &Path, core: Arc<FakeCore>, earlier: bool) -> Services {
    let local = scratch.join("local");
    std::fs::create_dir_all(&local).unwrap();
    if earlier {
        std::fs::create_dir_all(local.join(LEGACY_FOLDER)).unwrap();
    }
    Services::new(core, home(scratch))
        .with_legacy_folder(local)
        .with_fonts(Arc::new(NoFonts))
}

fn old() -> PathBuf {
    PathBuf::from("old")
}

fn new() -> PathBuf {
    PathBuf::from("lab/Letters")
}

impl Lab {
    /// Dialogs give `folders`, one after another. The earlier application was on the computer.
    fn new(test: &str, folders: &[PathBuf]) -> Self {
        Self::in_language(test, Language::En, folders)
    }

    fn in_language(test: &str, language: Language, folders: &[PathBuf]) -> Self {
        let change = |settings: &mut AppSettings| settings.language = Some(language);
        Self::of_size(test, WIDE, change, folders)
    }

    /// A window of `size` with the settings that `change` makes.
    fn of_size(
        test: &str,
        size: Vec2,
        change: impl FnOnce(&mut AppSettings),
        folders: &[PathBuf],
    ) -> Self {
        let scratch = scratch_folder(test);
        english(&scratch, change);
        let core = Arc::new(tiny_template().build());
        core.fake_old_project(|set| {
            set.found = Some(old_project());
            set.migration = Some(migration());
        });
        let folders = folders.iter().cloned().collect();
        let services = on_computer(&scratch, core.clone(), true)
            .with_files(Arc::new(Folders(Mutex::new(folders))));
        let mut harness = harness_with(services, Areas::standard(), size);
        idle(&mut harness);
        Self { harness, core }
    }

    /// A window in which the project is being taken over, held after the first of its files.
    fn taking(test: &str) -> Self {
        let mut lab = Self::new(test, &[old(), new()]);
        for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW] {
            lab.click(button);
        }
        lab.core.hold(CoreMethod::TakeOverProject);
        lab.click_busy(START);
        until(&mut lab.harness, "files are copied", |harness| {
            shown_containing(harness, "Copying the old files unchanged (1 of 2)")
        });
        lab
    }

    /// Asks the window to close, as its X does, and draws one frame; whether it stays open.
    fn ask_to_close(&mut self) -> bool {
        let viewports = &mut self.harness.input_mut().viewports;
        let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
        events.push(ViewportEvent::Close);
        self.harness.step();
        commanded(&self.harness, &ViewportCommand::CancelClose)
    }

    #[track_caller]
    fn expect(&self, part: &str) {
        assert!(
            shown_containing(&self.harness, part),
            "not shown: {part}\n{:#?}",
            all_labels(&self.harness)
        );
    }

    fn click(&mut self, label: &str) {
        click(&mut self.harness, label);
    }

    /// Clicks the line `title` that folds something away.
    fn unfold(&mut self, title: &str) {
        pointer(&mut self.harness, Role::DisclosureTriangle, title);
    }

    /// Clicks the button `label` without waiting for the work it starts.
    fn click_busy(&mut self, label: &str) {
        let button = self.harness.get_by_role_and_label(Role::Button, label);
        button.scroll_to_me();
        rest(&mut self.harness);
        let button = self.harness.get_by_role_and_label(Role::Button, label);
        button.click();
        rest(&mut self.harness);
    }

    /// Presses Enter on the button `label`, which has the keyboard focus already.
    #[track_caller]
    fn enter(&mut self, label: &str) {
        self.expect_focus(label);
        keys(&mut self.harness, Modifiers::NONE, Key::Enter);
    }

    #[track_caller]
    fn expect_focus(&self, label: &str) {
        let button = self.harness.get_by_role_and_label(Role::Button, label);
        assert!(button.is_focused(), "the keyboard is not on “{label}”");
    }

    fn offers(&self, label: &str) -> bool {
        self.harness
            .query_by_role_and_label(Role::Button, label)
            .is_some()
    }

    fn area(&self) -> Area {
        self.harness.state().state().area
    }

    /// The folder of the open project.
    fn open_folder(&self) -> Option<PathBuf> {
        let project = self.harness.state().state().project.as_ref();
        project.map(|project| project.info.folder.clone())
    }

    /// What a screen reader heard last.
    fn said(&self) -> String {
        a11y::announcement(&self.harness.ctx).unwrap_or_default()
    }
}

/// Whether the last frame gave the window `command`.
fn commanded(harness: &Harness<'_, App>, command: &ViewportCommand) -> bool {
    let viewports = &harness.output().viewport_output;
    viewports
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(command))
}

/// The earlier application was never published. Where it was not, a button for its projects would
/// only make people wonder; whoever has such a project finds the action in the command palette.
#[test]
fn the_button_stands_only_where_the_earlier_application_was() {
    let count = |harness: &Harness<'_, App>, label: &str| {
        harness
            .query_all_by_role_and_label(Role::Button, label)
            .count()
    };
    for earlier in [false, true] {
        // The row of buttons stands above the recent projects or, if there is no room for those,
        // below the page.
        for size in [vec2(480.0, 360.0), WIDE] {
            let scratch = scratch_folder("old-button");
            english(&scratch, |_| {});
            let core = Arc::new(tiny_template().build());
            let services = on_computer(&scratch, core, earlier);
            let mut harness = harness_with(services, Areas::standard(), size);
            idle(&mut harness);
            assert_eq!(count(&harness, OPEN), 1, "{size:?}: the row is not there");
            let expected = usize::from(earlier);
            assert_eq!(count(&harness, TAKE_OVER), expected, "{size:?}, {earlier}");
            if size != WIDE {
                continue;
            }
            keys(&mut harness, Modifiers::CTRL, Key::K);
            harness
                .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
                .type_text("Take over old project");
            rest(&mut harness);
            keys(&mut harness, Modifiers::NONE, Key::Enter);
            assert!(
                shown_containing(&harness, "1. The old project"),
                "the palette does not lead to the page, {earlier}\n{:#?}",
                all_labels(&harness)
            );
        }
    }
}

#[test]
fn from_the_button_to_the_new_project_by_keyboard() {
    let mut lab = Lab::new("old-keys", &[old(), new()]);
    tab_to(&mut lab.harness, Role::Button, TAKE_OVER);
    lab.enter(TAKE_OVER);
    lab.expect("Take over an old project");
    lab.expect("that one stays exactly as it is");
    assert!(!lab.offers(START), "nothing was looked at yet");

    lab.enter(CHOOSE_OLD);
    assert_eq!(lab.said(), "Files found: 2");
    lab.expect("2 files are copied unchanged");
    // What is lost is seen without another click, with the reason.
    lab.expect("Taken over with losses: 1");
    lab.expect("The field mode (load, compose, attach, train) has no place");
    lab.expect("net.json");
    lab.expect("Not from the earlier application: 1");
    lab.expect("Not even copied: 1");
    lab.expect("Build output or version control.");
    lab.expect("Choose the new folder first.");
    assert!(!enabled(&lab.harness, START));
    assert_eq!(lab.core.calls(CoreMethod::TakeOverProject), 0);

    lab.enter(CHOOSE_NEW);
    lab.expect("The folder is empty. You can begin.");
    lab.enter(START);

    lab.expect("“Letters” is taken over");
    assert_eq!(lab.area(), Area::Start, "the report is to be seen");
    assert_eq!(lab.open_folder(), Some(new()));
    lab.expect("The new project is open for reading only");
    assert!(lab.offers("Approve…"), "the way every project has");
    lab.core.fake_old_project(|asked| {
        assert_eq!(asked.looked_at, [old()]);
        assert_eq!(asked.taken, [(old(), new(), "Letters".to_owned())]);
    });
    lab.enter("Look at the project");
    assert_eq!(lab.area(), Area::Design);
}

/// A file past a bound of the copies stands among what is not copied and nowhere else, and the
/// page says that the old folder is still needed for it.
#[test]
fn a_file_too_large_to_copy_stands_only_there_and_the_old_folder_is_to_be_kept() {
    const KEEP: &str = "Keep the old folder";
    let mut lab = Lab::new("old-too-large", &[old(), old()]);
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    lab.expect("Not even copied: 1");
    assert!(!shown_containing(&lab.harness, KEEP));

    lab.core.fake_old_project(|set| {
        let mut found = old_project();
        let films = ["film.bin", "music.bin"].map(|path| {
            let reason = NOT_OLD.to_owned();
            entry(path, Handling::Unknown { reason })
        });
        found.survey.files.extend(films);
        found.plan.too_large = vec!["film.bin".to_owned()];
        found.plan.past_total = vec!["music.bin".to_owned()];
        set.found = Some(found);
    });
    lab.click("Choose another old folder…");
    // The part of the files that are copied counts neither of them.
    lab.expect("Not from the earlier application: 1");
    lab.expect("Not even copied: 3");
    lab.expect("The file is larger than a copy may be.");
    lab.expect("All copies together would be larger than they may be.");
    lab.expect("film.bin");
    lab.expect("music.bin");
    lab.expect(KEEP);
}

#[test]
fn the_report_names_every_loss_and_every_text_that_names_this_computer() {
    let mut lab = Lab::new("old-report", &[old(), new()]);
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW, START] {
        lab.click(button);
    }
    // Before the project is passed on.
    lab.expect("Before you pass this project on, look into its folder legacy-import");
    lab.expect("a folder of this computer, the computer or its user: 3");
    lab.expect("nodes[0].params.source: <home>/letters");
    lab.expect("There are 2 more that are not listed here.");
    // What was lost, and why.
    lab.expect("The old graph trainer never read this field.");
    lab.expect("batch: 4");
    lab.expect("EL-LEGACY-005: line 3 holds no value");
    lab.expect("legacy-import/report.json");
    // What only some people need stands behind a fold.
    let reason = "The file has no name; the graph importer gives it this one.";
    assert!(!shown(&lab.harness, reason));
    lab.unfold("Advanced: what EasyLabs assumed: 1");
    lab.expect(reason);
    lab.unfold("Advanced: what became of every file: 2");
    lab.expect("No new file");

    // The way back, and again to the report as long as no other take-over begins.
    lab.click("Back to Start");
    assert!(!shown_containing(&lab.harness, "“Letters” is taken over"));
    lab.click(TAKE_OVER);
    lab.expect("“Letters” is taken over");
    lab.click("Take over another old project");
    lab.expect_focus(CHOOSE_OLD);
}

#[test]
fn once_it_is_approved_or_closed_the_report_says_so() {
    let other = PathBuf::from("other");
    let mut lab = Lab::new("old-approved", &[old(), new(), other.clone()]);
    create_project_in(&lab.core, &other);
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW, START] {
        lab.click(button);
    }
    lab.click("Approve…");
    lab.click("Approve");
    lab.expect("The project is approved. You can work with it.");
    assert!(!shown_containing(&lab.harness, "open for reading only"));

    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    assert_eq!(lab.open_folder(), Some(other));
    lab.expect("The new project is not open at the moment.");
    lab.click("Open the new project");
    assert_eq!(lab.open_folder(), Some(new()));
}

#[test]
fn looking_says_what_it_does_and_can_be_cancelled() {
    let mut lab = Lab::new("old-look", &[old(), old()]);
    lab.core.hold(CoreMethod::LookAtOldProject);
    lab.click(TAKE_OVER);
    lab.click_busy(CHOOSE_OLD);
    until(&mut lab.harness, "the old folder is read", |harness| {
        shown_containing(harness, "Looking through the old folder")
    });
    cancel_in_pane(&mut lab.harness);
    lab.expect_focus(CHOOSE_OLD);
    assert!(!shown_containing(&lab.harness, "What is taken over"));
    lab.core.release(CoreMethod::LookAtOldProject);
    lab.click(CHOOSE_OLD);
    lab.expect("Taken over with losses: 1");
    // The dialog is closed without a folder: the page stays as it is.
    lab.click("Choose another old folder…");
    lab.expect("Taken over with losses: 1");
    lab.expect_focus("Choose another old folder…");
    lab.click(CHOOSE_NEW);
    lab.expect("Choose the new folder first.");
    lab.expect_focus(CHOOSE_NEW);
}

#[test]
fn a_cancelled_take_over_leaves_its_folder_and_goes_on() {
    let mut lab = Lab::taking("old-cancel");
    assert!(!lab.offers(START), "it is not asked for twice");
    cancel_in_pane(&mut lab.harness);
    assert_eq!(lab.said(), "The take-over was stopped");
    lab.expect("The take-over was stopped");
    lab.expect(HALF);
    assert_eq!(lab.open_folder(), None);

    lab.core.release(CoreMethod::TakeOverProject);
    lab.enter(GO_ON);
    lab.expect("“Letters” is taken over");
    assert!(!shown_containing(&lab.harness, HALF));
    let taken = lab.core.fake_old_project(|asked| asked.taken.clone());
    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0], taken[1], "the same call goes on");
}

/// Closing breaks the take-over off, so the window asks first, whatever area it shows.
#[test]
fn closing_during_a_take_over_asks_before_it_breaks_it_off() {
    let mut lab = Lab::taking("old-close");
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num5);
    rest(&mut lab.harness);
    assert_eq!(lab.area(), Area::Compare);

    assert!(lab.ask_to_close(), "the window closes unasked");
    rest(&mut lab.harness);
    lab.expect(CLOSE);
    lab.expect("Copying the old files unchanged (1 of 2)");
    lab.expect("The old folder stays exactly as it is.");
    lab.expect_focus("Keep the window open");
    assert!(lab.ask_to_close(), "a second close passes the question");

    lab.click_busy("Keep the window open");
    assert!(!shown_containing(&lab.harness, CLOSE));
    let running = lab.harness.state().running_tasks();
    assert!(running.contains(&"task.take_over_project".to_owned()));

    assert!(lab.ask_to_close(), "it is asked about once only");
    rest(&mut lab.harness);
    let stop = lab
        .harness
        .get_by_role_and_label(Role::Button, "Stop and close");
    stop.click();
    until(&mut lab.harness, "the window closes", |harness| {
        commanded(harness, &ViewportCommand::Close)
    });
    // The close comes back from the system and is not asked about again.
    assert!(!lab.ask_to_close());
}

/// Nothing is left to break off then, and the report is what the person waited for: the
/// window opens the new project and stays.
#[test]
fn a_take_over_that_ends_while_the_window_asks_shows_its_report() {
    let mut lab = Lab::taking("old-close-ended");
    assert!(lab.ask_to_close());
    rest(&mut lab.harness);
    lab.expect(CLOSE);
    lab.core.release(CoreMethod::TakeOverProject);
    let closes = Cell::new(false);
    until(&mut lab.harness, "the report is shown", |harness| {
        closes.set(closes.get() || commanded(harness, &ViewportCommand::Close));
        shown_containing(harness, "“Letters” is taken over")
    });
    idle(&mut lab.harness);
    assert!(!closes.get(), "the window closes on the report");
    assert!(!shown_containing(&lab.harness, CLOSE));
    assert_eq!(lab.open_folder(), Some(new()));
}

#[test]
fn a_full_drive_says_what_helps_and_the_take_over_goes_on() {
    let mut lab = Lab::new("old-full", &[old(), new()]);
    let failure = CoreFailure::other("EL-LEGACY-017", "no room for a.bin");
    let method = CoreMethod::TakeOverProject;
    lab.core.set_failure(method, Some(failure));
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW, START] {
        lab.click(button);
    }
    lab.expect("The take-over stopped part way");
    lab.expect("The drive of the new folder is full.");
    lab.expect(HALF);
    lab.core.set_failure(method, None);
    lab.enter(GO_ON);
    lab.expect("“Letters” is taken over");
}

#[test]
fn a_project_taken_over_that_does_not_open_is_not_called_stopped() {
    let mut lab = Lab::new("old-not-opened", &[old(), new()]);
    let failure = CoreFailure::other("EL-CORE-175", "the settings are damaged");
    lab.core
        .set_failure(CoreMethod::TakeOverProject, Some(failure));
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW, START] {
        lab.click(button);
    }
    assert_eq!(lab.said(), "Taken over completely, but it cannot be opened");
    lab.expect("The project is taken over completely, but it cannot be opened.");
    lab.expect("Do not take the old project over again.");
    assert!(!shown_containing(&lab.harness, "stopped part way"));
    assert!(!shown_containing(&lab.harness, "Nothing is left"));
}

#[test]
fn a_folder_without_an_old_project_says_what_was_looked_for() {
    let mut lab = Lab::new("old-none", &[old()]);
    let failure = CoreFailure::other("EL-CORE-171", "no old project in old");
    let method = CoreMethod::LookAtOldProject;
    lab.core.set_failure(method, Some(failure));
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    lab.expect("This folder cannot be taken over");
    lab.expect("No old project was recognized in this folder.");
    lab.expect_focus("Choose another old folder…");
    assert!(!lab.offers(START));
    // Why it was not recognized stands with the technical details.
    lab.unfold("Technical details");
    lab.expect("EasyLabs looked for files that only the earlier application wrote");

    lab.core.set_failure(method, None);
    lab.click("Look again");
    lab.expect("Taken over with losses: 1");
    lab.core
        .fake_old_project(|asked| assert_eq!(asked.looked_at, [old(), old()]));
}

#[test]
fn a_new_folder_that_does_not_suit_is_refused_with_what_helps() {
    let mut lab = Lab::new("old-refused", &[old(), new(), new(), new(), new()]);
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    let mut choose = CHOOSE_NEW;
    for (code, what, why) in [
        (
            "EL-CORE-003",
            "The folder for the new project is not empty",
            "so that nothing that is already there",
        ),
        (
            "EL-CORE-172",
            "There is not enough free space on the drive",
            "they alone take more space",
        ),
        (
            "EL-LEGACY-010",
            "This folder cannot hold the new project",
            "may not lie inside each other",
        ),
    ] {
        let failure = CoreFailure::other(code, "refused");
        let method = CoreMethod::CheckNewFolder;
        lab.core.set_failure(method, Some(failure));
        lab.click(choose);
        lab.expect("The project cannot go into this folder");
        lab.expect(what);
        assert!(!enabled(&lab.harness, START), "{code}");
        lab.expect_focus(OTHER_NEW);
        // Why stands with the technical details.
        lab.unfold("Technical details");
        lab.expect(why);
        lab.core.set_failure(method, None);
        choose = OTHER_NEW;
    }
    lab.click(OTHER_NEW);
    assert!(enabled(&lab.harness, START));
}

/// What the page says once the project gets a new folder in the one chosen.
const OWN: &str = "The folder you chose holds other things, so EasyLabs makes this new one in it.";

/// Lets the core refuse `folder` for the new project with `code`.
fn refuse(lab: &Lab, folder: &Path, code: &str) {
    let refused = (folder.to_owned(), CoreFailure::other(code, "refused"));
    lab.core.fake_old_project(|set| set.refused.push(refused));
}

/// Most people keep their projects in one folder, the old one among them.
#[test]
fn the_folder_around_the_old_project_gets_a_new_one_beside_it() {
    let documents = scratch_folder("old-documents");
    let old = documents.join("Poems");
    fs::create_dir(&old).unwrap();
    let mut lab = Lab::new("old-beside", &[old.clone(), documents.clone()]);
    refuse(&lab, &documents, "EL-LEGACY-010");
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW] {
        lab.click(button);
    }
    let new = documents.join("Poems 2");
    lab.expect(OWN);
    lab.expect(&new.display().to_string());
    lab.enter(START);
    lab.expect("“Poems 2” is taken over");
    lab.core
        .fake_old_project(|asked| assert_eq!(asked.taken, [(old, new, "Poems 2".to_owned())]));
}

#[test]
fn the_new_folder_is_called_like_the_old_project_chosen_last() {
    let documents = scratch_folder("old-last");
    fs::write(documents.join("letter.txt"), "Dear reader").unwrap();
    let mut lab = Lab::new(
        "old-two",
        &[old(), documents.clone(), PathBuf::from("poems")],
    );
    refuse(&lab, &documents, "EL-CORE-003");
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW] {
        lab.click(button);
    }
    let folder = |name: &str| documents.join(name).display().to_string();
    lab.expect(OWN);
    lab.expect(&folder("old"));
    lab.click("Choose another old folder…");
    lab.expect(&folder("poems"));
    assert!(!shown_containing(&lab.harness, &folder("old")));
    assert!(enabled(&lab.harness, START));
}

/// A new folder in either of them would be no help: it lies in the old project as well, or in
/// a project of its own.
#[test]
fn the_old_folder_and_a_project_get_no_new_folder() {
    let old = scratch_folder("old-itself");
    fs::write(old.join("net.json"), "{}").unwrap();
    let inside = old.join(old.file_name().unwrap());
    let project = scratch_folder("old-into-project");
    fs::write(project.join(PROJECT_FILE), "").unwrap();
    let mut lab = Lab::new("old-no-place", &[old.clone(), old.clone(), project.clone()]);
    refuse(&lab, &old, "EL-LEGACY-010");
    refuse(&lab, &inside, "EL-LEGACY-010");
    refuse(&lab, &project, "EL-CORE-003");
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW] {
        lab.click(button);
    }
    lab.expect("Choose a folder that does not lie in the old one.");
    assert!(!shown_containing(
        &lab.harness,
        &inside.display().to_string()
    ));
    assert!(!enabled(&lab.harness, START));
    lab.click(OTHER_NEW);
    lab.expect("The folder for the new project is not empty");
    assert!(!shown_containing(&lab.harness, OWN));
    assert!(!enabled(&lab.harness, START));
}

#[test]
fn a_new_folder_with_a_stopped_take_over_goes_on_there() {
    let mut lab = Lab::new("old-half", &[old(), new()]);
    lab.core.fake_old_project(|set| set.unfinished.push(new()));
    for button in [TAKE_OVER, CHOOSE_OLD, CHOOSE_NEW] {
        lab.click(button);
    }
    lab.expect("This folder holds a take-over that stopped part way.");
    lab.enter(GO_ON);
    lab.expect("“Letters” is taken over");
}

/// Makes "Open project…" meet a folder without a project file that is `what`.
fn no_project(lab: &Lab, what: NoProject) {
    let failure = CoreFailure::other("EL-CORE-002", "no project in the folder");
    lab.core.set_failure(CoreMethod::OpenProject, Some(failure));
    lab.core.fake_old_project(|set| set.no_project = Some(what));
}

#[test]
fn opening_an_old_folder_offers_to_take_it_over() {
    let mut lab = Lab::new("old-open", &[old(), new()]);
    no_project(&lab, NoProject::OldProject);
    keys(&mut lab.harness, Modifiers::CTRL, Key::Num3);
    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    assert_eq!(lab.area(), Area::Start);
    lab.expect("The folder you wanted to open is a project of the earlier application.");
    lab.expect("Taken over with losses: 1");
    lab.core
        .fake_old_project(|asked| assert_eq!(asked.looked_at, [old()]));
    lab.enter(CHOOSE_NEW);
    lab.enter(START);
    lab.expect("“Letters” is taken over");
}

#[test]
fn opening_a_half_made_folder_asks_for_the_old_one_and_goes_on() {
    let mut lab = Lab::new("old-open-half", &[new(), old()]);
    no_project(&lab, NoProject::Unfinished);
    lab.core.fake_old_project(|set| set.unfinished.push(new()));
    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    lab.expect("The folder you wanted to open holds a take-over that stopped part way.");
    lab.enter(CHOOSE_OLD);
    // The new folder is known already.
    lab.expect("This folder holds a take-over that stopped part way.");
    lab.enter(GO_ON);
    lab.expect("“Letters” is taken over");
    assert_eq!(lab.open_folder(), Some(new()));
}

/// In a narrow window the projects stand behind a tab of their own, beside the page. The way to a
/// take-over begins there, with either button, and goes on on the page: it comes to the front, and
/// the keyboard goes along.
#[test]
fn in_a_narrow_window_the_page_comes_in_front_of_the_projects() {
    let change = |settings: &mut AppSettings| {
        settings.recent_projects = vec!["mine".to_owned()];
    };
    let mut lab = Lab::of_size("old-narrow", vec2(480.0, 640.0), change, &[old()]);
    lab.click("Recent projects");
    lab.click(TAKE_OVER);
    lab.expect_focus(CHOOSE_OLD);

    no_project(&lab, NoProject::OldProject);
    lab.click("Recent projects");
    lab.click(OPEN);
    lab.expect("The folder you wanted to open is a project of the earlier application.");
    lab.expect_focus(CHOOSE_NEW);
}

#[test]
fn opening_a_folder_another_window_takes_over_into_says_so() {
    let mut lab = Lab::new("old-open-running", &[new()]);
    no_project(&lab, NoProject::Running);
    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    lab.expect("The project could not be opened (EL-LEGACY-015)");
    assert!(!shown(&lab.harness, "Take over an old project"));
    assert_eq!(lab.core.calls(CoreMethod::LookAtOldProject), 0);
}

#[test]
fn opening_any_other_folder_fails_as_before() {
    let mut lab = Lab::new("old-open-other", &[old()]);
    no_project(&lab, NoProject::Unknown);
    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    lab.expect("The project could not be opened (EL-CORE-002)");
    assert!(!shown(&lab.harness, "Take over an old project"));
    assert_eq!(lab.core.calls(CoreMethod::LookAtOldProject), 0);
}

#[test]
fn a_long_list_shows_a_part_and_then_the_rest() {
    let mut lab = Lab::new("old-long", &[old()]);
    lab.core.fake_old_project(|set| {
        let names = (0..150).map(|number| format!("net-{number:03}.json"));
        let files = names.map(|name| with_losses(&name)).collect();
        set.found.as_mut().unwrap().survey.files = files;
    });
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    lab.expect("Taken over with losses: 150");
    // The reason stands above the files and counts as a line.
    lab.expect("net-098.json");
    assert!(!shown_containing(&lab.harness, "net-099.json"));
    tab_to(&mut lab.harness, Role::Button, "Show 51 more");
    lab.enter("Show 51 more");
    lab.expect("net-149.json");
    assert!(!lab.offers("Show 51 more"));
}

#[test]
fn names_of_an_old_folder_show_their_hidden_characters() {
    let mut lab = Lab::new("old-hidden", &[old()]);
    lab.core.fake_old_project(|set| {
        let files = vec![with_losses("invoice\u{202e}fdp.exe")];
        set.found.as_mut().unwrap().survey.files = files;
    });
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    lab.expect("invoice[U+202E]fdp.exe");
    assert!(!shown_containing(&lab.harness, "\u{202e}"));
}

#[test]
fn the_german_page_gives_every_reason_in_german() {
    let mut lab = Lab::in_language("old-german", Language::De, &[old(), new()]);
    lab.click("Altes Projekt übernehmen …");
    lab.click("Alten Ordner wählen …");
    lab.expect("Mit Verlusten übernommen: 1");
    lab.expect("Das Feld mode (laden, zusammensetzen, anhängen, trainieren) hat keinen Platz");
    lab.expect("Ergebnisse eines Programmbaus oder eine Versionsverwaltung.");
    lab.unfold("Nicht aus der früheren Anwendung: 1");
    lab.expect("Eine Datei mit diesem Namen oder dieser Endung hat die frühere Anwendung nie");
    lab.click("Neuen Ordner wählen …");
    lab.click("Projekt übernehmen");
    lab.expect("„Letters“ ist übernommen");
    lab.expect("Das alte Graphtraining hat dieses Feld nie gelesen.");
    lab.unfold("Erweitert: Was EasyLabs angenommen hat: 1");
    lab.expect("Die Datei hat keinen Namen; der Import für Graphen gibt ihr diesen.");
    for sentence in [NO_PLACE, NOT_OLD, LEFT_OUT, NEVER_READ, NO_NAME] {
        // The first letter is written large on the page.
        let english = shown_containing(&lab.harness, &sentence[1..]);
        assert!(!english, "{sentence}");
    }
}

#[test]
fn the_page_is_a_place_of_its_own_and_closes_nothing() {
    let project = PathBuf::from("mine");
    let mut lab = Lab::new("old-place", &[project.clone(), old()]);
    create_project_in(&lab.core, &project);
    keys(&mut lab.harness, Modifiers::CTRL, Key::O);
    assert_eq!(lab.open_folder().as_deref(), Some(Path::new("mine")));
    lab.click(TAKE_OVER);
    lab.click(CHOOSE_OLD);
    lab.expect("Taken over with losses: 1");
    assert_eq!(lab.open_folder(), Some(project), "the open project stays");
}
