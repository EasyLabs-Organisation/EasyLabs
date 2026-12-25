//! Media datasets: folders of pictures, sounds and videos, taken in, checked, described and
//! removed. Training with them is not possible yet, and the window says so before a folder
//! is taken in.
//!
//! The list pane shows them below the datasets of text, with what stopped imports left and
//! with what the part is doing. The detail pane shows the folder about to be taken in
//! ([`form`]) or the dataset chosen ([`detail`]). A folder is counted before: the window says
//! how many files it has and how many the safety profile allows.
//!
//! The part does one thing at a time, in the background. While files are written or removed,
//! the window waits for the end before it closes.

mod detail;
mod form;
mod list;

use super::in_front;
use super::parts::{DataPart, End, look};
use super::safe_text::visible_line;
use super::view::{failure_card, free_name, whole};
use super::{DataArea, Listing as TextListing, project_of};
use crate::areas::part::AreaPart;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::CardContent;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    ActionFacts, ActionId, Area, Arrangement, Core, CoreFailure, MediaCheckInfo, MediaChoice,
    MediaDatasetInfo, MediaDatasets, MediaDescription, MediaFolder, MediaImportInfo, MediaLabels,
    MediaStage, Milestone, Msg, Progress, ProjectInfo, TaskContext, TaskHandle, TaskId, WbError,
};
use egui::Ui;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most characters of the name of a folder that the name of its dataset is made from.
const NAME_CHARS: usize = 48;

/// The media datasets of the project, as far as they are read.
#[derive(Default)]
struct Listing {
    value: Option<MediaDatasets>,
    /// Why the last reading failed.
    failure: Option<CoreFailure>,
    /// The last reading was cancelled.
    stopped: bool,
    /// The core has no media datasets at all; then the part draws nothing.
    absent: bool,
    task: Option<TaskHandle<MediaDatasets>>,
    /// Read again as soon as possible.
    wanted: bool,
}

/// What the part does now; one thing at a time.
#[derive(Default)]
enum Work {
    #[default]
    Idle,
    /// The person chooses a folder.
    Choosing(TaskHandle<PathBuf>),
    /// The folder chosen is counted.
    Counting(TaskHandle<MediaFolder>),
    /// The folder chosen is taken in.
    Importing(TaskHandle<MediaImportInfo>),
    Checking(String, TaskHandle<MediaCheckInfo>),
    Describing(String, TaskHandle<MediaDescription>),
    Removing(String, TaskHandle<u64>),
    /// What these stopped imports left is removed.
    Cleaning(Vec<String>, TaskHandle<u64>),
}

/// How much the folder chosen holds.
enum Counted {
    Waiting,
    Known(MediaFolder),
    /// Counting was cancelled.
    Stopped,
    Failed(CoreFailure),
}

/// A folder about to be taken in.
struct Draft {
    folder: PathBuf,
    name: String,
    labels: MediaLabels,
    depth: Option<usize>,
    counted: Counted,
    /// The safety profile it was counted for; another one allows another number.
    profile: Option<SafetyProfile>,
    /// Why the last import of it failed.
    failure: Option<CoreFailure>,
}

impl Draft {
    /// Whether the folder was counted, holds files and may be taken in.
    fn fits(&self) -> bool {
        matches!(&self.counted, Counted::Known(found) if found.files > 0 && found.fits())
    }
}

/// What the last step on a dataset gave.
enum Found {
    Imported(Box<MediaImportInfo>),
    Checked(MediaCheckInfo),
    Described(Box<MediaDescription>),
    /// The step failed; the key is that of the title.
    Failed(&'static str, CoreFailure),
}

/// The last result, and the dataset it is about.
struct Report {
    about: String,
    found: Found,
}

/// What takes the keyboard focus in the next frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The button that adds a folder.
    Add,
    /// The name of the new dataset.
    Name,
    /// The button that chooses another folder, after one that cannot be taken in.
    OtherFolder,
    /// The answer that keeps the dataset.
    Keep,
    /// The button that asks whether the dataset is removed.
    Remove,
}

/// What the person did in the part this frame.
enum Act {
    Read,
    Choose,
    Cancel,
    Open(String),
    Clean(Vec<String>),
    CloseFailure,
    Count,
    Import,
    CloseImportFailure,
    CloseForm,
    Check(String),
    Describe(String),
    AskRemove,
    Keep,
    Remove(String),
    CloseReport,
}

/// The media datasets of the project, below the datasets of text.
#[derive(Default)]
pub(super) struct MediaPart {
    listing: Listing,
    /// Whether the area was in front in the last frame.
    in_front: bool,
    work: Work,
    progress: Option<Progress>,
    /// The dataset in the detail pane.
    chosen: Option<String>,
    draft: Option<Draft>,
    /// The draft is out of sight while a dataset of text is shown.
    draft_hidden: bool,
    /// The folder of the draft is being counted for the first time; then the keyboard focus
    /// goes to what comes next.
    first_count: bool,
    report: Option<Report>,
    /// The person is asked whether the dataset chosen is removed.
    confirming: bool,
    /// Why the last step that belongs to no dataset failed, with the key of the title.
    failure: Option<(&'static str, CoreFailure)>,
    focus: Option<Focus>,
}

/// Whether `failure` says that the core has no media datasets at all.
fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

/// A name for the dataset of `folder`: the name of the folder in small letters, digits and
/// `_`, starting with a letter, with a number after it if that name is `taken`.
fn suggested_name(folder: &Path, taken: impl Fn(&str) -> bool) -> String {
    let own = folder.file_name().unwrap_or_default();
    let mut name: String = own
        .to_string_lossy()
        .to_lowercase()
        .chars()
        .map(|letter| match letter {
            letter if letter.is_ascii_alphanumeric() => letter,
            _ => '_',
        })
        .take(NAME_CHARS)
        .collect();
    if !name.starts_with(|letter: char| letter.is_ascii_lowercase()) {
        name.insert_str(0, "media_");
    }
    free_name(name, taken)
}

/// The card for `failure`, with the explanation of its code. A part of it that needs a value
/// that is not among `known` stays general, since the technical details hold that value; what
/// to do is said all the same.
pub(super) fn card(
    failure: &CoreFailure,
    title: String,
    known: &[(&str, &str)],
    texts: &UiTexts,
    actions: Vec<String>,
) -> CardContent {
    let card = failure_card(failure, title, texts, actions);
    let explained = texts.general().explain(&failure.code, known);
    if failure.code == "EL-DATA-036" {
        // Its explanation points to a list of skipped files, which a failure does not have.
        return CardContent {
            what: texts.format("media.window.nothing_what", known),
            why: explained.why,
            fix: texts.text("media.window.nothing_fix"),
            ..card
        };
    }
    if !explained.known {
        return card;
    }
    let part = |own: String, general: String| {
        if own.contains("[missing") {
            general
        } else {
            own
        }
    };
    CardContent {
        what: part(explained.what, card.what),
        why: part(explained.why, card.why),
        fix: part(explained.fix, card.fix),
        ..card
    }
}

/// Takes the choice of a dataset of text back: something of this part is shown instead.
fn leave_text(area: &mut DataArea) {
    area.leave_dataset();
}

impl MediaPart {
    fn is_idle(&self) -> bool {
        matches!(self.work, Work::Idle)
    }

    fn is_importing(&self) -> bool {
        matches!(self.work, Work::Importing(_))
    }

    /// Whether the core has media datasets, as far as it has answered.
    fn is_offered(&self) -> bool {
        self.listing.value.is_some() || self.listing.failure.is_some() || self.listing.stopped
    }

    fn unfinished(&self) -> &[String] {
        match &self.listing.value {
            Some(found) => &found.unfinished,
            None => &[],
        }
    }

    /// The dataset in the detail pane, if it is in the list.
    fn shown(&self) -> Option<&MediaDatasetInfo> {
        let name = self.chosen.as_ref()?;
        let found = self.listing.value.as_ref()?;
        found.datasets.iter().find(|dataset| &dataset.name == name)
    }

    /// Tells `area` the names the media datasets and their stopped imports hold: the parts of
    /// the area do not see each other.
    fn tell_names(&self, area: &mut DataArea) {
        let listed = self.listing.value.as_ref();
        let names = || {
            listed.into_iter().flat_map(|found| {
                let datasets = found.datasets.iter().map(|dataset| &dataset.name);
                datasets.chain(&found.unfinished)
            })
        };
        if !names().eq(&area.media_names) {
            area.media_names = names().cloned().collect();
        }
    }

    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        self.listing.wanted = false;
        self.listing.task = Some(ctx.tasks.spawn(
            Msg::new("media.window.task_read"),
            true,
            move |task| core.media_datasets(&project, task),
        ));
    }

    fn poll_listing(&mut self) {
        let Some(task) = &self.listing.task else {
            return;
        };
        match look(task) {
            End::Running(_) => return,
            End::Done(found) => {
                self.listing.failure = None;
                self.listing.stopped = false;
                self.listing.value = Some(found);
                if self.shown().is_none() {
                    self.leave_dataset();
                }
            }
            End::Failed(failure) if is_not_offered(&failure) => self.listing.absent = true,
            End::Failed(failure) => {
                self.listing.value = None;
                self.listing.failure = Some(failure);
                self.leave_dataset();
            }
            End::Cancelled => self.listing.stopped = true,
        }
        self.listing.task = None;
    }

    fn leave_dataset(&mut self) {
        self.chosen = None;
        self.report = None;
        self.confirming = false;
    }

    /// Puts the form away, and stops counting for it.
    fn drop_draft(&mut self) {
        if let Work::Counting(task) = &self.work {
            task.cancel();
        }
        self.draft = None;
    }

    /// Asks for the folder to take in.
    fn choose(&mut self, ctx: &mut AreaContext<'_>) {
        if let Work::Counting(task) = &self.work {
            // Another folder is wanted; the one in the form stays if none is chosen.
            task.cancel();
            self.work = Work::Idle;
            if let Some(draft) = &mut self.draft {
                draft.counted = Counted::Stopped;
            }
        }
        if !self.is_idle() {
            let text = ctx.texts.text("media.window.busy");
            ctx.request(ShellRequest::Announce(text));
            return;
        }
        if ctx.state.project.is_none() {
            return;
        }
        self.failure = None;
        let files = Arc::clone(&ctx.services.files);
        let title = ctx.texts.text("media.window.dialog_title");
        let task = ctx
            .tasks
            .spawn(Msg::new("media.window.task_choose"), true, move |task| {
                // A cancel withdraws the question, so that it does not wait on.
                files
                    .pick_folder_until(&title, &|| task.is_cancelled())
                    .ok_or_else(|| CoreFailure::from(WbError::Cancelled))
            });
        self.work = Work::Choosing(task);
    }

    /// Shows the form for `folder` and counts what it holds.
    fn open_form(&mut self, folder: PathBuf, area: &mut DataArea, ctx: &AreaContext<'_>) {
        let name = suggested_name(&folder, |name| area.is_taken(name));
        self.leave_dataset();
        leave_text(area);
        self.draft = Some(Draft {
            folder,
            name,
            labels: MediaLabels::FirstFolder,
            depth: None,
            counted: Counted::Waiting,
            profile: None,
            failure: None,
        });
        self.draft_hidden = false;
        self.first_count = true;
        self.count(ctx);
    }

    /// Counts the folder of the form, again if it was counted before.
    fn count(&mut self, ctx: &AreaContext<'_>) {
        let (Some(project), Some(draft)) = (project_of(ctx), &mut self.draft) else {
            return;
        };
        if let Work::Counting(task) = &self.work {
            task.cancel();
        }
        draft.counted = Counted::Waiting;
        draft.profile = project.profile.profile();
        let core = Arc::clone(&ctx.services.core);
        let folder = draft.folder.clone();
        let depth = draft.depth;
        let task = ctx
            .tasks
            .spawn(Msg::new("media.window.task_count"), true, move |task| {
                core.inspect_media(&project, &folder, depth, task)
            });
        self.work = Work::Counting(task);
    }

    /// Takes the folder of the form in.
    fn import(&mut self, ctx: &AreaContext<'_>) {
        let (Some(project), Some(draft)) = (project_of(ctx), &mut self.draft) else {
            return;
        };
        draft.failure = None;
        let core = Arc::clone(&ctx.services.core);
        let folder = draft.folder.clone();
        let choice = MediaChoice {
            name: draft.name.clone(),
            labels: draft.labels,
            depth: draft.depth,
        };
        let task = ctx
            .tasks
            .spawn(Msg::new("media.window.task_import"), true, move |task| {
                core.import_media(&project, &folder, &choice, task)
            });
        self.work = Work::Importing(task);
    }

    /// The folder was taken in.
    fn imported(&mut self, info: MediaImportInfo, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        ctx.state.reach(Milestone::ImportedMedia);
        let name = info.dataset.name.clone();
        ctx.request(ShellRequest::Announce(ctx.texts.format(
            "media.window.done",
            &[
                ("name", &visible_line(&name)),
                ("count", &whole(info.dataset.files, ctx.texts)),
            ],
        )));
        if let (Some(draft), Some(project)) = (self.draft.take(), project_of(ctx)) {
            let mut args = vec![
                ("project".to_owned(), project.folder.display().to_string()),
                ("folder".to_owned(), draft.folder.display().to_string()),
                ("name".to_owned(), name.clone()),
            ];
            if draft.labels == MediaLabels::None {
                args.push(("labels".to_owned(), "none".to_owned()));
            }
            if let Some(depth) = draft.depth {
                args.push(("depth".to_owned(), depth.to_string()));
            }
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::ImportMedia,
                args,
            });
        }
        // It is in the list at once; reading the list again confirms it.
        let found = self.listing.value.get_or_insert_default();
        found.datasets.retain(|dataset| dataset.name != name);
        found.datasets.push(info.dataset.clone());
        found
            .datasets
            .sort_by(|one, other| one.name.cmp(&other.name));
        self.listing.wanted = true;
        self.open(&name, area);
        in_front::details(ctx);
        self.report = Some(Report {
            about: name,
            found: Found::Imported(Box::new(info)),
        });
    }

    /// Shows the dataset `name` in the detail pane.
    fn open(&mut self, name: &str, area: &mut DataArea) {
        if self.is_importing() {
            self.draft_hidden = true;
        } else {
            self.drop_draft();
        }
        if self.chosen.as_deref() != Some(name) {
            self.leave_dataset();
        }
        self.chosen = Some(name.to_owned());
        leave_text(area);
    }

    /// Runs `work` on the dataset `name` in the background.
    fn on_dataset<T: Send + 'static>(
        &self,
        label: &'static str,
        cancellable: bool,
        ctx: &AreaContext<'_>,
        work: impl FnOnce(&dyn Core, &ProjectInfo, &TaskContext) -> Result<T, CoreFailure>
        + Send
        + 'static,
    ) -> Option<TaskHandle<T>> {
        if !self.is_idle() {
            return None;
        }
        let project = project_of(ctx)?;
        let core = Arc::clone(&ctx.services.core);
        let run = move |task: &TaskContext| work(core.as_ref(), &project, task);
        Some(ctx.tasks.spawn(Msg::new(label), cancellable, run))
    }

    fn check(&mut self, name: String, ctx: &AreaContext<'_>) {
        let about = name.clone();
        let task = self.on_dataset(
            "media.window.task_check",
            true,
            ctx,
            move |core, project, task| core.check_media(project, &about, task),
        );
        if let Some(task) = task {
            self.report = None;
            self.work = Work::Checking(name, task);
        }
    }

    fn describe(&mut self, name: String, ctx: &AreaContext<'_>) {
        let about = name.clone();
        let task = self.on_dataset(
            "media.window.task_describe",
            true,
            ctx,
            move |core, project, task| core.describe_media(project, &about, task),
        );
        if let Some(task) = task {
            self.report = None;
            self.work = Work::Describing(name, task);
        }
    }

    fn remove(&mut self, name: String, ctx: &AreaContext<'_>) {
        let about = name.clone();
        let task = self.on_dataset(
            "media.window.task_remove",
            false,
            ctx,
            move |core, project, task| core.remove_media(project, &about, task),
        );
        if let Some(task) = task {
            self.confirming = false;
            self.report = None;
            self.work = Work::Removing(name, task);
        }
    }

    /// Removes what the stopped imports `names` left. One that cannot be removed does not
    /// keep the others.
    fn clean(&mut self, names: Vec<String>, ctx: &AreaContext<'_>) {
        let about = names.clone();
        let task = self.on_dataset(
            "media.window.task_clean",
            false,
            ctx,
            move |core, project, task| {
                let mut removed = 0_u64;
                let mut failure = None;
                for name in &about {
                    match core.remove_media_leftovers(project, name, task) {
                        Ok(count) => removed = removed.saturating_add(count),
                        Err(error) => failure = failure.or(Some(error)),
                    }
                }
                failure.map_or(Ok(removed), Err)
            },
        );
        if let Some(task) = task {
            self.failure = None;
            self.work = Work::Cleaning(names, task);
        }
    }

    fn poll_work(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        self.progress = None;
        match std::mem::take(&mut self.work) {
            Work::Idle => {}
            Work::Choosing(task) => match look(&task) {
                End::Running(_) => self.work = Work::Choosing(task),
                End::Done(folder) => {
                    self.open_form(folder, area, ctx);
                    in_front::details(ctx);
                }
                End::Failed(failure) => {
                    self.failure = Some(("media.window.import_failed", failure));
                    in_front::list(ctx);
                }
                // The button that adds a folder was gone while the person chose one.
                End::Cancelled if self.draft.is_none() => self.focus = Some(Focus::Add),
                End::Cancelled => {}
            },
            Work::Counting(task) => {
                let counted = match look(&task) {
                    End::Running(progress) => {
                        self.progress = progress;
                        self.work = Work::Counting(task);
                        return;
                    }
                    End::Done(found) => Counted::Known(found),
                    End::Failed(failure) => Counted::Failed(failure),
                    End::Cancelled => Counted::Stopped,
                };
                let first = std::mem::take(&mut self.first_count);
                let Some(draft) = &mut self.draft else {
                    return;
                };
                draft.counted = counted;
                let said = match &draft.counted {
                    Counted::Known(found) => form::verdict(found, ctx.texts),
                    Counted::Failed(_) => ctx.texts.text("media.window.count_failed"),
                    Counted::Waiting | Counted::Stopped => return,
                };
                ctx.request(ShellRequest::Announce(said));
                if first {
                    self.focus = Some(if draft.fits() {
                        Focus::Name
                    } else {
                        Focus::OtherFolder
                    });
                }
            }
            Work::Importing(task) => match look(&task) {
                End::Running(progress) => {
                    self.progress = progress;
                    self.work = Work::Importing(task);
                }
                End::Done(info) => self.imported(info, area, ctx),
                End::Failed(failure) => {
                    self.listing.wanted = true;
                    let text = ctx.texts.text("media.window.import_failed");
                    ctx.request(ShellRequest::Announce(text));
                    if let Some(draft) = &mut self.draft {
                        draft.failure = Some(failure);
                        self.draft_hidden = false;
                        self.leave_dataset();
                        leave_text(area);
                        in_front::details(ctx);
                    }
                }
                End::Cancelled => {
                    // What the import had done by then is seen in the list.
                    self.listing.wanted = true;
                    let text = ctx.texts.text("media.window.cancelled");
                    ctx.request(ShellRequest::Announce(text));
                    if self.draft_hidden {
                        self.draft = None;
                    } else {
                        in_front::details(ctx);
                    }
                }
            },
            Work::Checking(name, task) => match look(&task) {
                End::Running(progress) => {
                    self.progress = progress;
                    self.work = Work::Checking(name, task);
                }
                End::Done(found) => {
                    let text = ctx.texts.text("media.window.checked_short");
                    ctx.request(ShellRequest::Announce(text));
                    self.found(name, Found::Checked(found));
                }
                End::Failed(failure) => {
                    self.step_failed(name, "media.window.check_failed", failure, ctx)
                }
                End::Cancelled => {}
            },
            Work::Describing(name, task) => match look(&task) {
                End::Running(progress) => {
                    self.progress = progress;
                    self.work = Work::Describing(name, task);
                }
                End::Done(found) => {
                    let text = ctx.texts.text("media.window.described");
                    ctx.request(ShellRequest::Announce(text));
                    self.found(name, Found::Described(Box::new(found)));
                }
                End::Failed(failure) => {
                    self.step_failed(name, "media.window.describe_failed", failure, ctx)
                }
                End::Cancelled => {}
            },
            Work::Removing(name, task) => match look(&task) {
                End::Running(_) => self.work = Work::Removing(name, task),
                End::Done(_) => {
                    let text = ctx
                        .texts
                        .format("media.window.removed", &[("name", &visible_line(&name))]);
                    ctx.request(ShellRequest::Announce(text));
                    self.listing.wanted = true;
                    if let Some(found) = &mut self.listing.value {
                        found.datasets.retain(|dataset| dataset.name != name);
                    }
                    if self.chosen.as_deref() == Some(name.as_str()) {
                        self.leave_dataset();
                        in_front::list(ctx);
                    }
                    self.focus = Some(Focus::Add);
                }
                End::Failed(failure) => {
                    self.listing.wanted = true;
                    self.step_failed(name, "media.window.remove_failed", failure, ctx);
                }
                End::Cancelled => self.listing.wanted = true,
            },
            Work::Cleaning(names, task) => match look(&task) {
                End::Running(_) => self.work = Work::Cleaning(names, task),
                End::Done(removed) => self.cleaned(&names, removed, ctx),
                End::Failed(failure) => {
                    self.listing.wanted = true;
                    let text = ctx.texts.text("media.window.clean_failed");
                    ctx.request(ShellRequest::Announce(text));
                    self.failure = Some(("media.window.clean_failed", failure));
                    self.focus = Some(Focus::Add);
                    in_front::list(ctx);
                }
                End::Cancelled => self.listing.wanted = true,
            },
        }
    }

    /// Keeps `found` about the dataset `about`, unless the person went on to another one.
    fn found(&mut self, about: String, found: Found) {
        if self.chosen.as_ref() == Some(&about) {
            self.report = Some(Report { about, found });
        }
    }

    fn step_failed(
        &mut self,
        about: String,
        title: &'static str,
        failure: CoreFailure,
        ctx: &mut AreaContext<'_>,
    ) {
        ctx.request(ShellRequest::Announce(ctx.texts.text(title)));
        self.found(about, Found::Failed(title, failure));
    }

    /// What the stopped imports `names` left is gone: `removed` files.
    fn cleaned(&mut self, names: &[String], removed: u64, ctx: &mut AreaContext<'_>) {
        let text = ctx.texts.format(
            "media.window.cleaned",
            &[("count", &whole(removed, ctx.texts))],
        );
        ctx.request(ShellRequest::Announce(text));
        if let ([name], Some(project)) = (names, project_of(ctx)) {
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::RemoveMediaLeftovers,
                args: vec![
                    ("project".to_owned(), project.folder.display().to_string()),
                    ("name".to_owned(), name.clone()),
                ],
            });
        }
        if let Some(found) = &mut self.listing.value {
            found.unfinished.retain(|name| !names.contains(name));
        }
        // The name is free again, so the reason the import was refused is gone.
        if let Some(draft) = &mut self.draft
            && names.contains(&draft.name)
        {
            draft.failure = None;
        }
        if self.draft.is_some() && !self.draft_hidden {
            self.focus = Some(Focus::Name);
            in_front::details(ctx);
        } else {
            self.focus = Some(Focus::Add);
        }
        self.listing.wanted = true;
    }

    /// Cancels what runs, if it can be cancelled.
    fn cancel(&self) -> bool {
        match &self.work {
            Work::Choosing(task) => task.cancel(),
            Work::Counting(task) => task.cancel(),
            Work::Importing(task) => task.cancel(),
            Work::Checking(_, task) => task.cancel(),
            Work::Describing(_, task) => task.cancel(),
            Work::Idle | Work::Removing(..) | Work::Cleaning(..) => false,
        }
    }

    /// The number of the task that runs.
    fn working_task(&self) -> Option<TaskId> {
        match &self.work {
            Work::Idle => None,
            Work::Choosing(task) => Some(task.id()),
            Work::Counting(task) => Some(task.id()),
            Work::Importing(task) => Some(task.id()),
            Work::Checking(_, task) => Some(task.id()),
            Work::Describing(_, task) => Some(task.id()),
            Work::Removing(_, task) | Work::Cleaning(_, task) => Some(task.id()),
        }
    }

    /// What runs, in words, and how far it is if that is known. While a folder is looked
    /// through, nobody knows how much is left.
    fn progress_text(&self, texts: &UiTexts) -> Option<(String, Option<f32>)> {
        let quiet = match &self.work {
            Work::Idle => return None,
            Work::Choosing(_) => "media.window.choosing",
            Work::Counting(_) => "media.window.counting",
            Work::Importing(_) => "media.window.importing",
            Work::Checking(..) | Work::Describing(..) => "media.stage_checking",
            Work::Removing(..) => "media.window.removing",
            Work::Cleaning(..) => "media.window.cleaning",
        };
        let Some(progress) = &self.progress else {
            return Some((texts.text(quiet), None));
        };
        let looking = progress.note == Some(MediaStage::Collecting.note());
        let note = progress.note.as_ref().filter(|_| self.is_importing());
        let label = note.map_or_else(|| texts.text(quiet), |note| texts.msg(note));
        Some((label, progress.fraction().filter(|_| !looking)))
    }

    fn apply(&mut self, act: Act, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        match act {
            Act::Read => self.listing.wanted = true,
            Act::Choose => self.choose(ctx),
            Act::Cancel => {
                self.cancel();
            }
            Act::Open(name) => self.open(&name, area),
            Act::Clean(names) => self.clean(names, ctx),
            Act::CloseFailure => {
                self.failure = None;
                self.focus = Some(Focus::Add);
            }
            Act::Count => self.count(ctx),
            Act::Import => self.import(ctx),
            Act::CloseImportFailure => {
                if let Some(draft) = &mut self.draft {
                    draft.failure = None;
                }
                self.focus = Some(Focus::Name);
            }
            Act::CloseForm => {
                self.drop_draft();
                self.focus = Some(Focus::Add);
                in_front::list(ctx);
            }
            Act::Check(name) => self.check(name, ctx),
            Act::Describe(name) => self.describe(name, ctx),
            Act::AskRemove => {
                self.confirming = true;
                self.focus = Some(Focus::Keep);
            }
            Act::Keep => {
                self.confirming = false;
                self.focus = Some(Focus::Remove);
            }
            Act::Remove(name) => self.remove(name, ctx),
            Act::CloseReport => {
                self.report = None;
                area.panes.keyboard_goes_on();
            }
        }
    }
}

impl AreaPart<DataArea> for MediaPart {
    fn forget(&mut self) {
        if let Some(task) = &self.listing.task {
            task.cancel();
        }
        // What is being removed goes on to its end: half a removal helps nobody.
        self.cancel();
        *self = Self::default();
    }

    fn update(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        self.poll_listing();
        self.tell_names(area);
        let worked = !self.is_idle();
        self.poll_work(area, ctx);
        if worked && self.is_idle() {
            // The control that began it was off meanwhile, or is gone with the answer.
            area.panes.keyboard_goes_on();
        }
        let in_front = ctx.state.area == Area::Data;
        if in_front && !self.in_front {
            self.listing.wanted = true;
        }
        self.in_front = in_front;
        // The datasets of text come first, so that the two never wait for each other.
        let text_read = !matches!(
            area.listing,
            TextListing::NotAsked | TextListing::Reading(_)
        );
        if self.listing.wanted
            && !self.listing.absent
            && self.listing.task.is_none()
            && text_read
            && area.source.available()
        {
            self.read(ctx);
        }
        // Another safety profile allows another number of files.
        let profile = ctx
            .state
            .project
            .as_ref()
            .and_then(|session| session.info.profile.profile());
        let recount = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.profile != profile)
            && matches!(self.work, Work::Idle | Work::Counting(_));
        if recount {
            self.count(ctx);
        }
    }

    fn run_action(
        &mut self,
        action: ActionId,
        _area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        match action {
            ActionId::ImportMedia => {
                self.choose(ctx);
                true
            }
            // What stopped steps on text left is not of this part.
            ActionId::RemoveMediaLeftovers if self.unfinished().is_empty() => true,
            ActionId::RemoveMediaLeftovers => {
                if self.is_idle() {
                    self.clean(self.unfinished().to_vec(), ctx);
                } else {
                    let text = ctx.texts.text("media.window.busy");
                    ctx.request(ShellRequest::Announce(text));
                }
                true
            }
            _ => false,
        }
    }

    fn facts(&self, _area: &DataArea, facts: &mut ActionFacts) {
        if self.is_offered() {
            *facts.unfinished_media.get_or_insert(0) += self.unfinished().len();
        }
    }

    fn cancel_task(&mut self, id: TaskId) -> bool {
        if let Some(task) = &self.listing.task
            && task.id() == id
        {
            return task.cancel();
        }
        self.working_task() == Some(id) && self.cancel()
    }

    fn is_busy(&self) -> bool {
        self.listing.task.is_some() || !self.is_idle()
    }

    /// Files are copied into the project or removed from it: the window waits for the end.
    fn is_saving(&self) -> bool {
        matches!(
            self.work,
            Work::Importing(_) | Work::Removing(..) | Work::Cleaning(..)
        )
    }
}

impl DataPart for MediaPart {
    fn list_ui(&mut self, ui: &mut Ui, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        if !self.is_offered() && self.listing.task.is_none() {
            return;
        }
        let add = self.focus == Some(Focus::Add);
        if add {
            self.focus = None;
        }
        let expert = ctx.state.arrangement == Arrangement::Expert;
        let act = self.pane_ui(ui, add, expert, ctx.texts);
        if matches!(act, Some(Act::Open(_))) {
            area.show_details(ui, ctx);
        }
        if let Some(act) = act {
            self.apply(act, area, ctx);
        }
    }

    fn detail_ui(&mut self, ui: &mut Ui, area: &mut DataArea, ctx: &mut AreaContext<'_>) -> bool {
        let act = if self.draft.is_some() && !self.draft_hidden {
            self.form_ui(ui, area, ctx)
        } else if let Some(dataset) = self.shown().cloned() {
            let from_top = area.panes.starts_at_top(&dataset.name);
            self.dataset_detail_ui(ui, &dataset, from_top, ctx.texts)
        } else {
            return false;
        };
        if let Some(act) = act {
            self.apply(act, area, ctx);
        }
        true
    }

    fn has_details(&self) -> bool {
        (self.draft.is_some() && !self.draft_hidden) || self.chosen.is_some()
    }

    fn dataset_chosen(&mut self) {
        self.leave_dataset();
        if self.is_importing() {
            self.draft_hidden = true;
        } else {
            self.drop_draft();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dataset_is_named_after_its_folder_with_letters_every_system_takes() {
        let free = |_: &str| false;
        for (folder, name) in [
            ("C:/photos/Pets 2025", "pets_2025"),
            ("cats", "cats"),
            ("2025", "media_2025"),
            ("Bäume", "b_ume"),
            ("", "media_"),
        ] {
            assert_eq!(suggested_name(Path::new(folder), free), name, "{folder}");
        }
        let long = "x".repeat(80);
        assert_eq!(suggested_name(Path::new(&long), free).len(), NAME_CHARS);
        let taken = |name: &str| ["cats", "cats_2"].contains(&name);
        assert_eq!(suggested_name(Path::new("cats"), taken), "cats_3");
    }

    #[test]
    fn a_failure_is_explained_with_what_the_window_knows() {
        let texts = UiTexts::new(easylabs_i18n::Language::En).unwrap();
        let shown = |code: &str, known: &[(&str, &str)]| {
            let failure = CoreFailure::other(code, "details");
            card(&failure, "Title".to_owned(), known, &texts, Vec::new())
        };
        let stopped = shown("EL-DATA-019", &[("dataset", "pets")]);
        assert!(stopped.what.contains("“pets”"), "{}", stopped.what);
        // Without the value the explanation is not drawn with a hole in it.
        let unknown = shown("EL-DATA-019", &[]);
        assert!(!unknown.what.contains("missing"), "{}", unknown.what);
        // A text in another encoding: only the place needs a value, what to do does not.
        let encoding = shown("EL-DATA-101", &[]);
        assert!(!encoding.what.contains("missing"), "{}", encoding.what);
        assert!(encoding.fix.contains("UTF-8"), "{}", encoding.fix);
        let nothing = shown("EL-DATA-036", &[("folder", "letters")]);
        assert!(nothing.what.contains("“letters”"), "{}", nothing.what);
        for part in [&nothing.what, &nothing.why, &nothing.fix] {
            assert!(!part.is_empty() && !part.contains("missing"), "{part}");
        }
    }
}
