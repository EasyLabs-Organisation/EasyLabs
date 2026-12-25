//! The area Data: the datasets of the project, the state of their files, a preview of
//! their first entries, and a first split into words.
//!
//! The list pane shows the datasets and "Add a text file…", and for a file that was chosen what
//! is done with it ([`add_file`]); the detail pane the dataset chosen: its parts (splits) with
//! file, size, checksum and state, the way to remove it ([`remove`]), its unseen data
//! ([`hold_out`]), the first entries of one part, and the words of those entries.
//! Experts can change the bounds of the area in the detail pane. A dataset whose description is
//! damaged stands among the others with the reason, and what stopped steps left below them
//! ([`leftovers`]). Datasets of pictures, sounds and videos stand below those of text
//! ([`media`]).
//!
//! Everything that reads a file or asks the core runs as a background task with progress
//! and cancel; a frame only looks at what arrived. The area gets its datasets through
//! [`DatasetSource`]. Without a source that can work with datasets ([`NoDatasets`]) the
//! area says so instead of pretending.
//!
//! What comes from a dataset (entries, names, paths, messages that quote a file) is shown
//! as plain text with hidden characters written out, and bounded in size. The area itself
//! writes no file; the source writes, inside the project folder only.

mod add_file;
mod detail;
mod drop;
mod error;
mod hold_out;
mod in_front;
mod leftovers;
mod limits;
mod list;
mod media;
mod parts;
mod preferences;
mod remove;
mod safe_text;
mod source;
mod view;
mod words;

pub use error::DataAreaError;
pub use limits::DataViewLimits;
pub(crate) use remove::names_line;
pub use source::{CoreDatasets, DatasetSource, NoDatasets};
pub(crate) use view::{dataset_label, free_name, part_choice, part_label, size_text, whole};

use super::{AreaContext, AreaView, ShellRequest};
use crate::UiTexts;
use crate::dialogs::FreeProfileReply;
use crate::saving::RunQuestion;
use add_file::FileDraft;
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arg, Arrangement, CoreFailure, DamagedDataset, DatasetAdded,
    DatasetInfo, DatasetPreview, HeldOut, Msg, PaneKind, ProjectInfo, SplitIntegrity, TaskHandle,
    TaskId, TaskPoll, UnusableDatasets, WbError, dataset_name,
};
use egui::Ui;
use in_front::Panes;
use parts::{DataParts, End, look};
use safe_text::{clip_bytes, clip_chars, visible, visible_line};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use words::{WordCount, count_words};

/// The file endings the dialog for "Add a text file…" offers.
const DATA_ENDINGS: [&str; 2] = ["txt", "jsonl"];

/// The datasets a recipe can use, and those that are there and cannot be used.
type Found = (Vec<DatasetInfo>, UnusableDatasets);

/// What the area knows of the datasets of the project.
enum Listing {
    /// Not asked yet.
    NotAsked,
    /// Being read.
    Reading(TaskHandle<Found>),
    /// Read.
    Ready(Vec<DatasetInfo>),
    /// Reading was cancelled; it starts again only when asked.
    Stopped,
    /// Reading failed.
    Failed(CoreFailure),
}

/// One entry of a preview as the area shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShownEntry {
    /// The text, cut and with hidden characters written out.
    text: String,
    /// How many characters were not shown.
    left_out: usize,
}

/// The first entries of a part, made ready to show in the background.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShownPreview {
    entries: Vec<ShownEntry>,
    /// The entries as they came, within the bound of memory, for splitting into words.
    raw: Vec<String>,
    /// The number of entries of the part, if the source knows it.
    total: Option<u64>,
    /// Whether entries or parts of them were left out to keep the bound of memory.
    held_back: bool,
}

/// The preview of the part chosen.
enum PreviewState {
    /// Nothing asked.
    Idle,
    /// Being read.
    Loading(TaskHandle<ShownPreview>),
    /// Read.
    Ready(ShownPreview),
    /// Reading failed.
    Failed(CoreFailure),
}

/// The words of the preview.
enum WordsState {
    /// Not split yet.
    Idle,
    /// Being split.
    Counting(TaskHandle<WordCount>),
    /// Split.
    Ready(WordCount),
    /// Splitting failed.
    Failed(CoreFailure),
}

/// A file the person chose that may be taken in.
struct ChosenFile {
    path: PathBuf,
    bytes: u64,
}

/// Adding a file, step by step.
#[derive(Default)]
enum ImportState {
    #[default]
    Idle,
    /// The person chooses a file. The one chosen before stays if none is chosen now.
    Choosing(TaskHandle<ChosenFile>, Option<FileDraft>),
    /// The file is chosen; the person says what is done with it.
    Asking(FileDraft),
    /// The file is taken in.
    Running(TaskHandle<DatasetAdded>, FileDraft),
    /// The file cannot be taken in, or taking it in failed; then with the file and what was
    /// set for it.
    Failed(CoreFailure, Option<FileDraft>),
}

/// The view of the area Data.
pub struct DataArea {
    source: Arc<dyn DatasetSource>,
    limits: DataViewLimits,
    listing: Listing,
    /// The datasets that are there and cannot be used, as far as the list is read.
    unusable: UnusableDatasets,
    /// The names that the media datasets and their stopped imports hold, as far as they are
    /// read.
    media_names: Vec<String>,
    /// The name of the dataset chosen.
    selected: Option<String>,
    /// The name of the damaged dataset chosen instead of one that can be used.
    damaged: Option<String>,
    /// The name of the part whose preview is shown.
    split: Option<String>,
    preview: PreviewState,
    words: WordsState,
    import: ImportState,
    /// How far the running import is, from 0 to 1, if known.
    import_progress: Option<f32>,
    /// Set when the button that takes the chosen file in should take the keyboard focus.
    focus_take: bool,
    /// Set when the button that chooses a file should take the keyboard focus: what was opened
    /// with it is gone.
    focus_add: bool,
    /// The dataset to choose once the list is read again after a new one was made.
    select_after_reading: Option<String>,
    /// Set when the row of the dataset chosen should take the keyboard focus.
    focus_selected: bool,
    /// The datasets being read once more, because the person asked to check the files of the one
    /// chosen. What was read before stays in view until the answer is there.
    checking: Option<TaskHandle<Found>>,
    /// Which of the two panes is seen, and where the keyboard goes on; see [`in_front`].
    panes: Panes,
    /// Set while the file of the import goes into the recipe of the area Train.
    to_train: bool,
    /// The file another area asked to be taken in, until the datasets are read.
    wanted: Option<PathBuf>,
    /// The dataset that was just added, while adding it can be taken back.
    just_added: Option<String>,
    /// The dataset whose rests something of the area wants removed; see [`leftovers`].
    clean_wanted: Option<String>,
    /// What became of the part to hold back of each dataset that was added since the project
    /// was opened, by the name of the dataset.
    held_out: BTreeMap<String, HeldOut>,
    /// What the area does in files of its own; see [`parts`].
    parts: DataParts,
}

impl std::fmt::Debug for DataArea {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DataArea")
            .field("selected", &self.selected)
            .field("split", &self.split)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Default for DataArea {
    fn default() -> Self {
        Self::new()
    }
}

impl DataArea {
    /// The area without a source of datasets: they come with the computing core.
    pub fn new() -> Self {
        Self::with_source(Arc::new(NoDatasets))
    }

    /// The area with the datasets of `source`.
    pub fn with_source(source: Arc<dyn DatasetSource>) -> Self {
        Self {
            source,
            limits: DataViewLimits::default(),
            listing: Listing::NotAsked,
            unusable: UnusableDatasets::default(),
            media_names: Vec::new(),
            selected: None,
            damaged: None,
            split: None,
            preview: PreviewState::Idle,
            words: WordsState::Idle,
            import: ImportState::Idle,
            import_progress: None,
            focus_take: false,
            focus_add: false,
            select_after_reading: None,
            focus_selected: false,
            checking: None,
            panes: Panes::default(),
            to_train: false,
            wanted: None,
            just_added: None,
            clean_wanted: None,
            held_out: BTreeMap::new(),
            parts: DataParts::default(),
        }
    }

    /// The same area within `limits`.
    #[must_use]
    pub fn with_limits(mut self, limits: DataViewLimits) -> Self {
        self.limits = limits;
        self
    }

    /// The bounds the area keeps to now.
    pub fn limits(&self) -> DataViewLimits {
        self.limits
    }

    /// Whether a background task of the area runs.
    pub fn is_busy(&self) -> bool {
        matches!(self.listing, Listing::Reading(_))
            || self.checking.is_some()
            || matches!(self.preview, PreviewState::Loading(_))
            || matches!(self.words, WordsState::Counting(_))
            || self.import_task().is_some()
            || self.parts.all().iter().any(|part| part.is_busy())
    }

    /// The datasets read, if they are.
    fn datasets(&self) -> &[DatasetInfo] {
        match &self.listing {
            Listing::Ready(found) => found,
            _ => &[],
        }
    }

    /// Whether a dataset of the project has `name`, one of text or of media, or what a stopped
    /// import left. Names that differ only in upper and lower case are the same file on Windows.
    fn is_taken(&self, name: &str) -> bool {
        let same = |other: &str| other.eq_ignore_ascii_case(name);
        let mut text = self.datasets().iter();
        text.any(|dataset| same(&dataset.manifest.name))
            || self.unusable.has(name)
            || self.media_names.iter().any(|other| same(other))
    }

    /// The dataset chosen, if it is in the list.
    fn chosen(&self) -> Option<&DatasetInfo> {
        let name = self.selected.as_ref()?;
        self.datasets()
            .iter()
            .find(|dataset| &dataset.manifest.name == name)
    }

    /// What the window calls the dataset `name`, ready to be shown.
    fn shown_name(&self, name: &str, ctx: &AreaContext<'_>) -> String {
        let mut all = self.datasets().iter();
        let known = all.find(|dataset| dataset.manifest.name == name);
        let shown = known.map(|dataset| dataset_label(&dataset.manifest, ctx.state.arrangement));
        visible_line(shown.unwrap_or(name))
    }

    /// Cancels every task and forgets everything: the project changed.
    fn reset(&mut self) {
        self.cancel_all();
        for part in self.parts.all_mut() {
            part.forget();
        }
        let source = Arc::clone(&self.source);
        let limits = self.limits;
        *self = Self::with_source(source).with_limits(limits);
    }

    fn cancel_all(&self) {
        if let Listing::Reading(task) = &self.listing {
            task.cancel();
        }
        if let Some(task) = &self.checking {
            task.cancel();
        }
        self.cancel_preview_work();
        self.cancel_import();
    }

    /// Cancels choosing a file or taking it in; `true` if one of them ran.
    fn cancel_import(&self) -> bool {
        match &self.import {
            ImportState::Choosing(task, _) => task.cancel(),
            ImportState::Running(task, _) => task.cancel(),
            ImportState::Idle | ImportState::Asking(_) | ImportState::Failed(..) => false,
        }
    }

    /// The number of the task of the import, if one runs.
    fn import_task(&self) -> Option<TaskId> {
        match &self.import {
            ImportState::Choosing(task, _) => Some(task.id()),
            ImportState::Running(task, _) => Some(task.id()),
            ImportState::Idle | ImportState::Asking(_) | ImportState::Failed(..) => None,
        }
    }

    fn cancel_preview_work(&self) {
        if let PreviewState::Loading(task) = &self.preview {
            task.cancel();
        }
        if let WordsState::Counting(task) = &self.words {
            task.cancel();
        }
    }

    /// Starts reading the datasets of the open project.
    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        if let Listing::Reading(task) = &self.listing {
            task.cancel();
        }
        // Its answer would be older than that of the reading that starts now.
        if let Some(task) = self.checking.take() {
            task.cancel();
        }
        self.unusable = UnusableDatasets::default();
        self.listing = Listing::Reading(self.reading("data.task.read", project, ctx));
    }

    /// Reads the datasets of `project` in the background, as the task `label`. Their files are
    /// checked with that.
    fn reading(
        &self,
        label: &'static str,
        project: ProjectInfo,
        ctx: &AreaContext<'_>,
    ) -> TaskHandle<Found> {
        let source = Arc::clone(&self.source);
        ctx.tasks.spawn(Msg::new(label), true, move |task| {
            let found = source.datasets(&project, task)?;
            Ok((found, source.unusable_datasets(&project, task)?))
        })
    }

    /// Checks the files of the datasets again; the person asked for it at the one chosen.
    fn check_files(&mut self, ctx: &AreaContext<'_>) {
        if self.checking.is_some() {
            return;
        }
        if let Some(project) = project_of(ctx) {
            self.checking = Some(self.reading("data.task.check", project, ctx));
        }
    }

    /// Looks at the check somebody asked for, and says what came of it for the dataset chosen.
    fn poll_checking(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(task) = self.checking.take() else {
            return;
        };
        let ended = look(&task);
        if matches!(ended, End::Running(_)) {
            self.checking = Some(task);
            return;
        }
        // The button that asked for it was off meanwhile, or is gone with the answer.
        self.panes.keyboard_goes_on();
        match ended {
            End::Done(found) => {
                self.datasets_read(found, ctx);
                let Some(dataset) = self.chosen() else {
                    return;
                };
                let key = match list::dataset_state(dataset) {
                    SplitIntegrity::Verified => "data.check.as_added",
                    SplitIntegrity::Changed { .. } | SplitIntegrity::Missing => {
                        "data.check.not_as_added"
                    }
                    SplitIntegrity::NotChecked => "data.check.not_possible",
                };
                let name = self.shown_name(&dataset.manifest.name, ctx);
                let said = ctx.texts.format(key, &[("name", &name)]);
                ctx.request(ShellRequest::Announce(said));
            }
            End::Failed(failure) => {
                self.listing = Listing::Failed(failure);
                in_front::list(ctx);
            }
            End::Running(_) | End::Cancelled => {}
        }
    }

    /// Takes the datasets that were read. One that was just made is chosen; what was chosen and
    /// is gone is chosen no more, and the only one there is needs no choice.
    fn datasets_read(&mut self, (found, unusable): Found, ctx: &AreaContext<'_>) {
        self.listing = Listing::Ready(found);
        self.unusable = unusable;
        if let Some(name) = self.select_after_reading.take() {
            self.selected = None;
            self.select(&name, ctx);
            self.focus_selected = true;
        }
        if self.chosen().is_none() && self.chosen_damaged().is_none() {
            self.leave_dataset();
            self.select_the_only_one(ctx);
        }
    }

    /// Chooses the dataset if there is a single one and the details show nothing else: there is
    /// nothing to decide then. Neither the keyboard nor the pane in front moves.
    fn select_the_only_one(&mut self, ctx: &AreaContext<'_>) {
        let [only] = self.datasets() else {
            return;
        };
        let name = only.manifest.name.clone();
        let taken = self.parts.all().iter().any(|part| part.has_details());
        if self.unusable.damaged.is_empty() && !taken {
            self.select(&name, ctx);
        }
    }

    /// Chooses the damaged dataset `name`, of which only the reason can be shown.
    fn select_damaged(&mut self, name: &str) {
        for part in self.parts.all_mut() {
            part.dataset_chosen();
        }
        self.leave_dataset();
        self.just_added = None;
        self.damaged = Some(name.to_owned());
    }

    /// Takes the choice of a dataset of text back.
    fn leave_dataset(&mut self) {
        self.damaged = None;
        self.selected = None;
        self.split = None;
        self.cancel_preview_work();
        self.preview = PreviewState::Idle;
        self.words = WordsState::Idle;
    }

    /// The damaged dataset chosen, if it is in the list.
    fn chosen_damaged(&self) -> Option<&DamagedDataset> {
        let name = self.damaged.as_ref()?;
        self.unusable
            .damaged
            .iter()
            .find(|dataset| &dataset.name == name)
    }

    /// Chooses the dataset `name` and shows the preview of its first part.
    fn select(&mut self, name: &str, ctx: &AreaContext<'_>) {
        for part in self.parts.all_mut() {
            part.dataset_chosen();
        }
        self.damaged = None;
        if self.selected.as_deref() == Some(name) {
            return;
        }
        if self.just_added.as_deref() != Some(name) {
            self.just_added = None;
        }
        self.selected = Some(name.to_owned());
        let first = self
            .chosen()
            .and_then(|dataset| dataset.manifest.splits.first())
            .map(|split| split.name.clone());
        self.split = None;
        self.cancel_preview_work();
        self.preview = PreviewState::Idle;
        self.words = WordsState::Idle;
        if let Some(split) = first {
            self.show_split(&split, ctx);
        }
    }

    /// Shows the preview of the part `split` of the dataset chosen.
    fn show_split(&mut self, split: &str, ctx: &AreaContext<'_>) {
        self.split = Some(split.to_owned());
        self.load_preview(ctx);
    }

    /// Reads the preview of the part chosen again.
    fn load_preview(&mut self, ctx: &AreaContext<'_>) {
        self.cancel_preview_work();
        self.words = WordsState::Idle;
        let (Some(project), Some(dataset), Some(split)) =
            (project_of(ctx), self.selected.clone(), self.split.clone())
        else {
            self.preview = PreviewState::Idle;
            return;
        };
        let source = Arc::clone(&self.source);
        let limits = self.limits;
        let task = ctx
            .tasks
            .spawn(Msg::new("data.task.preview"), true, move |task| {
                let preview = source.preview_dataset(
                    &project,
                    &dataset,
                    &split,
                    limits.preview_items,
                    task,
                )?;
                Ok(shown_preview(preview, &limits))
            });
        self.preview = PreviewState::Loading(task);
    }

    /// Splits the entries of the preview into words.
    fn count_words(&mut self, ctx: &AreaContext<'_>) {
        let PreviewState::Ready(shown) = &self.preview else {
            return;
        };
        let entries = shown.raw.clone();
        let limits = self.limits;
        let task = ctx
            .tasks
            .spawn(Msg::new("data.task.words"), true, move |task| {
                count_words(&entries, limits.max_words, limits.listed_words, task)
            });
        self.words = WordsState::Counting(task);
    }

    /// Asks for a file to take into the project as a new dataset.
    fn choose_file(&mut self, ctx: &mut AreaContext<'_>) {
        self.look_at_file(None, ctx);
    }

    /// Looks at a file to take in: `file`, or else one the person chooses in a dialog. `false`
    /// if nothing was started.
    fn look_at_file(&mut self, file: Option<PathBuf>, ctx: &mut AreaContext<'_>) -> bool {
        if !self.source.available() {
            let text = ctx.texts.text("data.unavailable.title");
            ctx.request(ShellRequest::Announce(text));
            return false;
        }
        if self.import_task().is_some() {
            return false;
        }
        let Some(project) = project_of(ctx) else {
            return false;
        };
        let before = match std::mem::take(&mut self.import) {
            ImportState::Asking(draft) => Some(draft),
            _ => None,
        };
        let files = Arc::clone(&ctx.services.files);
        let title = ctx.texts.text("data.import.dialog_title");
        let filter = ctx.texts.text("data.import.filter");
        let limit = self
            .limits
            .import_limit(project.limits.files.max_streamed_bytes);
        let task = ctx
            .tasks
            .spawn(Msg::new("data.task.choose"), true, move |task| {
                let cancelled = || -> CoreFailure { WbError::Cancelled.into() };
                let path = match file {
                    Some(file) => file,
                    None => files
                        .pick_file(&title, &[(filter.as_str(), &DATA_ENDINGS[..])])
                        .ok_or_else(cancelled)?,
                };
                if task.is_cancelled() {
                    return Err(cancelled());
                }
                let bytes = check_file(&path, limit)?;
                Ok(ChosenFile { path, bytes })
            });
        self.import = ImportState::Choosing(task, before);
        self.to_train = false;
        true
    }

    /// Takes the file that was chosen into the project, as the person said.
    fn take_file(&mut self, ctx: &AreaContext<'_>) {
        if project_of(ctx).is_none() {
            return;
        }
        self.import = match std::mem::take(&mut self.import) {
            ImportState::Asking(draft) => self.taking(draft, ctx),
            other => other,
        };
    }

    /// Takes the file of `draft` into the project, as it says. The file is looked at again
    /// first: it may have changed since it was chosen, or nobody looked at it yet.
    fn taking(&self, draft: FileDraft, ctx: &AreaContext<'_>) -> ImportState {
        let Some(project) = project_of(ctx) else {
            return ImportState::Idle;
        };
        let limit = self
            .limits
            .import_limit(project.limits.files.max_streamed_bytes);
        let source = Arc::clone(&self.source);
        let file = draft.path.clone();
        let hold_out = draft.hold_out();
        let task = ctx
            .tasks
            .spawn(Msg::new("data.task.import"), true, move |task| {
                check_file(&file, limit)?;
                source.import_dataset(&project, &file, hold_out, task)
            });
        ImportState::Running(task, draft)
    }

    /// Takes the file another area asked for, once the datasets of the project are read. One
    /// that the project has already is shown instead of added a second time.
    fn add_wanted(&mut self, ctx: &mut AreaContext<'_>) {
        if !matches!(self.listing, Listing::Ready(_)) || self.import_task().is_some() {
            return;
        }
        let Some(file) = self.wanted.take() else {
            return;
        };
        let name = dataset_name(&file);
        let there = self
            .datasets()
            .iter()
            .map(|dataset| &dataset.manifest.name)
            .find(|other| other.eq_ignore_ascii_case(&name))
            .cloned();
        if let Some(there) = there {
            self.select(&there, ctx);
            self.focus_selected = true;
            in_front::details(ctx);
            let shown = visible_line(&there);
            let said = ctx.texts.format("data.import.there", &[("name", &shown)]);
            ctx.request(ShellRequest::Announce(said));
            return;
        }
        if ctx.state.arrangement == Arrangement::Expert {
            // The form shows first what is done with the file.
            self.look_at_file(Some(file), ctx);
        } else {
            let chosen = ChosenFile {
                path: file,
                bytes: 0,
            };
            self.import = self.taking(FileDraft::of(chosen, None), ctx);
            self.to_train = false;
        }
    }

    /// A text on its way into a recipe could not be taken in. This area shows why: who waits for
    /// the text in the area Train is taken here, anybody else is told where to look.
    fn failed_on_the_way_to_train(&mut self, ctx: &mut AreaContext<'_>) {
        if !std::mem::take(&mut self.to_train) {
            return;
        }
        if ctx.state.area == Area::Train {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Data)));
        }
        let text = ctx.texts.text("data.import.failed_see");
        ctx.request(ShellRequest::Announce(text));
    }

    /// Looks at the reading of the list.
    fn poll_listing(&mut self, ctx: &AreaContext<'_>) {
        let Listing::Reading(task) = &self.listing else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            TaskPoll::Done(Ok(found)) => self.datasets_read(found, ctx),
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => {
                self.listing = Listing::Stopped;
            }
            TaskPoll::Done(Err(failure)) => self.listing = Listing::Failed(failure),
            TaskPoll::Cancelled | TaskPoll::Collected => self.listing = Listing::Stopped,
        }
    }

    /// Looks at the import. In the simple arrangement, and for a text that goes into a recipe,
    /// the file is taken in as soon as it was looked at; experts say first what is done with it.
    fn poll_import(&mut self, ctx: &mut AreaContext<'_>) {
        self.import_progress = None;
        let expert = ctx.state.arrangement == Arrangement::Expert;
        self.import = match std::mem::take(&mut self.import) {
            ImportState::Choosing(task, before) => match look(&task) {
                End::Running(_) => ImportState::Choosing(task, before),
                End::Done(chosen) => {
                    if self.to_train || !expert {
                        self.taking(FileDraft::of(chosen, None), ctx)
                    } else {
                        let draft = FileDraft::of(chosen, before);
                        ctx.request(ShellRequest::Announce(draft.said(ctx.texts)));
                        self.focus_take = true;
                        in_front::list(ctx);
                        ImportState::Asking(draft)
                    }
                }
                End::Failed(failure) => {
                    in_front::list(ctx);
                    self.failed_on_the_way_to_train(ctx);
                    ImportState::Failed(failure, None)
                }
                End::Cancelled => {
                    if before.is_none() {
                        announce_cancelled(ctx);
                        // Not for a text on its way to Train: that area stays on screen.
                        self.focus_add = !std::mem::take(&mut self.to_train);
                    }
                    before.map_or(ImportState::Idle, ImportState::Asking)
                }
            },
            ImportState::Running(task, draft) => match look(&task) {
                End::Running(progress) => {
                    self.import_progress = progress.and_then(|progress| progress.fraction());
                    ImportState::Running(task, draft)
                }
                End::Done(added) => {
                    let data = added.dataset.file.clone();
                    self.file_added(added, &draft, ctx);
                    if std::mem::take(&mut self.to_train) {
                        ctx.request(ShellRequest::LearnFrom { data });
                    }
                    ImportState::Idle
                }
                End::Failed(failure) => {
                    in_front::list(ctx);
                    if leftovers::is_unfinished(&failure) {
                        // What holds the name may have been left since the list was read.
                        self.read(ctx);
                    }
                    self.failed_on_the_way_to_train(ctx);
                    ImportState::Failed(failure, Some(draft))
                }
                End::Cancelled => {
                    announce_cancelled(ctx);
                    if std::mem::take(&mut self.to_train) {
                        ImportState::Idle
                    } else if expert {
                        // The file stays chosen: what the person set is not lost.
                        self.focus_take = true;
                        in_front::list(ctx);
                        ImportState::Asking(draft)
                    } else {
                        self.focus_add = true;
                        ImportState::Idle
                    }
                }
            },
            other => other,
        };
    }

    /// The file of `draft` was taken in.
    fn file_added(&mut self, added: DatasetAdded, draft: &FileDraft, ctx: &mut AreaContext<'_>) {
        let mut args = vec![
            ("file".to_owned(), draft.path.display().to_string()),
            ("name".to_owned(), added.dataset.manifest.name.clone()),
        ];
        if let Some(project) = project_of(ctx) {
            args.push(("project".to_owned(), project.folder.display().to_string()));
        }
        args.extend(draft.arguments());
        ctx.request(ShellRequest::ShowCommand {
            action: ActionId::ImportDataset,
            args,
        });
        if ctx.state.arrangement == Arrangement::Simple {
            // Nobody was asked, so it can be taken back.
            self.just_added = Some(added.dataset.manifest.name.clone());
        }
        self.dataset_added(added, "data.import.done", ctx);
    }

    /// Says that a dataset was added, with the text `done`, and what is held back of it, and
    /// chooses it once the list shows it.
    fn dataset_added(&mut self, added: DatasetAdded, done: &str, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let name = added.dataset.manifest.name;
        let mut said = texts.format(done, &[("name", &visible_line(&name))]);
        if let Some(held_out) = added.held_out {
            said = format!("{said} {}", hold_out::verdict(&held_out, texts));
            self.held_out.insert(name.clone(), held_out);
        }
        ctx.request(ShellRequest::Announce(said));
        self.select_after_reading = Some(name);
        in_front::details(ctx);
        self.read(ctx);
    }

    /// Looks at the preview and the words.
    fn poll_preview(&mut self) {
        if let PreviewState::Loading(task) = &self.preview {
            self.preview = match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(shown)) => PreviewState::Ready(shown),
                TaskPoll::Done(Err(failure)) if !failure.is_cancelled() => {
                    PreviewState::Failed(failure)
                }
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {
                    PreviewState::Idle
                }
            };
        }
    }

    fn poll_words(&mut self) {
        if let WordsState::Counting(task) = &self.words {
            self.words = match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(found)) => WordsState::Ready(found),
                TaskPoll::Done(Err(failure)) if !failure.is_cancelled() => {
                    WordsState::Failed(failure)
                }
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {
                    WordsState::Idle
                }
            };
        }
    }
}

/// The project open in the window.
fn project_of(ctx: &AreaContext<'_>) -> Option<ProjectInfo> {
    ctx.state
        .project
        .as_ref()
        .map(|session| session.info.clone())
}

fn announce_cancelled(ctx: &mut AreaContext<'_>) {
    let text = ctx.texts.text("data.import.cancelled");
    ctx.request(ShellRequest::Announce(text));
}

/// The size of `file`, refused unless it is a file of at most `limit` bytes. A link is
/// followed: what counts is the file it leads to.
fn check_file(file: &Path, limit: u64) -> Result<u64, CoreFailure> {
    let metadata = match std::fs::metadata(file) {
        Ok(metadata) => metadata,
        Err(error) if easylabs_ir::nothing_at(file, &error) => {
            return Err(DataAreaError::NotAFile {
                path: file.display().to_string(),
            }
            .into());
        }
        Err(error) => {
            return Err(DataAreaError::Unreadable {
                reason: error.to_string(),
            }
            .into());
        }
    };
    if !metadata.is_file() {
        return Err(DataAreaError::NotAFile {
            path: file.display().to_string(),
        }
        .into());
    }
    if metadata.len() > limit {
        return Err(DataAreaError::FileTooLarge {
            bytes: metadata.len(),
            limit,
        }
        .into());
    }
    Ok(metadata.len())
}

/// The entries of `preview` made ready to show: at most as many as asked for, together at
/// most the bound of memory, each cut to the characters shown and with hidden characters
/// written out.
fn shown_preview(preview: DatasetPreview, limits: &DataViewLimits) -> ShownPreview {
    let mut budget = limits.preview_bytes;
    let mut held_back = preview.items.len() > limits.preview_items;
    let mut entries = Vec::new();
    let mut raw = Vec::new();
    for item in preview.items.into_iter().take(limits.preview_items) {
        if budget == 0 {
            held_back = true;
            break;
        }
        let (kept, cut) = clip_bytes(item, budget);
        held_back |= cut;
        budget -= kept.len();
        let clipped = clip_chars(&kept, limits.entry_chars);
        entries.push(ShownEntry {
            text: visible(&clipped.text),
            left_out: clipped.left_out,
        });
        raw.push(kept);
    }
    ShownPreview {
        entries,
        raw,
        total: preview.total,
        held_back,
    }
}

impl AreaView for DataArea {
    fn area(&self) -> Area {
        Area::Data
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        let shown = ctx.state.area == Area::Data;
        if !shown {
            // "Undo" stands beside what was just added only while the person stays here, and a
            // row added in the background does not take the keyboard focus later.
            self.just_added = None;
            self.focus_selected = false;
            self.panes.keyboard_stays();
        }
        if shown
            && ctx.state.project.is_some()
            && self.source.available()
            && matches!(self.listing, Listing::NotAsked)
        {
            self.read(ctx);
        }
        self.poll_listing(ctx);
        self.poll_checking(ctx);
        self.add_wanted(ctx);
        self.poll_import(ctx);
        self.poll_preview();
        self.poll_words();
        self.with_parts(|parts, area| {
            for part in parts.all_mut() {
                part.update(area, ctx);
            }
        });
    }

    fn pane_status(&self, pane: PaneKind, texts: &UiTexts) -> String {
        match (pane, &self.listing) {
            (PaneKind::DatasetList, Listing::Ready(found)) => {
                texts.msg(&Msg::new("datasets").with(Msg::COUNT, Arg::Count(found.len() as u64)))
            }
            _ => String::new(),
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        match pane {
            PaneKind::DatasetList => self.list_ui(ui, ctx),
            PaneKind::DatasetDetail => self.detail_ui(ui, ctx),
            other => super::not_built_yet(ui, other, ctx),
        }
    }

    fn run_action(&mut self, action: ActionId, ctx: &mut AreaContext<'_>) -> bool {
        match action {
            ActionId::ImportDataset => {
                self.choose_file(ctx);
                true
            }
            _ => self.with_parts(|parts, area| {
                parts
                    .all_mut()
                    .into_iter()
                    .any(|part| part.run_action(action, area, ctx))
            }),
        }
    }

    fn facts(&self, facts: &mut ActionFacts) {
        for part in self.parts.all() {
            part.facts(self, facts);
        }
    }

    fn add_text_to_train(&mut self, file: Option<PathBuf>, ctx: &mut AreaContext<'_>) {
        // A form that waits for the person is not thrown away.
        if matches!(self.import, ImportState::Asking(_)) {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Data)));
            in_front::list(ctx);
            return;
        }
        if self.import_task().is_some() {
            let text = ctx.texts.text("data.import.busy");
            ctx.request(ShellRequest::Announce(text));
            return;
        }
        if self.look_at_file(file, ctx) {
            self.to_train = true;
        }
    }

    fn add_data(&mut self, file: PathBuf, ctx: &mut AreaContext<'_>) {
        let why = if !self.source.available() {
            Some("data.unavailable.title")
        } else if self.import_task().is_some() {
            Some("data.import.busy")
        } else {
            None
        };
        if let Some(why) = why {
            let text = ctx.texts.text(why);
            ctx.request(ShellRequest::Announce(text));
            return;
        }
        // The file is taken in once the datasets are read; a reading that ended is begun again.
        if matches!(self.listing, Listing::Stopped | Listing::Failed(_)) {
            self.listing = Listing::NotAsked;
        }
        self.wanted = Some(file);
    }

    fn overlay_ui(&mut self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        self.drop_ui(window, ctx);
        self.with_parts(|parts, area| {
            for part in parts.all_mut() {
                part.overlay_ui(window, area, ctx);
            }
        });
    }

    fn question(&self) -> Option<RunQuestion> {
        self.parts.all().iter().find_map(|part| part.question())
    }

    fn free_profile_answer(&mut self, reply: FreeProfileReply, ctx: &mut AreaContext<'_>) {
        self.with_parts(|parts, area| {
            let mut left = Some(reply);
            for part in parts.all_mut() {
                left = left.and_then(|reply| part.free_profile_answer(reply, area, ctx));
            }
        });
    }

    fn project_changed(&mut self, _ctx: &mut AreaContext<'_>) {
        self.reset();
    }

    /// The file being taken in is written into the project: the window waits for its end. The
    /// choice of the file writes nothing.
    fn is_saving(&self) -> bool {
        matches!(self.import, ImportState::Running(..))
            || self.parts.all().iter().any(|part| part.is_saving())
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        let cancel = |id: TaskId, cancel: &dyn Fn() -> bool| id == task && cancel();
        let listing = match &self.listing {
            Listing::Reading(handle) => cancel(handle.id(), &|| handle.cancel()),
            _ => false,
        };
        let checking = match &self.checking {
            Some(handle) => cancel(handle.id(), &|| handle.cancel()),
            None => false,
        };
        let import = self.import_task() == Some(task) && self.cancel_import();
        let preview = match &self.preview {
            PreviewState::Loading(handle) => cancel(handle.id(), &|| handle.cancel()),
            _ => false,
        };
        let words = match &self.words {
            WordsState::Counting(handle) => cancel(handle.id(), &|| handle.cancel()),
            _ => false,
        };
        let part = self
            .parts
            .all_mut()
            .into_iter()
            .any(|part| part.cancel_task(task));
        listing || checking || import || preview || words || part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(items: &[&str], total: Option<u64>) -> DatasetPreview {
        DatasetPreview {
            dataset: "story".to_owned(),
            split: "train".to_owned(),
            items: items.iter().map(|item| (*item).to_owned()).collect(),
            total,
        }
    }

    #[test]
    fn a_preview_is_bounded_and_made_visible() {
        let limits = DataViewLimits {
            preview_items: 2,
            entry_chars: 40,
            ..DataViewLimits::default()
        };
        let long = "x".repeat(50);
        let shown = shown_preview(preview(&["a\u{202e}b", &long, "third"], Some(3)), &limits);
        assert_eq!(shown.entries.len(), 2);
        assert_eq!(shown.entries[0].text, "a[U+202E]b");
        assert_eq!(shown.entries[1].left_out, 10);
        assert!(shown.held_back);
        assert_eq!(shown.raw[0], "a\u{202e}b");
    }

    #[test]
    fn a_preview_keeps_to_its_memory() {
        let limits = DataViewLimits {
            preview_bytes: 6,
            ..DataViewLimits::default()
        };
        let shown = shown_preview(preview(&["four", "four", "four"], None), &limits);
        assert_eq!(shown.raw, vec!["four".to_owned(), "fo".to_owned()]);
        assert!(shown.held_back);
    }
}
