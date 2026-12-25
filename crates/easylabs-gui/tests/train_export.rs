//! Exporting the model of a run from the list of runs: every state of the export, what can be
//! set, the way to the folder it made, and what is different for a run that trained an adapter.

mod common;
mod train_support;

use easylabs_egui_kit::a11y;
use easylabs_egui_kit::testing::{assert_named, region_rect};
use easylabs_gui::{ExternalOpener, FileDialogs, GuiError};
use easylabs_i18n::Language;
use easylabs_ir::{Event, EventLog, RunFileKind};
use easylabs_workbench::{
    CoreFailure, CoreMethod, ExportChoice, ExportInfo, ExportNaming, ExportedAdapter, ExportedFile,
    FakeExport, JobMessage, Milestone, RunId,
};
use egui::accesskit::Role;
use egui_kittest::Node;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use train_support::{Lab, Setup, checkpoint, interrupted, lab, standard, started, step};

const EXPORT: &str = "Export the selected run…";
/// The text of the run `run-old` in the list.
const RUN: &str = "run-old · interrupted";

/// An opener that notes what it hears and is asked for.
#[derive(Default)]
struct Noted {
    /// Whether it refuses to show a folder.
    refuses: AtomicBool,
    made: Mutex<Vec<PathBuf>>,
    shown: Mutex<Vec<PathBuf>>,
}

impl ExternalOpener for Noted {
    fn open_in_editor(&self, _project: &Path, _path: &Path) -> Result<(), GuiError> {
        Ok(())
    }

    fn show_folder(&self, folder: &Path) -> Result<(), GuiError> {
        self.shown.lock().unwrap().push(folder.to_owned());
        if self.refuses.load(Ordering::SeqCst) {
            return Err(GuiError::FolderNotShown {
                folder: folder.to_owned(),
                reason: "the file manager did not start".to_owned(),
            });
        }
        Ok(())
    }

    fn export_made(&self, export: &ExportInfo) {
        self.made.lock().unwrap().push(export.folder.clone());
    }
}

/// Dialogs that choose the project first and then what the test says.
struct Folders {
    answers: Mutex<Vec<Option<PathBuf>>>,
}

impl FileDialogs for Folders {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        self.answers.lock().unwrap().remove(0)
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

fn answer() -> ExportInfo {
    let file = |name: &str, bytes: u64| ExportedFile {
        name: name.to_owned(),
        bytes,
    };
    ExportInfo {
        folder: PathBuf::new(),
        step: 5,
        finished: false,
        naming: ExportNaming::Transformers,
        files: vec![
            file("model.safetensors", 2048),
            file("graph.json", 512),
            file("easylabs-export.json", 512),
        ],
        adapter: None,
    }
}

/// A run with checkpoints after the steps 3 and 5.
fn run_with_checkpoints() -> (easylabs_gui::areas::RunEntry, EventLog) {
    let (entry, mut log) = interrupted("run-old", 5);
    let JobMessage::Event(earlier) = checkpoint(3) else {
        unreachable!("a checkpoint is an event")
    };
    let at = log.events.len() - 1;
    log.events.insert(at, earlier);
    (entry, log)
}

/// A window whose core exports, with the run above and dialogs that give `folders`, each a
/// folder inside the scratch folder of the project.
fn exporting(test: &str, setup: Setup, folders: &[Option<&str>]) -> (Lab, Arc<Noted>) {
    let export = FakeExport {
        answer: Some(answer()),
        ..FakeExport::default()
    };
    exporting_run(test, setup, folders, run_with_checkpoints(), export)
}

/// The run above, which trained an adapter, in a window whose core says it is `progress` far
/// with an export and gives `file` as the adapter alone.
fn exporting_adapted(
    test: &str,
    setup: Setup,
    progress: Option<(u64, u64)>,
    file: Option<&str>,
) -> Lab {
    let (entry, mut log) = run_with_checkpoints();
    log.events.push(Event::File {
        step: 5,
        kind: RunFileKind::Adapter,
        file: "files/part1/adapter-step5.safetensors".to_owned(),
        sha256: "0".repeat(64),
        bytes: 256,
    });
    let export = FakeExport {
        answer: Some(ExportInfo {
            adapter: Some(ExportedAdapter {
                rank: 8,
                file: file.map(str::to_owned),
            }),
            ..answer()
        }),
        progress,
        ..FakeExport::default()
    };
    let folders = [Some("my-model"), Some("my-model")];
    exporting_run(test, setup, &folders, (entry, log), export).0
}

/// A window whose core exports as `export` says, with the run `run` in its list.
fn exporting_run(
    test: &str,
    setup: Setup,
    folders: &[Option<&str>],
    run: (easylabs_gui::areas::RunEntry, EventLog),
    export: FakeExport,
) -> (Lab, Arc<Noted>) {
    let scratch = common::scratch_folder(test);
    let project = common::project_folder(&scratch);
    let mut answers = vec![Some(project.clone())];
    answers.extend(
        folders
            .iter()
            .map(|name| name.map(|name| scratch.join(name))),
    );
    let dialogs = Arc::new(Folders {
        answers: Mutex::new(answers),
    });
    let opener = Arc::new(Noted::default());
    let noted = Arc::clone(&opener);
    let setup = Setup {
        folder: Some(project),
        core: Some(Box::new(move |builder| builder.fake_export(export))),
        services: Some(Box::new(move |services| {
            services.with_files(dialogs).with_opener(opener)
        })),
        ..setup
    };
    let lab = lab(test, setup, |core, recipe| {
        let (entry, log) = run;
        standard(core, recipe).with_run(entry, log, Some(10))
    });
    (lab, noted)
}

impl Lab {
    fn choose_run(&mut self) {
        self.harness.get_by_label_contains(RUN).scroll_to_me();
        self.harness.run();
        self.harness.get_by_label_contains(RUN).click();
        common::wait_until_idle(&mut self.harness);
    }

    fn can_export(&self) -> bool {
        !self
            .harness
            .get_by_role_and_label(Role::Button, EXPORT)
            .accesskit_node()
            .is_disabled()
    }

    /// The button "Cancel" above the list of runs; the status bar offers one too.
    #[track_caller]
    fn cancel_in_the_pane(&self) -> Node<'_> {
        let bar = region_rect(&self.harness, "Status bar").expect("the status bar is shown");
        self.harness
            .query_all_by_role_and_label(Role::Button, "Cancel")
            .find(|node| !bar.contains_rect(node.rect()))
            .expect("the merging can be cancelled at its place")
    }

    fn asked(&self) -> Vec<(RunId, PathBuf, ExportChoice)> {
        self.source.core.fake_export(|export| export.asked.clone())
    }

    /// Clicks the button `label` and draws frames until the window shows `text`, however many
    /// tasks follow each other until then.
    #[track_caller]
    fn click_until(&mut self, label: &str, text: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::Button, label)
            .click();
        self.harness.step();
        let since = Instant::now();
        while !self.shows(text) {
            assert!(since.elapsed() < common::PATIENCE, "never shown: {text}");
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
    }

    /// Exports the run on screen and waits until the window shows `text` and rests.
    #[track_caller]
    fn export_until(&mut self, text: &str) {
        self.click_until(EXPORT, text);
        common::wait_until_idle(&mut self.harness);
    }
}

#[test]
fn without_a_run_nothing_is_offered() {
    let lab = lab("export-none", Setup::default(), standard);
    lab.expect("No run yet");
    let button = lab.harness.query_by_role_and_label(Role::Button, EXPORT);
    assert!(button.is_none());
}

#[test]
fn without_a_run_on_screen_the_export_says_how_to_choose_one() {
    let (entry, log) = run_with_checkpoints();
    let lab = lab("export-choose", Setup::default(), |core, recipe| {
        standard(core, recipe)
            .with_run(entry, log, Some(10))
            .with_unreadable_logs()
    });
    assert!(!lab.can_export(), "no run is on screen");
    lab.expect("Choose a run in the list to export its model.");
}

#[test]
fn a_run_is_chosen_exported_and_its_folder_opened() {
    let (mut lab, opener) = exporting("export-done", Setup::default(), &[Some("my-model")]);
    lab.choose_run();
    assert!(lab.can_export());
    assert_named(&lab.harness);

    lab.export_until("Model exported");
    let asked = lab.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, RunId::new("run-old"));
    assert!(asked[0].1.ends_with("my-model"));
    assert_eq!(asked[0].2, ExportChoice::default(), "last one, no time");
    lab.expect("Model exported");
    lab.expect("Exported step 5 to my-model.");
    lab.expect("3 files, 3.0 KB: model.safetensors, graph.json, easylabs-export.json");
    lab.expect("The model is built like Llama");
    lab.expect("from the middle of the training");
    assert_named(&lab.harness);
    // Only the own name of the folder is shown, never the folders above it.
    let whole = asked[0].1.display().to_string();
    let named = lab
        .harness
        .query_all_by_label_contains("my-model")
        .filter_map(|node| {
            let node = node.accesskit_node();
            node.label().or_else(|| node.value())
        })
        .any(|text| text.contains(&whole));
    assert!(!named, "the folders above the export are shown");
    let state = lab.harness.state().state();
    assert!(state.milestones.contains(&Milestone::ExportedARun));

    lab.click("Open folder");
    let folder = asked[0].1.clone();
    assert_eq!(*opener.made.lock().unwrap(), std::slice::from_ref(&folder));
    assert_eq!(*opener.shown.lock().unwrap(), [folder]);
    lab.click("Close");
    assert!(!lab.shows("Model exported"));
}

/// People choose the folder they keep their things in. The model gets a folder of its own
/// there, which says what is in it.
#[test]
fn a_folder_with_something_in_it_gets_a_new_one_for_the_model() {
    let (mut lab, _) = exporting("export-own-folder", Setup::default(), &[Some("documents")]);
    let documents = lab.folder.with_file_name("documents");
    std::fs::create_dir_all(&documents).unwrap();
    std::fs::write(documents.join("letter.txt"), "Dear reader").unwrap();
    lab.choose_run();
    lab.export_until("Model exported");
    let project = lab.harness.state().state().project.as_ref().unwrap();
    let called = format!("{} run-old", project.info.file.name);
    assert_eq!(lab.asked()[0].1, documents.join(&called));
    lab.expect(&format!("Exported step 5 to {called}."));
}

#[test]
fn an_earlier_checkpoint_and_the_time_can_be_chosen() {
    let setup = Setup {
        expert: true,
        ..Setup::default()
    };
    let (mut lab, _) = exporting("export-options", setup, &[Some("early")]);
    lab.choose_run();
    lab.harness
        .get_by_role_and_label(Role::ComboBox, "Checkpoint")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::ComboBox, "Checkpoint")
        .click();
    lab.harness.run();
    lab.expect("After step 5");
    lab.click("After step 3");
    lab.harness
        .get_by_role_and_label(Role::CheckBox, "Record the time of the export")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::CheckBox, "Record the time of the export")
        .click();
    lab.harness.run();
    lab.export_until("Exported step 3 to early.");
    let expected = ExportChoice {
        step: Some(3),
        record_time: true,
    };
    assert_eq!(lab.asked()[0].2, expected);
}

#[test]
fn while_it_writes_the_window_says_that_it_cannot_be_cancelled() {
    let (mut lab, _) = exporting("export-writing", Setup::default(), &[Some("my-model")]);
    lab.choose_run();
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::ExportRun);
    lab.click_until(
        EXPORT,
        "Writing the model to my-model. This cannot be cancelled.",
    );
    assert!(lab.harness.state().is_busy());
    let button = lab.harness.query_by_role_and_label(Role::Button, EXPORT);
    assert!(button.is_none(), "one export at a time");
    core.release(CoreMethod::ExportRun);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Model exported");
}

/// The files of a run are read while its model is written.
#[test]
fn while_it_writes_the_run_cannot_be_deleted() {
    let (mut lab, _) = exporting("export-keeps", Setup::default(), &[Some("my-model")]);
    lab.choose_run();
    let kept_because = |lab: &Lab| {
        let delete = lab
            .harness
            .get_by_role_and_label(Role::Button, "Delete run…");
        let delete = delete.accesskit_node();
        delete.is_disabled().then(|| delete.description())
    };
    assert_eq!(kept_because(&lab), None);
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::ExportRun);
    lab.click_until(
        EXPORT,
        "Writing the model to my-model. This cannot be cancelled.",
    );
    let why = "This run is being exported right now. Wait until that is done.";
    assert_eq!(kept_because(&lab), Some(Some(why.to_owned())));
    core.release(CoreMethod::ExportRun);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Model exported");
    assert_eq!(kept_because(&lab), None);
}

#[test]
fn an_export_of_a_run_with_an_adapter_says_what_comes_of_it() {
    for (language, texts, start, done) in [
        (
            Language::En,
            [
                "This run trained an addition (LoRA). The export merges it with the model",
                "Beside it comes the addition alone in adapter.safetensors",
            ],
            EXPORT,
            [
                "The addition of rank 8 is added into the model.",
                "The addition alone is in adapter.safetensors.",
            ],
        ),
        (
            Language::De,
            [
                "Dieser Lauf hat eine Ergänzung (LoRA) trainiert.",
                "adapter.safetensors",
            ],
            "Gewählten Lauf exportieren …",
            [
                "Die Ergänzung mit Rang 8 ist in das Modell eingerechnet.",
                "Die Ergänzung allein liegt in adapter.safetensors.",
            ],
        ),
    ] {
        let setup = Setup {
            language,
            ..Setup::default()
        };
        let test = format!("export-adapter-{language:?}");
        // The newest run is chosen without a click.
        let mut lab = exporting_adapted(&test, setup, None, Some("adapter.safetensors"));
        for text in texts {
            lab.expect(text);
        }
        assert_named(&lab.harness);
        assert!(lab.asked().is_empty(), "it is said before the export");
        lab.click_until(start, done[0]);
        common::wait_until_idle(&mut lab.harness);
        lab.expect(done[1]);
        assert_named(&lab.harness);
    }
}

#[test]
fn a_run_without_an_adapter_says_nothing_of_merging() {
    let folders = [Some("my-model")];
    let (mut lab, _) = exporting("export-no-adapter", Setup::default(), &folders);
    lab.choose_run();
    assert!(!lab.shows("This run trained an addition"));
    lab.export_until("Model exported");
    assert!(!lab.shows("The addition"));
}

#[test]
fn merging_an_adapter_shows_how_far_it_is_and_can_be_cancelled() {
    let setup = Setup::default();
    let mut lab = exporting_adapted("export-merging", setup, Some((1, 4)), None);
    lab.choose_run();
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::ExportRun);
    let merging = "Merging the addition with the model, then writing to my-model…";
    lab.click_until(EXPORT, merging);
    let since = Instant::now();
    let is_at_a_quarter = |lab: &Lab| {
        lab.harness
            .query_all_by_role(Role::ProgressIndicator)
            .any(|bar| bar.accesskit_node().numeric_value() == Some(25.0))
    };
    while !is_at_a_quarter(&lab) {
        assert!(since.elapsed() < common::PATIENCE, "the bar never moved");
        std::thread::sleep(Duration::from_millis(5));
        lab.harness.step();
    }
    assert!(!lab.shows("This cannot be cancelled."));
    assert_named(&lab.harness);

    // The row of the task has just made the status bar higher, which moves the pane above
    // it: the button is clicked where it stands once the window rests.
    lab.cancel_in_the_pane().scroll_to_me();
    lab.harness.run();
    lab.cancel_in_the_pane().click();
    common::wait_until_idle(&mut lab.harness);
    let said = a11y::announcement(&lab.harness.ctx).unwrap_or_default();
    assert_eq!(said, "The export was cancelled. Nothing was written.");
    assert!(!lab.shows(merging) && !lab.shows("Model exported"));
    assert!(!lab.shows("The model was not exported"), "nothing failed");
    assert!(lab.can_export());

    core.release(CoreMethod::ExportRun);
    lab.export_until("Exported step 5 to my-model.");
    assert_eq!(lab.asked().len(), 2);
}

#[test]
fn once_the_adapter_is_merged_the_rest_is_written_to_its_end() {
    let setup = Setup::default();
    let file = Some("adapter.safetensors");
    let mut lab = exporting_adapted("export-merged", setup, Some((4, 4)), file);
    lab.choose_run();
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::ExportRun);
    lab.click_until(
        EXPORT,
        "Writing the model to my-model. This cannot be cancelled.",
    );
    core.release(CoreMethod::ExportRun);
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Model exported");
}

#[test]
fn a_missing_adapter_file_is_named_with_its_reason() {
    let mut lab = exporting_adapted("export-adapter-missing", Setup::default(), None, None);
    lab.choose_run();
    lab.export_until("Model exported");
    lab.expect("The addition of rank 8 is added into the model.");
    lab.expect("The addition alone is not there: this checkpoint was trained with an earlier");
    lab.expect("The merged model is complete.");
    assert!(!lab.shows("The addition alone is in"));
    assert_named(&lab.harness);
}

#[test]
fn no_folder_chosen_exports_nothing_and_says_nothing_failed() {
    let (mut lab, _) = exporting("export-no-folder", Setup::default(), &[None]);
    lab.choose_run();
    lab.click(EXPORT);
    assert!(lab.asked().is_empty());
    assert!(!lab.shows("The model was not exported"));
    assert!(lab.can_export());
}

#[test]
fn a_refused_folder_is_named_by_its_own_name_and_another_one_can_be_chosen() {
    let folders = [Some("lab"), Some("next-to-it")];
    let (mut lab, _) = exporting("export-refused", Setup::default(), &folders);
    lab.choose_run();
    let core = Arc::clone(&lab.source.core);
    let refusal = CoreFailure::other("EL-WEIGHTS-033", "it lies inside the project folder");
    core.set_failure(CoreMethod::ExportRun, Some(refusal));
    lab.export_until("The model was not exported");
    lab.expect("The export folder “lab” lies inside the project folder.");
    assert_named(&lab.harness);
    core.set_failure(CoreMethod::ExportRun, None);
    lab.click_until("Choose the folder again…", "Exported step 5 to next-to-it.");
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.shows("The model was not exported"));
}

#[test]
fn a_run_that_goes_on_and_one_without_a_checkpoint_say_why_they_cannot_be_exported() {
    let (mut lab, _) = exporting("export-running", Setup::default(), &[]);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    assert!(!lab.can_export());
    lab.expect("You can export the run once it is paused or finished.");
    lab.click("Pause");
    common::wait_until_idle(&mut lab.harness);
    assert!(!lab.can_export());
    lab.expect("This run has not saved its state yet");
}

/// Above the list stands why a run cannot be exported, or what can be set for its export.
/// Both take the same room: the run that is clicked does not slide away under the pointer.
#[test]
fn choosing_another_run_moves_no_run_of_the_list() {
    let top = |lab: &Lab| lab.harness.get_by_label_contains(RUN).rect().top();
    let (old, old_log) = run_with_checkpoints();
    let (mut new, mut new_log) = interrupted("run-new", 2);
    new.has_checkpoint = false;
    new_log.events.pop();
    let mut lab = lab("export-steady", Setup::default(), |core, recipe| {
        standard(core, recipe)
            .with_run(old, old_log, Some(10))
            .with_run(new, new_log, Some(10))
    });
    lab.harness.get_by_label_contains("run-new · ").click();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("This run has not saved its state yet");
    assert!(!lab.can_export());
    let before = top(&lab);
    lab.choose_run();
    assert!(lab.can_export());
    let moved = top(&lab) - before;
    assert!(moved.abs() < 0.5, "the run moved by {moved}");
}

/// The button exports the run chosen last, also while that one is still read and the one
/// before stands above the curve.
#[test]
fn the_export_is_about_the_chosen_run_before_that_one_is_read() {
    let (old, old_log) = run_with_checkpoints();
    let (mut new, mut new_log) = interrupted("run-new", 2);
    new.has_checkpoint = false;
    new_log.events.pop();
    let mut lab = lab("export-chosen", Setup::default(), |core, recipe| {
        standard(core, recipe)
            .with_run(old, old_log, Some(10))
            .with_run(new, new_log, Some(10))
    });
    lab.choose_run();
    assert!(lab.can_export());
    lab.source.hold_logs();
    lab.harness.get_by_label_contains("run-new · ").click();
    lab.harness.run_steps(3);
    lab.expect("Run run-old: ");
    assert!(!lab.can_export());
    lab.expect("This run has not saved its state yet");
    lab.source.let_logs_go();
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Run run-new: ");
    assert!(!lab.can_export());
}

#[test]
fn a_folder_that_does_not_open_leaves_its_path_to_copy() {
    let folders = [Some("my-model")];
    let (mut lab, opener) = exporting("export-unopened", Setup::default(), &folders);
    opener.refuses.store(true, Ordering::SeqCst);
    lab.choose_run();
    lab.export_until("Model exported");
    lab.click("Open folder");
    lab.expect("The model is exported, but its folder did not open");
    lab.expect("Copy the path");
    assert_named(&lab.harness);
}

#[test]
fn the_german_window_says_it_in_german() {
    let setup = Setup {
        language: Language::De,
        ..Setup::default()
    };
    let (mut lab, _) = exporting("export-german", setup, &[Some("mein-modell")]);
    lab.harness.get_by_label_contains("run-old · ").click();
    common::wait_until_idle(&mut lab.harness);
    lab.click_until("Gewählten Lauf exportieren …", "Modell exportiert");
    common::wait_until_idle(&mut lab.harness);
    lab.expect("Schritt 5 nach mein-modell exportiert.");
    lab.expect("Ordner öffnen");
}
