//! Folders of pictures, sounds and videos in the area Data: nothing there yet, reading, a
//! failed reading, what the window says before a folder is taken in, a folder that is too
//! large for the safety profile and what helps, the import with progress and cancel, its
//! result, a stopped import, and checking and removing a dataset. The core is the fake one.

mod common;
mod data_support;

use common::{WIDE, harness_with, home, open_project, project_folder, scratch_folder};
use data_support::{
    TestSource, all_labels, cancel_in_pane, click, dataset, details_show, enabled, english, idle,
    press_button, press_fold, rest, shown, shown_containing, tab_to, tiny_template, until,
};
use easylabs_egui_kit::{a11y, testing::assert_named};
use easylabs_gui::{App, Areas, DataArea, FileDialogs, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    Arrangement, Core, CoreFailure, CoreMethod, DatasetInfo, DetailsCount, FakeCore, FakeMedia,
    MediaBounds, MediaChoice, MediaDatasetInfo, MediaDatasets, MediaFolder, MediaImportInfo,
    MediaKind, MediaLabels, MediaSkip, Milestone, NewProject, SkippedFile, SplitIntegrity,
    TaskContext,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ADD: &str = "Add pictures, sounds or videos…";
const TAKE: &str = "Copy into the project";
const OTHER: &str = "Choose another folder…";
const NAME: &str = "Name of the dataset";
const NOT_YET: &str = "You cannot train with pictures, sounds and videos yet.";

/// Dialogs that choose the project first and then always the same folder of pictures.
struct Folders {
    project: Mutex<Option<PathBuf>>,
    /// The folder of pictures; without one, the person closes the dialog.
    pictures: Option<PathBuf>,
    /// The dialog for it waits for the person as long as this is set.
    is_open: Arc<AtomicBool>,
}

impl FileDialogs for Folders {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        if let Some(project) = self.project.lock().unwrap().take() {
            return Some(project);
        }
        while self.is_open.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.pictures.clone()
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

/// What a test starts from.
struct Setup {
    /// The profile the file of the project asks for; approved is "Learning".
    wish: SafetyProfile,
    media: FakeMedia,
    datasets: Vec<DatasetInfo>,
    language: Language,
    /// A call of the core that waits until the test releases it.
    held: Option<CoreMethod>,
    /// Experts see the whole part; others one closed line while there is nothing of it.
    arrangement: Arrangement,
    /// The folder of pictures the person chooses; without one, they close the dialog.
    folder: Option<PathBuf>,
    /// Set by a test while the dialog waits for the person.
    dialog_is_open: Arc<AtomicBool>,
}

impl Setup {
    fn with(media: FakeMedia) -> Self {
        Self {
            wish: SafetyProfile::Learning,
            media,
            datasets: Vec::new(),
            language: Language::En,
            held: None,
            arrangement: Arrangement::Expert,
            folder: Some(PathBuf::from("private/Holiday 2025")),
            dialog_is_open: Arc::default(),
        }
    }

    /// The window with the project open and the area Data in front, without waiting for the
    /// work that starts.
    fn open_busy(self, test: &str) -> Lab {
        let scratch = scratch_folder(test);
        let language = self.language;
        let arrangement = self.arrangement;
        english(&scratch, |settings| {
            settings.language = Some(language);
            settings.workspace.arrangement = arrangement;
        });
        let core = Arc::new(tiny_template().fake_media(self.media).build());
        let folder = project_folder(&scratch);
        let request = NewProject {
            template: "tiny".to_owned(),
            folder: folder.clone(),
            name: "Demo".to_owned(),
            profile: self.wish,
            language: Language::En,
        };
        core.create_project(&request, &TaskContext::detached())
            .unwrap();
        // A new project asks for "Standard" at least; one from elsewhere can ask for less.
        assert!(core.ask_for(&folder, self.wish));
        core.trust_project(&folder, SafetyProfile::Learning)
            .unwrap();
        if let Some(method) = self.held {
            core.hold(method);
        }
        let source = TestSource::new(self.datasets);
        let areas = Areas::standard().with(Box::new(DataArea::with_source(source)));
        let services = Services::new(core.clone(), home(&scratch))
            .with_files(Arc::new(Folders {
                project: Mutex::new(Some(folder)),
                pictures: self.folder,
                is_open: self.dialog_is_open,
            }))
            .with_fonts(Arc::new(NoFonts));
        let mut harness = harness_with(services, areas, WIDE);
        open_project(&mut harness);
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num3);
        rest(&mut harness);
        Lab { harness, core }
    }

    fn open(self, test: &str) -> Lab {
        let mut lab = self.open_busy(test);
        idle(&mut lab.harness);
        lab
    }
}

struct Lab {
    harness: Harness<'static, App>,
    core: Arc<FakeCore>,
}

impl Lab {
    #[track_caller]
    fn expect(&self, part: &str) {
        assert!(
            shown_containing(&self.harness, part),
            "not shown: {part}\n{:#?}",
            all_labels(&self.harness)
        );
    }

    #[track_caller]
    fn expect_none(&self, part: &str) {
        assert!(!shown_containing(&self.harness, part), "shown: {part}");
    }

    /// Clicks the button `label` and draws, without waiting for the task it starts.
    #[track_caller]
    fn click_busy(&mut self, label: &str) {
        assert!(enabled(&self.harness, label), "{label} is off");
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        rest(&mut self.harness);
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        rest(&mut self.harness);
    }

    /// What a screen reader heard last.
    fn said(&self) -> String {
        a11y::announcement(&self.harness.ctx).unwrap_or_default()
    }

    fn is_focused(&self, role: Role, label: &str) -> bool {
        self.harness.get_by_role_and_label(role, label).is_focused()
    }

    /// Presses the button `label` with the keyboard. The step of the core it begins, `method`,
    /// takes until the window was drawn meanwhile.
    #[track_caller]
    fn press_held(&mut self, label: &str, method: CoreMethod) {
        self.core.hold(method);
        tab_to(&mut self.harness, Role::Button, label);
        self.harness.key_press(Key::Enter);
        until(&mut self.harness, "the step runs", |harness| {
            !enabled(harness, label)
        });
        self.core.release(method);
        idle(&mut self.harness);
    }
}

/// A folder with `entries` files, for a project in the profile `profile`.
fn folder(entries: u64, profile: SafetyProfile) -> MediaFolder {
    MediaFolder {
        files: entries,
        entries,
        more: false,
        most: Some(profile.max_media_entries() as u64),
    }
}

fn pets() -> MediaDatasetInfo {
    MediaDatasetInfo {
        name: "pets".to_owned(),
        files: 3,
        bytes: 2048,
        kinds: vec![(MediaKind::Image, 2), (MediaKind::Audio, 1)],
        problem: None,
        beyond: None,
    }
}

/// A core that knows `datasets` and the stopped imports `unfinished`, and takes in a folder
/// of `entries` files.
fn media(datasets: Vec<MediaDatasetInfo>, unfinished: &[&str], entries: u64) -> FakeMedia {
    FakeMedia {
        list: Some(MediaDatasets {
            datasets,
            unfinished: unfinished.iter().map(|name| (*name).to_owned()).collect(),
        }),
        folder: Some(folder(entries, SafetyProfile::Learning)),
        import: Some(MediaImportInfo {
            dataset: pets(),
            skipped: vec![
                SkippedFile {
                    name: "notes.txt".to_owned(),
                    reason: MediaSkip::Unknown,
                },
                SkippedFile {
                    name: "huge.mp4".to_owned(),
                    reason: MediaSkip::TooLarge { limit: 1_000 },
                },
            ],
            skipped_count: 2,
            mismatched: Vec::new(),
            mismatched_count: 0,
            photo_details: DetailsCount {
                found: 1,
                ..DetailsCount::default()
            },
            unlabeled: 1,
        }),
        ..FakeMedia::default()
    }
}

#[test]
fn a_core_without_media_datasets_shows_nothing_of_them() {
    let lab = Setup::with(FakeMedia::default()).open("media-absent");
    lab.expect_none("Pictures, sounds and videos");
    lab.expect_none(ADD);
}

#[test]
fn with_nothing_there_the_list_says_what_to_do_and_what_does_not_work_yet() {
    let lab = Setup::with(media(Vec::new(), &[], 3)).open("media-empty");
    lab.expect("Pictures, sounds and videos");
    lab.expect("It cannot train with them yet.");
    lab.expect("Nothing here yet. Choose a folder");
    assert!(enabled(&lab.harness, ADD));
    assert_named(&lab.harness);
}

#[test]
fn the_list_is_read_with_a_note_and_again_after_a_failure() {
    let mut setup = Setup::with(media(vec![pets()], &[], 3));
    setup.held = Some(CoreMethod::MediaDatasets);
    let mut lab = setup.open_busy("media-reading");
    until(&mut lab.harness, "the list is being read", |harness| {
        shown_containing(harness, "Listing the pictures, sounds and videos")
    });
    let failure = CoreFailure::other("EL-DATA-011", "the folder data cannot be read");
    lab.core
        .set_failure(CoreMethod::MediaDatasets, Some(failure.clone()));
    // The held call was made before it was to fail, so it still answers.
    lab.core.release(CoreMethod::MediaDatasets);
    idle(&mut lab.harness);
    lab.expect("pets");

    let mut lab = {
        let lab = Setup::with(media(vec![pets()], &[], 3)).open_busy("media-failed");
        lab.core
            .set_failure(CoreMethod::MediaDatasets, Some(failure));
        lab
    };
    idle(&mut lab.harness);
    // Away and back: the list is read again each time the area comes to the front.
    for key in [Key::Num1, Key::Num3] {
        lab.harness.key_press_modifiers(Modifiers::CTRL, key);
        rest(&mut lab.harness);
        idle(&mut lab.harness);
    }
    lab.expect("could not be read");
    lab.core.set_failure(CoreMethod::MediaDatasets, None);
    click(&mut lab.harness, "Read the list again");
    lab.expect_none("could not be read");
    lab.expect("pets");
}

#[test]
fn before_a_folder_is_copied_the_window_says_how_much_it_holds_and_what_it_is_good_for() {
    let mut lab = Setup::with(media(Vec::new(), &[], 1_200)).open("media-form");
    click(&mut lab.harness, ADD);
    lab.expect(NOT_YET);
    lab.expect("This is what it gives you today");
    lab.expect("Folder “Holiday 2025”");
    lab.expect_none("private");
    lab.expect("Files: 1,200");
    lab.expect("Allowed at once (profile “Learning”): 2,000");
    lab.expect("The folder fits.");
    lab.expect("Photos and videos can contain where and when they were taken");
    assert_eq!(lab.said(), "The folder fits.");
    assert!(lab.is_focused(Role::TextInput, NAME));
    assert_eq!(lab.core.calls(CoreMethod::ImportMedia), 0);
    assert_named(&lab.harness);

    click(&mut lab.harness, TAKE);
    let asked = lab.core.fake_media(|media| media.asked.clone());
    let choice = MediaChoice {
        name: "holiday_2025".to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    };
    assert_eq!(asked, [(PathBuf::from("private/Holiday 2025"), choice)]);
    // The result, what is missing and why, and that training has to wait.
    assert_eq!(lab.said(), "“holiday_2025” is in the project. Files: 3");
    lab.expect("EasyLabs cannot train with pictures, sounds and videos yet.");
    lab.expect("Not taken in: 2");
    lab.expect("notes.txt: ");
    lab.expect("(EL-DATA-211)");
    lab.expect("huge.mp4: This file was skipped: it is larger than 1,000 bytes.");
    lab.expect("Pictures that probably contain such details: 1");
    lab.expect("because they are in no subfolder: 1");
    assert!(shown(&lab.harness, "holiday_2025"));
    let state = lab.harness.state().state();
    assert!(state.milestones.contains(&Milestone::ImportedMedia));
    assert_named(&lab.harness);
}

/// Somebody with 5,000 photos sees at once why it does not work and what to do. The
/// approval would not help in a project that asks for "Learning" itself, so it is not named.
#[test]
fn five_thousand_photos_are_refused_before_the_import_with_what_helps() {
    let mut lab = Setup::with(media(Vec::new(), &[], 5_000)).open("media-many");
    click(&mut lab.harness, ADD);
    let why = "Too much at once: the folder holds 5,000 files and subfolders, 2,000 are allowed.";
    lab.expect(why);
    assert_eq!(lab.said(), why);
    lab.expect("spread the files over at least 3 folders with at most 2,000 files");
    lab.expect("The limit comes from the safety profile “Learning”.");
    lab.expect_none("“Change limits…”");
    assert!(!enabled(&lab.harness, TAKE));
    lab.expect("This folder cannot be added like this.");
    assert!(lab.is_focused(Role::Button, OTHER), "what comes next");
    assert_eq!(lab.core.calls(CoreMethod::ImportMedia), 0);
}

/// The button at the bottom of the window that changes the limits of the project. Experts always
/// have it, the simple view where a limit stops the person.
fn changes_the_limits(lab: &Lab) -> bool {
    let button = lab
        .harness
        .query_by_role_and_label(Role::Button, "Change limits…");
    button.is_some()
}

#[test]
fn a_project_that_asks_for_too_little_is_told_where_to_ask_for_more() {
    let mut setup = Setup::with(media(Vec::new(), &[], 3_000));
    setup.arrangement = Arrangement::Simple;
    let mut lab = setup.open("media-ask-more");
    press_fold(&mut lab.harness, "Pictures, sounds and videos");
    click(&mut lab.harness, ADD);
    lab.expect("Write safety_profile = \"standard\" in its file easylabs.toml");
    lab.expect("click the name of the project at the top, then “Change limits…”");
    assert!(!changes_the_limits(&lab), "it would not help yet");
}

#[test]
fn a_freer_profile_is_named_with_its_button_and_the_folder_is_counted_again_after_it() {
    let mut setup = Setup::with(media(Vec::new(), &[], 3_000));
    setup.wish = SafetyProfile::Standard;
    setup.arrangement = Arrangement::Simple;
    let mut lab = setup.open("media-raise");
    press_fold(&mut lab.harness, "Pictures, sounds and videos");
    assert!(!changes_the_limits(&lab), "nothing is in the way yet");
    click(&mut lab.harness, ADD);
    lab.expect("the profile “Standard” allows 4,096 at once, and this folder then fits.");
    lab.expect("Click the name of the project at the top, then “Change limits…”");
    assert!(!enabled(&lab.harness, TAKE));

    let freer = folder(3_000, SafetyProfile::Standard);
    lab.core.fake_media(|media| media.folder = Some(freer));
    // It stands at the bottom of the window as well while the limit is in the way.
    click(&mut lab.harness, "Change limits…");
    lab.harness
        .get_by_role_and_label(Role::RadioButton, "Standard")
        .click_accesskit();
    rest(&mut lab.harness);
    click(&mut lab.harness, "Change");
    lab.expect("The folder fits.");
    lab.expect("Allowed at once (profile “Standard”): 4,096");
    assert!(enabled(&lab.harness, TAKE));
    assert_eq!(lab.core.calls(CoreMethod::InspectMedia), 2);
}

#[test]
fn an_empty_folder_and_one_that_cannot_be_counted_are_not_taken_in() {
    let mut lab = Setup::with(media(Vec::new(), &[], 0)).open("media-no-files");
    click(&mut lab.harness, ADD);
    lab.expect("There are no files in this folder.");
    assert!(!enabled(&lab.harness, TAKE));

    lab.core.set_failure(
        CoreMethod::InspectMedia,
        Some(CoreFailure::other("EL-DATA-037", "it is a link")),
    );
    click(&mut lab.harness, OTHER);
    lab.expect("The folder could not be counted");
    lab.expect("The folder “Holiday 2025” is a link or a junction");
    lab.core.set_failure(CoreMethod::InspectMedia, None);
    let some = folder(2, SafetyProfile::Learning);
    lab.core.fake_media(|media| media.folder = Some(some));
    click(&mut lab.harness, "Count again");
    lab.expect("The folder fits.");
}

#[test]
fn counting_can_be_cancelled_and_done_again() {
    let mut lab = Setup::with(media(Vec::new(), &[], 3)).open("media-count");
    lab.core.hold(CoreMethod::InspectMedia);
    lab.click_busy(ADD);
    until(&mut lab.harness, "the folder is being counted", |harness| {
        shown(harness, "You can copy as soon as the folder is counted.")
    });
    cancel_in_pane(&mut lab.harness);
    lab.expect("The folder was not counted to its end.");
    assert!(!enabled(&lab.harness, TAKE));
    lab.core.release(CoreMethod::InspectMedia);
    click(&mut lab.harness, "Count again");
    lab.expect("The folder fits.");
}

#[test]
fn a_name_that_does_not_work_or_is_taken_is_refused_beside_the_field() {
    let mut setup = Setup::with(media(vec![pets()], &[], 3));
    setup.datasets = vec![dataset("stories", &[("train", SplitIntegrity::Verified)])];
    let mut lab = setup.open("media-name");
    click(&mut lab.harness, ADD);
    for (typed, reason) in [
        ("Pets", "The project already has this name."),
        ("stories", "The project already has this name."),
        ("my pets", "This name does not work."),
        ("con", "This name does not work."),
    ] {
        lab.harness
            .get_by_role_and_label(Role::TextInput, NAME)
            .focus();
        rest(&mut lab.harness);
        lab.harness.key_press_modifiers(common::CTRL, Key::A);
        rest(&mut lab.harness);
        lab.harness
            .get_by_role_and_label(Role::TextInput, NAME)
            .type_text(typed);
        rest(&mut lab.harness);
        lab.expect(reason);
        assert!(!enabled(&lab.harness, TAKE), "{typed}");
    }
}

#[test]
fn an_import_shows_that_it_copies_and_can_be_cancelled() {
    let mut lab = Setup::with(media(Vec::new(), &[], 3)).open("media-cancel");
    click(&mut lab.harness, ADD);
    lab.core.hold(CoreMethod::ImportMedia);
    lab.click_busy(TAKE);
    until(&mut lab.harness, "the folder is being copied", |harness| {
        shown(harness, "Copying the folder into the project…")
    });
    lab.expect("The folder is being copied. You can cancel in the list of datasets.");
    assert!(!enabled(&lab.harness, TAKE));
    cancel_in_pane(&mut lab.harness);
    assert_eq!(lab.said(), "Adding was cancelled.");
    // The form is still there, for another try.
    assert!(enabled(&lab.harness, TAKE));
    lab.core.release(CoreMethod::ImportMedia);
    click(&mut lab.harness, TAKE);
    lab.expect("“holiday_2025” is in the project.");
}

#[test]
fn a_refused_import_keeps_the_form_and_says_why() {
    let mut lab = Setup::with(media(Vec::new(), &[], 3)).open("media-refused");
    click(&mut lab.harness, ADD);
    for (code, what) in [
        ("EL-DATA-036", "The folder “Holiday 2025” holds no picture"),
        ("EL-DATA-038", "hold more than 2,000 entries"),
        ("EL-DATA-019", "The dataset “holiday_2025” was not finished"),
    ] {
        let failure = CoreFailure::other(code, "details");
        lab.core.set_failure(CoreMethod::ImportMedia, Some(failure));
        click(&mut lab.harness, TAKE);
        lab.expect("The folder was not added");
        lab.expect(what);
    }
    // What an earlier import of this name left is removed right here.
    lab.core.fake_media(|media| {
        let list = media.list.as_mut().unwrap();
        list.unfinished.push("holiday_2025".to_owned());
    });
    lab.core.set_failure(CoreMethod::ImportMedia, None);
    click(&mut lab.harness, "Remove what is left of “holiday_2025”");
    assert_eq!(lab.said(), "What was left is removed. Files deleted: 1");
    lab.expect_none("The folder was not added");
    click(&mut lab.harness, TAKE);
    lab.expect("“holiday_2025” is in the project.");
}

#[test]
fn what_stopped_imports_left_is_named_and_removed_one_by_one() {
    let lab_media = media(vec![pets()], &["birds", "dogs"], 3);
    let mut lab = Setup::with(lab_media).open("media-stopped");
    lab.expect("“birds” was not finished");
    lab.expect("“dogs” was not finished");
    click(&mut lab.harness, "Remove what is left of “birds”");
    lab.expect_none("“birds” was not finished");
    lab.expect("“dogs” was not finished");

    let failure = CoreFailure::other("EL-DATA-025", "data/dogs/notes.md");
    lab.core
        .set_failure(CoreMethod::RemoveMediaLeftovers, Some(failure));
    click(&mut lab.harness, "Remove what is left of “dogs”");
    lab.expect("What is left could not be removed");
    lab.expect("“dogs” was not finished");
    // The words of the announcement stay; the card goes.
    click(&mut lab.harness, "Close");
    let close = lab
        .harness
        .query_by_role_and_label(Role::Button, "Close")
        .is_some();
    assert!(!close);
}

#[test]
fn a_dataset_is_checked_and_a_failed_step_says_so() {
    let mut lab = Setup::with(media(vec![pets()], &[], 3)).open("media-check");
    click(&mut lab.harness, "pets");
    lab.expect("Added and checked. EasyLabs cannot train with pictures, sounds and videos yet.");
    lab.expect("Pictures: 2");
    lab.expect("Sounds: 1");
    lab.expect("Size together: 2.0 KB");
    assert_named(&lab.harness);

    lab.core.hold(CoreMethod::CheckMedia);
    lab.click_busy("Check the files");
    until(&mut lab.harness, "the check runs", |harness| {
        shown_containing(harness, "Comparing the files with their checksums")
    });
    lab.expect("Something is still going on here.");
    lab.core.release(CoreMethod::CheckMedia);
    idle(&mut lab.harness);
    lab.expect("All files are unchanged. Checked: 3 · 2.0 KB");
    click(&mut lab.harness, "Close");
    lab.expect_none("Checked: 3");

    let changed = CoreFailure::other("EL-DATA-024", "a file changed");
    lab.core.set_failure(CoreMethod::CheckMedia, Some(changed));
    click(&mut lab.harness, "Check the files");
    lab.expect("The check failed");
    let refused = CoreFailure::other("EL-DATA-024", "a file changed");
    lab.core
        .set_failure(CoreMethod::DescribeMedia, Some(refused));
    click(&mut lab.harness, "Look closer");
    lab.expect("The dataset could not be summed up");
}

#[test]
fn a_dataset_is_removed_only_after_a_question_whose_safe_answer_has_the_focus() {
    let mut lab = Setup::with(media(vec![pets()], &[], 3)).open("media-remove");
    click(&mut lab.harness, "pets");
    click(&mut lab.harness, "Remove…");
    lab.expect("Remove “pets”? The copies in the project are deleted (3).");
    assert!(lab.is_focused(Role::Button, "Keep"));
    click(&mut lab.harness, "Keep");
    assert_eq!(lab.core.calls(CoreMethod::RemoveMedia), 0);
    lab.expect_none("Remove “pets”?");

    click(&mut lab.harness, "Remove…");
    click(&mut lab.harness, "Delete the copies");
    assert_eq!(lab.core.calls(CoreMethod::RemoveMedia), 1);
    assert_eq!(lab.said(), "“pets” is removed from the project.");
    lab.expect("Nothing here yet.");
    assert!(lab.is_focused(Role::Button, ADD));
}

#[test]
fn a_broken_dataset_is_listed_with_its_reason_and_offers_no_step() {
    let broken = MediaDatasetInfo {
        files: 0,
        bytes: 0,
        kinds: Vec::new(),
        problem: Some(CoreFailure::other("EL-DATA-031", "version 99")),
        ..pets()
    };
    let mut lab = Setup::with(media(vec![broken], &[], 3)).open("media-broken");
    lab.expect("This dataset cannot be used");
    click(&mut lab.harness, "pets");
    assert!(details_show(&mut lab.harness, "EL-DATA-031"));
    lab.expect_none("Check the files");
}

#[test]
fn a_dataset_larger_than_the_profile_allows_says_so_and_can_be_checked_and_removed() {
    for (language, title, sentence, check, remove, remove_now) in [
        (
            Language::En,
            "This dataset is larger than the profile allows",
            "4,096 files with 68,719,476,736 bytes are allowed.",
            "Check the files",
            "Remove…",
            "Delete the copies",
        ),
        (
            Language::De,
            "Dieser Datensatz ist größer, als das Profil erlaubt",
            "Erlaubt sind 4.096 Dateien mit 68.719.476.736 Bytes.",
            "Dateien prüfen",
            "Entfernen …",
            "Kopien löschen",
        ),
    ] {
        let large = MediaDatasetInfo {
            files: 5_000,
            kinds: Vec::new(),
            problem: Some(CoreFailure::other("EL-DATA-042", "too many files")),
            beyond: Some(MediaBounds {
                files: 4_096,
                bytes: 64 << 30,
            }),
            ..pets()
        };
        let mut setup = Setup::with(media(vec![large], &[], 3));
        setup.language = language;
        let mut lab = setup.open("media-beyond");
        click(&mut lab.harness, "pets");
        lab.expect(title);
        lab.expect(sentence);
        lab.expect_none("[missing");
        assert_named(&lab.harness);
        click(&mut lab.harness, check);
        assert_eq!(lab.core.calls(CoreMethod::CheckMedia), 1);
        click(&mut lab.harness, remove);
        click(&mut lab.harness, remove_now);
        assert_eq!(lab.core.calls(CoreMethod::RemoveMedia), 1);
    }
}

#[test]
fn text_and_media_share_the_detail_pane() {
    let mut setup = Setup::with(media(vec![pets()], &[], 3));
    setup.datasets = vec![dataset("stories", &[("train", SplitIntegrity::Verified)])];
    let mut lab = setup.open("media-and-text");
    click(&mut lab.harness, "pets");
    lab.expect("Size together");
    click(&mut lab.harness, "stories");
    lab.expect_none("Size together");
    lab.expect("Train with this");
    click(&mut lab.harness, ADD);
    lab.expect_none("Train with this");
    lab.expect(NOT_YET);
    click(&mut lab.harness, "Do not add");
    lab.expect_none(NOT_YET);
    assert!(lab.is_focused(Role::Button, ADD));
}

#[test]
fn the_whole_way_goes_with_the_keyboard_alone() {
    let mut lab = Setup::with(media(Vec::new(), &[], 3)).open("media-keyboard");
    press_button(&mut lab.harness, ADD);
    tab_to(&mut lab.harness, Role::RadioButton, "No label");
    lab.harness.key_press(Key::Space);
    rest(&mut lab.harness);
    press_button(&mut lab.harness, TAKE);
    let asked = lab.core.fake_media(|media| media.asked.clone());
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, Path::new("private/Holiday 2025"));
    assert_eq!(asked[0].1.labels, MediaLabels::None);
    press_button(&mut lab.harness, "Remove…");
    press_button(&mut lab.harness, "Delete the copies");
    assert_eq!(lab.core.calls(CoreMethod::RemoveMedia), 1);
}

/// In a narrow window the list and the details are tabs. What a step leads to is seen at once, and
/// the keyboard is there.
#[test]
fn a_narrow_window_shows_what_every_step_on_a_folder_leads_to() {
    let mut lab = Setup::with(media(Vec::new(), &[], 3)).open("media-narrow");
    lab.harness.set_size(vec2(640.0, 700.0));
    rest(&mut lab.harness);
    press_button(&mut lab.harness, ADD);
    lab.expect("Folder “Holiday 2025”");
    assert!(lab.is_focused(Role::TextInput, NAME));
    press_button(&mut lab.harness, "Do not add");
    assert!(lab.is_focused(Role::Button, ADD));

    press_button(&mut lab.harness, ADD);
    press_button(&mut lab.harness, TAKE);
    lab.expect("Not taken in: 2");
    assert!(lab.is_focused(Role::Heading, "holiday_2025"));
    press_button(&mut lab.harness, "Remove…");
    press_button(&mut lab.harness, "Delete the copies");
    assert!(lab.is_focused(Role::Button, ADD));
}

/// The button of a step is off while it runs, and an answer that is closed takes its button along.
/// The keyboard stays with the dataset, not at the top of the window.
#[test]
fn the_keyboard_stays_with_the_dataset_through_every_step() {
    let mut lab = Setup::with(media(vec![pets()], &[], 3)).open("media-keyboard-stays");
    press_button(&mut lab.harness, "pets");
    for (step, method) in [
        ("Check the files", CoreMethod::CheckMedia),
        ("Look closer", CoreMethod::DescribeMedia),
    ] {
        lab.press_held(step, method);
        assert!(lab.is_focused(Role::Heading, "pets"), "after “{step}”");
        press_button(&mut lab.harness, "Close");
        assert!(lab.is_focused(Role::Heading, "pets"), "“{step}” is closed");
    }
    press_button(&mut lab.harness, "Remove…");
    press_button(&mut lab.harness, "Keep");
    assert!(lab.is_focused(Role::Button, "Remove…"));

    let failure = CoreFailure::other("EL-DATA-038", "details");
    lab.core.set_failure(CoreMethod::ImportMedia, Some(failure));
    press_button(&mut lab.harness, ADD);
    lab.press_held(TAKE, CoreMethod::ImportMedia);
    lab.expect("The folder was not added");
    assert!(lab.is_focused(Role::Heading, "Add pictures, sounds or videos"));
}

/// The button is gone while the dialog waits, and comes back with the keyboard on it.
#[test]
fn a_dialog_closed_without_a_folder_leads_back_to_the_button() {
    let mut setup = Setup::with(media(Vec::new(), &[], 3));
    setup.folder = None;
    let dialog = Arc::clone(&setup.dialog_is_open);
    let mut lab = setup.open("media-no-folder");
    dialog.store(true, Ordering::SeqCst);
    tab_to(&mut lab.harness, Role::Button, ADD);
    lab.harness.key_press(Key::Enter);
    until(&mut lab.harness, "the dialog is open", |harness| {
        shown(harness, "Choose a folder in the dialog…")
    });
    dialog.store(false, Ordering::SeqCst);
    idle(&mut lab.harness);
    assert!(lab.is_focused(Role::Button, ADD));
    lab.expect_none(NOT_YET);
}

#[test]
fn the_form_speaks_german_without_a_gap() {
    let mut setup = Setup::with(media(Vec::new(), &[], 5_000));
    setup.language = Language::De;
    let mut lab = setup.open("media-german");
    click(&mut lab.harness, "Bilder, Töne oder Videos hinzufügen …");
    lab.expect("Mit Bildern, Tönen und Videos kannst du noch nicht trainieren.");
    lab.expect("Der Ordner enthält 5.000 Dateien und Unterordner, erlaubt sind 2.000.");
    lab.expect("Teile die Dateien auf mindestens 3 Ordner");
    lab.expect_none("[missing");
    lab.expect_none("media.");
    assert_named(&lab.harness);
}

#[test]
fn while_there_are_none_the_simple_view_keeps_pictures_and_sounds_behind_one_line() {
    let mut empty = Setup::with(media(Vec::new(), &[], 3));
    empty.arrangement = Arrangement::Simple;
    let mut lab = empty.open("media-folded");
    lab.expect("Pictures, sounds and videos");
    lab.expect_none(ADD);
    press_fold(&mut lab.harness, "Pictures, sounds and videos");
    lab.expect("Collecting and checking works already, training does not yet.");
    lab.expect(ADD);

    let mut there = Setup::with(media(vec![pets()], &[], 3));
    there.arrangement = Arrangement::Simple;
    let lab = there.open("media-there");
    lab.expect(ADD);
    lab.expect("pets");
}
