//! Helpers for the tests of the area Data: a source of datasets the test controls, file
//! dialogs that answer at once, a window on Data with a project open, and ways to reach a
//! control by pointer or by keyboard alone.

#![allow(dead_code)]

use crate::common::{
    asks_no_frame, create_project_in, fake_core, harness_with, open_project, project_folder,
    save_settings, services_of, wait_until_idle,
};
use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};
use easylabs_gui::{App, Areas, DataArea, DataViewLimits, DatasetSource, FileDialogs};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, SCHEMA_VERSION};
use easylabs_workbench::{
    AppSettings, Core, CoreFailure, DatasetAdded, DatasetInfo, DatasetPreview, DatasetUse,
    Difficulty, FakeCore, FakeCoreBuilder, HeldOut, HeldParts, HoldOut, LocalizedText, PartReport,
    ProjectInfo, SplitIntegrity, SplitUnit, TaskContext, TemplateInfo, UnusableDatasets, WbError,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::{Harness, Node};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The most Tab presses a test allows to reach one control.
const MOST_TABS: usize = 400;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A dataset `name` whose parts have the states of `parts`; every part is 2 KB of text.
pub fn dataset(name: &str, parts: &[(&str, SplitIntegrity)]) -> DatasetInfo {
    DatasetInfo {
        file: format!("data/{name}.json"),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format: DatasetFormat::Text,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: parts
                .iter()
                .map(|(part, _)| DatasetSplit {
                    name: (*part).to_owned(),
                    file: format!("data/{name}/{part}.txt"),
                    sha256: "ab".repeat(32),
                    bytes: 2048,
                })
                .collect(),
        },
        splits: parts
            .iter()
            .map(|(part, state)| ((*part).to_owned(), state.clone()))
            .collect(),
    }
}

/// A source of datasets whose answers the test sets and whose work it can hold.
#[derive(Default)]
pub struct TestSource {
    datasets: Mutex<Vec<DatasetInfo>>,
    previews: Mutex<BTreeMap<(String, String), Vec<String>>>,
    /// While set, the listing fails.
    pub fail_listing: AtomicBool,
    /// While set, the listing waits (until released or cancelled).
    pub hold_listing: AtomicBool,
    /// While set, the preview waits (until released or cancelled).
    pub hold_preview: AtomicBool,
    /// While set, the import waits after its first step (until released or cancelled).
    pub hold_import: AtomicBool,
    /// While set, the import fails.
    pub fail_import: AtomicBool,
    /// While set, a removal ends halfway: the dataset is not listed any more, and what is left
    /// of it is.
    pub stop_removal: AtomicBool,
    /// The names of the datasets a stopped step left something of.
    unfinished: Mutex<Vec<String>>,
    /// What uses every dataset; nothing if not set.
    used: Mutex<DatasetUse>,
    /// The calls, in order: `datasets`, `import story.txt`, `preview story/train 20`.
    calls: Mutex<Vec<String>>,
    /// How many imports started.
    pub imports: AtomicUsize,
}

impl TestSource {
    /// A source with `datasets` and no entries.
    pub fn new(datasets: Vec<DatasetInfo>) -> Arc<Self> {
        let source = Self::default();
        *lock(&source.datasets) = datasets;
        Arc::new(source)
    }

    /// Holds `datasets` from now on: something changed them behind the back of the window.
    pub fn holds(&self, datasets: Vec<DatasetInfo>) {
        *lock(&self.datasets) = datasets;
    }

    /// The same source with `entries` for `part` of `dataset`.
    pub fn entries(self: &Arc<Self>, dataset: &str, part: &str, entries: &[&str]) {
        lock(&self.previews).insert(
            (dataset.to_owned(), part.to_owned()),
            entries.iter().map(|entry| (*entry).to_owned()).collect(),
        );
    }

    /// Says that `used` uses every dataset.
    pub fn used_by(&self, used: DatasetUse) {
        *lock(&self.used) = used;
    }

    /// The calls so far.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    fn call(&self, call: String) {
        lock(&self.calls).push(call);
    }

    /// The names of the datasets it holds.
    pub fn names(&self) -> Vec<String> {
        lock(&self.datasets)
            .iter()
            .map(|dataset| dataset.manifest.name.clone())
            .collect()
    }
}

/// What becomes of the part of `lines` to hold back, as the core does it: a file of one block
/// of lines cannot be divided, of a longer one the last lines are held back.
fn divided(lines: &[&str], hold_out: HoldOut) -> HeldOut {
    const BLOCK: usize = 4;
    let units = lines.len().div_ceil(BLOCK) as u64;
    if units < 2 {
        return HeldOut::TooFew { units };
    }
    let held = (lines.len() * usize::from(hold_out.per_mille) / 1000).max(1);
    let (train, validation) = lines.split_at(lines.len() - held);
    let part = |lines: &[&str]| PartReport {
        units: lines.len().div_ceil(BLOCK) as u64,
        entries: lines.len() as u64,
        bytes: lines.iter().map(|line| line.len() as u64 + 1).sum(),
    };
    HeldOut::Parts(HeldParts {
        unit: SplitUnit::Lines(BLOCK as u64),
        train: part(train),
        validation: part(validation),
    })
}

/// Waits while `hold` is set; stops with "cancelled" when `task` is cancelled.
fn wait_while(hold: &AtomicBool, task: &TaskContext) -> Result<(), CoreFailure> {
    while hold.load(Ordering::SeqCst) {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if task.is_cancelled() {
        return Err(WbError::Cancelled.into());
    }
    Ok(())
}

impl DatasetSource for TestSource {
    fn available(&self) -> bool {
        true
    }

    fn datasets(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        self.call("datasets".to_owned());
        wait_while(&self.hold_listing, task)?;
        if self.fail_listing.load(Ordering::SeqCst) {
            return Err(CoreFailure::other(
                "EL-DATA-011",
                "the folder data cannot be read",
            ));
        }
        Ok(lock(&self.datasets).clone())
    }

    fn unusable_datasets(
        &self,
        _project: &ProjectInfo,
        _task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        Ok(UnusableDatasets {
            unfinished: lock(&self.unfinished).clone(),
            ..UnusableDatasets::default()
        })
    }

    fn remove_unfinished(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        _task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        lock(&self.unfinished).retain(|name| name != dataset);
        Ok(1)
    }

    fn dataset_use(
        &self,
        _project: &ProjectInfo,
        _dataset: &str,
        _task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        Ok(lock(&self.used).clone())
    }

    fn remove_dataset(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        _task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.call(format!("remove {dataset}"));
        lock(&self.datasets).retain(|known| known.manifest.name != dataset);
        if self.stop_removal.load(Ordering::SeqCst) {
            lock(&self.unfinished).push(dataset.to_owned());
            let message = "another program holds a file of it";
            return Err(CoreFailure::other("EL-DATA-010", message));
        }
        Ok(2)
    }

    fn import_dataset(
        &self,
        _project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let name = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.call(format!(
            "import {}",
            file.file_name().unwrap_or_default().to_string_lossy()
        ));
        self.imports.fetch_add(1, Ordering::SeqCst);
        task.report(1, Some(4), None);
        wait_while(&self.hold_import, task)?;
        task.report(3, Some(4), None);
        if self.fail_import.load(Ordering::SeqCst) {
            return Err(CoreFailure::other(
                "EL-DATA-102",
                "the file starts with a byte order mark",
            ));
        }
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let entries: Vec<&str> = text.lines().collect();
        let held_out = hold_out.map(|hold_out| divided(&entries, hold_out));
        let made = if let Some(HeldOut::Parts(parts)) = &held_out {
            let verified = SplitIntegrity::Verified;
            let both = [("train", verified.clone()), ("validation", verified)];
            let mut made = dataset(&name, &both);
            made.manifest.splits[0].bytes = parts.train.bytes;
            made.manifest.splits[1].bytes = parts.validation.bytes;
            let (train, validation) = entries.split_at(parts.train.entries as usize);
            self.entries_of(&name, "train", train);
            self.entries_of(&name, "validation", validation);
            made
        } else {
            let mut made = dataset(&name, &[("train", SplitIntegrity::Verified)]);
            made.manifest.splits[0].bytes = text.len() as u64;
            self.entries_of(&name, "train", &entries);
            made
        };
        lock(&self.datasets).push(made.clone());
        Ok(DatasetAdded {
            dataset: made,
            held_out,
        })
    }

    fn preview_dataset(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
        task: &TaskContext,
    ) -> Result<DatasetPreview, CoreFailure> {
        self.call(format!("preview {dataset}/{split} {items}"));
        wait_while(&self.hold_preview, task)?;
        let all = lock(&self.previews)
            .get(&(dataset.to_owned(), split.to_owned()))
            .cloned()
            .unwrap_or_default();
        Ok(DatasetPreview {
            dataset: dataset.to_owned(),
            split: split.to_owned(),
            items: all.iter().take(items).cloned().collect(),
            total: Some(all.len() as u64),
        })
    }
}

impl TestSource {
    fn entries_of(&self, dataset: &str, part: &str, entries: &[&str]) {
        lock(&self.previews).insert(
            (dataset.to_owned(), part.to_owned()),
            entries.iter().map(|entry| (*entry).to_owned()).collect(),
        );
    }
}

/// File dialogs that answer at once: the project folder for a folder, `file` for a file.
#[derive(Debug)]
pub struct Dialogs {
    pub folder: PathBuf,
    pub file: Mutex<Option<PathBuf>>,
}

impl FileDialogs for Dialogs {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        Some(self.folder.clone())
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        lock(&self.file).clone()
    }
}

/// How a test window on Data is made.
pub struct Window {
    /// The source of the area; `None` for the area as the program makes it.
    pub source: Option<Arc<dyn DatasetSource>>,
    /// The file the dialog chooses.
    pub file: Option<PathBuf>,
    /// The bounds of the area.
    pub limits: DataViewLimits,
    /// The size of the window.
    pub size: Vec2,
    /// The folder of the project; `None` for the folder of the scratch folder.
    pub folder: Option<PathBuf>,
    /// The fake core, with a project made in it.
    pub core: Option<Arc<FakeCore>>,
}

impl Window {
    /// A wide window on `source`.
    pub fn on(source: Arc<dyn DatasetSource>) -> Self {
        Self {
            source: Some(source),
            file: None,
            limits: DataViewLimits::default(),
            size: crate::common::WIDE,
            folder: None,
            core: None,
        }
    }

    /// A wide window with the area as the program makes it.
    pub fn as_shipped() -> Self {
        Self {
            source: None,
            ..Self::on(Arc::new(TestSource::default()))
        }
    }
}

/// Writes settings with English chosen and `change`.
pub fn english(scratch: &Path, change: impl FnOnce(&mut AppSettings)) {
    save_settings(scratch, change);
}

/// A window as `window` says, settings written before, with the project of `scratch` open
/// and the area Data in front, after the work this started.
pub fn data_window(scratch: &Path, window: Window) -> Harness<'static, App> {
    let mut harness = data_window_busy(scratch, window);
    idle(&mut harness);
    harness
}

/// Like [`data_window`], without waiting for the work the area starts when it is shown.
pub fn data_window_busy(scratch: &Path, window: Window) -> Harness<'static, App> {
    let core = window
        .core
        .clone()
        .unwrap_or_else(|| fake_core(Duration::ZERO));
    let folder = window
        .folder
        .clone()
        .unwrap_or_else(|| project_folder(scratch));
    create_project_in(&core, &folder);
    let dialogs = Dialogs {
        folder,
        file: Mutex::new(window.file.clone()),
    };
    let core: Arc<dyn Core> = core;
    let services = services_of(core, scratch).with_files(Arc::new(dialogs));
    let area = match window.source {
        Some(source) => DataArea::with_source(source),
        None => DataArea::new(),
    }
    .with_limits(window.limits);
    let areas = Areas::standard().with(Box::new(area));
    let mut harness = harness_with(services, areas, window.size);
    open_project(&mut harness);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num3);
    rest(&mut harness);
    harness
}

/// A fake core with the template the projects of the tests are made from.
pub fn tiny_template() -> FakeCoreBuilder {
    FakeCore::builder().template(TemplateInfo {
        id: "tiny".to_owned(),
        title: LocalizedText {
            en: "Tiny network".to_owned(),
            de: "Kleines Netz".to_owned(),
        },
        summary: LocalizedText::default(),
        explanation: LocalizedText {
            en: "Learns a pattern.".to_owned(),
            de: "Lernt ein Muster.".to_owned(),
        },
        own_text: false,
        difficulty: Difficulty::Beginner,
    })
}

/// The command of the core that adds a file as a dataset, so that the window can show its
/// line.
pub fn import_command() -> CommandSpec {
    let argument = |name: &str, kind, required| ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: format!("The {name}."),
    };
    CommandSpec {
        id: "data-import".to_owned(),
        level: CommandLevel::Execute,
        title: "Import data".to_owned(),
        summary: "Adds a file as a dataset.".to_owned(),
        arguments: vec![
            argument("project", ArgumentKind::Path, true),
            argument("file", ArgumentKind::Path, true),
            argument("name", ArgumentKind::Text, true),
            argument("held-out", ArgumentKind::Count, false),
            argument("seed", ArgumentKind::Count, false),
        ],
    }
}

/// Waits until no background task runs and the window shows what they brought.
#[track_caller]
pub fn idle(harness: &mut Harness<'_, App>) {
    wait_until_idle(harness);
}

/// Steps frames until the window asks for none, without waiting for background tasks.
pub fn rest(harness: &mut Harness<'_, App>) {
    for _ in 0..64 {
        harness.step();
        if asks_no_frame(harness) {
            return;
        }
    }
}

/// Whether a node with exactly `label` (or value) is shown.
pub fn shown(harness: &Harness<'_, App>, label: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().as_deref() == Some(label) || node.value().as_deref() == Some(label)
        })
        .next()
        .is_some()
}

/// Whether a node whose label (or value) contains `part` is shown.
pub fn shown_containing(harness: &Harness<'_, App>, part: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().is_some_and(|label| label.contains(part))
                || node.value().is_some_and(|value| value.contains(part))
        })
        .next()
        .is_some()
}

/// Every label and value shown, for messages of failed checks.
pub fn all_labels(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .root()
        .query_all_by(|node| node.label().is_some() || node.value().is_some())
        .map(|node| {
            let node = node.accesskit_node();
            node.label()
                .map(|label| label.to_string())
                .or_else(|| node.value().map(|value| value.to_string()))
                .unwrap_or_default()
        })
        .collect()
}

/// The description of the button named `name`.
pub fn description_of(harness: &Harness<'_, App>, name: &str) -> String {
    harness
        .get_by_role_and_label(Role::Button, name)
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned()
}

/// Scrolls the control with `role` and `label` into view and clicks it, then waits until
/// the window rests.
#[track_caller]
pub fn pointer(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    rest(harness);
    harness.get_by_role_and_label(role, label).click();
    rest(harness);
    idle(harness);
}

/// Clicks the button `label` and waits until the window rests.
#[track_caller]
pub fn click(harness: &mut Harness<'_, App>, label: &str) {
    pointer(harness, Role::Button, label);
}

/// The button that adds the file that was chosen.
pub const TAKE: &str = "Add this file";

/// Chooses the file of the dialog and adds it as the form offers it.
#[track_caller]
pub fn add_file(harness: &mut Harness<'_, App>) {
    click(harness, "Add a text file…");
    click(harness, TAKE);
}

/// Whether the button `label` can be used.
pub fn enabled(harness: &Harness<'_, App>, label: &str) -> bool {
    !harness
        .get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

/// Presses Tab until the control with `role` and `label` has the keyboard focus.
#[track_caller]
pub fn tab_to(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    for _ in 0..MOST_TABS {
        let focused = harness
            .query_by_role_and_label(role, label)
            .is_some_and(|node| node.is_focused());
        if focused {
            return;
        }
        harness.key_press(Key::Tab);
        rest(harness);
    }
    panic!("Tab never reached {role:?} “{label}”");
}

/// Reaches the button `label` with Tab and presses Enter, then waits until the window
/// rests.
#[track_caller]
pub fn press_button(harness: &mut Harness<'_, App>, label: &str) {
    tab_to(harness, Role::Button, label);
    harness.key_press(Key::Enter);
    rest(harness);
    idle(harness);
}

/// Reaches the line `title` that folds something away with Tab and presses Enter, then waits
/// until the window rests.
#[track_caller]
pub fn press_fold(harness: &mut Harness<'_, App>, title: &str) {
    tab_to(harness, Role::DisclosureTriangle, title);
    harness.key_press(Key::Enter);
    rest(harness);
    idle(harness);
}

/// Reaches the button `label` with Tab and presses Space, then waits until the window
/// rests.
#[track_caller]
pub fn press_space(harness: &mut Harness<'_, App>, label: &str) {
    tab_to(harness, Role::Button, label);
    harness.key_press(Key::Space);
    rest(harness);
    idle(harness);
}

/// Presses `key` with `modifiers` and waits until the window rests.
pub fn keys(harness: &mut Harness<'_, App>, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    rest(harness);
    idle(harness);
}

/// Steps frames until `done` holds about the window, without waiting for its tasks to end.
#[track_caller]
pub fn until(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&Harness<'_, App>) -> bool) {
    let started = std::time::Instant::now();
    loop {
        harness.step();
        if done(harness) {
            return;
        }
        assert!(
            started.elapsed() < crate::common::PATIENCE,
            "gave up waiting: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A text file `name` with `lines` in the scratch folder, outside the project.
pub fn text_file(scratch: &Path, name: &str, lines: &[&str]) -> PathBuf {
    let folder = scratch.join("outside");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(name);
    std::fs::write(&file, lines.join("\n")).unwrap();
    file
}

/// The buttons "Cancel" of the panes; the status bar has one for every task as well. A button of
/// a pane that is scrolled can lie where the status bar is, so that only the part of the window it
/// belongs to tells them apart.
fn cancels_in_panes<'a>(harness: &'a Harness<'_, App>) -> Vec<Node<'a>> {
    let bar = harness.get_by_role_and_label(Role::Region, "Status bar");
    let of_bar: Vec<_> = bar
        .query_all_by_role_and_label(Role::Button, "Cancel")
        .map(|node| node.accesskit_node().id())
        .collect();
    harness
        .query_all_by_role_and_label(Role::Button, "Cancel")
        .filter(|node| !of_bar.contains(&node.accesskit_node().id()))
        .collect()
}

/// Clicks the button "Cancel" of a pane (not the one of the status bar), then waits until
/// the window rests.
#[track_caller]
pub fn cancel_in_pane(harness: &mut Harness<'_, App>) {
    // What loads says so only after a moment.
    until(harness, "a pane offers to cancel", |harness| {
        !cancels_in_panes(harness).is_empty()
    });
    // The button may lie below the edge of its pane: bring it into view first.
    cancels_in_panes(harness)[0].scroll_to_me();
    rest(harness);
    let cancels = cancels_in_panes(harness);
    cancels.first().expect("a pane offers to cancel").click();
    rest(harness);
    idle(harness);
}

/// Whether the technical details of the message card show `code`; opens them first. The dataset
/// on screen has technical details of its own beside those of the card: all are opened in turn.
#[track_caller]
pub fn details_show(harness: &mut Harness<'_, App>, code: &str) -> bool {
    const LABEL: &str = "Technical details";
    let mut index = 0;
    loop {
        if shown_containing(harness, code) {
            return true;
        }
        let hidden = harness
            .query_all_by_role_and_label(Role::DisclosureTriangle, LABEL)
            .nth(index);
        let Some(details) = hidden else {
            return false;
        };
        details.scroll_to_me();
        rest(harness);
        let in_view = harness
            .query_all_by_role_and_label(Role::DisclosureTriangle, LABEL)
            .nth(index);
        if let Some(details) = in_view {
            details.click();
        }
        rest(harness);
        idle(harness);
        index += 1;
    }
}
