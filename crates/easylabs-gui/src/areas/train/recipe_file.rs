//! The file of the recipe: whether it holds what the form shows, saving it, and what to do
//! when that fails.
//!
//! A recipe is saved as a graph is: in the background, one write after the other, and never
//! over the work of another program without the user saying so. A revision of the recipe is
//! its content: taking a change back leads to the saved recipe again.

use super::chart::{explained_card, failure_card};
use super::source::TrainSource;
use super::state::{Origin, Setup, TrainState, project_of, remember_recipe};
use crate::saving::{DocSaves, Status, Taken, WriteEnd, WriteId};
use crate::{AreaContext, SaveRequest, SaveState, ShellRequest, UiTexts};
use easylabs_egui_kit::{Severity, Sign, message_card_with, status_line, theme};
use easylabs_ir::{JsonFile, Recipe};
use easylabs_workbench::{
    ActionId, Area, CoreFailure, FieldState, GraphBase, Msg, ProjectInfo, RecipeField, TaskHandle,
    TaskPoll,
};
use egui::Ui;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The recipe file the form starts from if the project has it, otherwise its first one; and
/// the one that is made when the project has none.
pub(super) const DEFAULT_RECIPE: &str = "recipes/default.json";

/// The revision of a recipe whose content was never read or written here.
const NEVER_WRITTEN: usize = usize::MAX;

/// What is known of the file of the recipe in the form.
pub(super) struct RecipeFile {
    /// Its path in the project.
    path: String,
    /// What the recipe was made from. The saves read and set it on their thread, one after
    /// the other, so a save goes by what the one before it wrote.
    base: Arc<Mutex<GraphBase>>,
    /// Every content read or written here. The place of a content is its revision.
    contents: Vec<Recipe>,
    saves: DocSaves<usize>,
    /// Whether the window completed one of these contents since the last write: the file lacks
    /// that then.
    incomplete: bool,
}

impl RecipeFile {
    /// The file at `path`, which was read as `recipe`.
    pub(super) fn read(path: String, recipe: &Recipe) -> Self {
        let base = recipe.fingerprint().map_or(GraphBase::New, GraphBase::Read);
        Self::new(path, base, recipe)
    }

    /// The file at `path`, which was not read; the window started from `recipe` instead.
    /// Nothing is lost with these values, so they do not count as a change.
    pub(super) fn unread(path: String, recipe: &Recipe) -> Self {
        Self::new(path, GraphBase::New, recipe)
    }

    fn new(path: String, base: GraphBase, recipe: &Recipe) -> Self {
        Self {
            path,
            base: Arc::new(Mutex::new(base)),
            contents: vec![recipe.clone()],
            saves: DocSaves::read(0),
            incomplete: false,
        }
    }

    /// Its path in the project.
    pub(super) fn path(&self) -> &str {
        &self.path
    }

    fn revision(&self, recipe: &Recipe) -> usize {
        self.contents
            .iter()
            .position(|known| known == recipe)
            .unwrap_or(NEVER_WRITTEN)
    }

    /// The window completed `before`, which it had read, to `after` by itself. That is no
    /// change of the user, so nothing asks for a save. The file gets it with the next start.
    fn completed(&mut self, before: &Recipe, after: &Recipe) {
        let revision = self.revision(before);
        if let Some(known) = self.contents.get_mut(revision) {
            known.clone_from(after);
            self.incomplete = true;
        }
    }

    /// The number of a write of `recipe` that starts now.
    fn start_write(&mut self, recipe: &Recipe) -> WriteId {
        self.incomplete = false;
        let mut revision = self.revision(recipe);
        if revision == NEVER_WRITTEN {
            revision = self.contents.len();
            self.contents.push(recipe.clone());
        }
        let write = WriteId::fresh();
        self.saves.started(write, revision);
        write
    }
}

/// A save of a recipe under way.
pub(super) struct RecipeWrite {
    folder: PathBuf,
    path: String,
    write: WriteId,
    task: TaskHandle<()>,
    /// Whether nobody asked for it by itself: then only its failure is said.
    quiet: bool,
}

/// Why the recipe on screen was not saved.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum NotSaved {
    /// Someone else changed the file: the user says what becomes of it.
    Changed(CoreFailure),
    /// The save failed.
    Failed {
        /// Why.
        failure: CoreFailure,
        /// The file that was to be written, which the explanation names.
        path: String,
    },
    /// A field holds a text that is no value.
    Unreadable,
}

/// What the person did on the card about a save that failed.
pub(super) enum FileAct {
    /// Read the recipe of the file again and give up the one shown.
    ReadAgain,
    /// Save the recipe shown, over what is there only if `replace`.
    Save {
        /// Whether the work of another program is replaced.
        replace: bool,
    },
}

impl Setup {
    /// How the recipe, with what is typed in its fields, stands to its file.
    pub(super) fn file_status(&self) -> Status {
        if self.lr_typed || self.has_refused_text() {
            return Status::Unsaved;
        }
        let shown = self.file.revision(self.form.recipe());
        self.file.saves.status(shown)
    }

    /// Whether a save has something to do: changes, or values that are in no file yet.
    fn can_save(&self) -> bool {
        self.file_status() == Status::Unsaved
            || (matches!(self.origin, Origin::Defaults(_)) && !self.file.saves.writing())
    }

    /// Whether the file the recipe was read from lacks something of it: a change, or what the
    /// window completed.
    fn file_lacks(&self) -> bool {
        self.file_status() == Status::Unsaved
            || (matches!(self.origin, Origin::File(_)) && self.file.incomplete)
    }

    /// Whether a text typed into a field is no value, so that the recipe does not have it.
    pub(super) fn has_refused_text(&self) -> bool {
        (self.lr_typed && self.lr_refused)
            || self.params.values().any(|slot| slot.refused_text())
            || RecipeField::ALL
                .iter()
                .any(|field| matches!(self.form.state(*field), FieldState::Invalid(_)))
    }

    /// Completes the recipe by what the window works out itself
    /// ([`RecipeForm::complete`](easylabs_workbench::RecipeForm::complete)).
    pub(super) fn complete(&mut self, change: impl FnOnce(&mut Recipe)) {
        let before = self.form.recipe().clone();
        self.form.complete(change);
        self.file.completed(&before, self.form.recipe());
        if self.wished.as_ref() == Some(&before) {
            self.wished = Some(self.form.recipe().clone());
        }
    }

    /// A number that changes with everything the user can lose.
    fn mark(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", self.form.recipe()).hash(&mut hasher);
        self.lr_text.hash(&mut hasher);
        for field in RecipeField::ALL {
            self.form.text(field).hash(&mut hasher);
        }
        hasher.finish()
    }
}

impl TrainState {
    /// Whether the form holds changes its file does not have and will not get by a save under
    /// way.
    pub(super) fn recipe_unsaved(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|setup| setup.file_status() == Status::Unsaved)
    }

    /// Whether the recipe can be saved now.
    pub(super) fn recipe_to_save(&self) -> bool {
        self.setup.as_ref().is_some_and(Setup::can_save)
    }

    /// Whether the recipe can be saved now in the open project. One that is open for reading only
    /// is not written to.
    pub(super) fn can_save_recipe(&self, ctx: &AreaContext<'_>) -> bool {
        let project = ctx.state.project.as_ref();
        self.recipe_to_save() && project.is_some_and(|open| open.info.profile.profile().is_some())
    }

    /// Why no run may start from the recipe since the last save of it did not work, as the key of
    /// the reason: its file does not hold what is on screen, and the person has to say which of
    /// the two counts. None if that is settled, also by taking the change back.
    pub(super) fn recipe_undecided(&self) -> Option<&'static str> {
        let why = self
            .not_saved
            .as_ref()
            .filter(|_| !self.file_has_the_recipe())?;
        match why {
            NotSaved::Changed(_) => Some("train.blocked.recipe_changed"),
            NotSaved::Failed { .. } => Some("train.blocked.recipe_not_saved"),
            // The field itself keeps the start off.
            NotSaved::Unreadable => None,
        }
    }

    /// Whether the file holds the recipe on screen. While a save is under way nobody knows: one
    /// begun before the last one failed can fail in its turn.
    fn file_has_the_recipe(&self) -> bool {
        self.setup
            .as_ref()
            .is_none_or(|setup| !setup.can_save() && !setup.file.saves.writing())
    }

    /// Puts away why the recipe was not saved, once that is settled without another save.
    pub(super) fn settle_not_saved(&mut self) {
        let settled = match &self.not_saved {
            Some(NotSaved::Unreadable) => {
                let setup = self.setup.as_ref();
                !setup.is_some_and(Setup::has_refused_text)
            }
            // The change was taken back.
            Some(NotSaved::Changed(_) | NotSaved::Failed { .. }) => self.file_has_the_recipe(),
            None => false,
        };
        if settled {
            self.not_saved = None;
        }
    }

    /// See [`AreaView::unsaved_mark`](crate::AreaView::unsaved_mark).
    pub(super) fn recipe_mark(&self) -> u64 {
        self.setup.as_ref().map_or(0, Setup::mark)
    }

    /// Whether a save of `path` in `folder` is under way: a read of it waits, so that it does
    /// not read what is about to be replaced.
    pub(super) fn is_writing_recipe(&self, folder: &Path, path: &str) -> bool {
        self.recipe_writes
            .iter()
            .any(|write| write.folder == folder && write.path == path)
    }

    /// Saves the recipe of the form in the background; with `replace`, over whatever is
    /// there. Gives the number of the write, or none if a text in a field keeps it from
    /// being saved, which is said.
    pub(super) fn save_recipe(
        &mut self,
        replace: bool,
        ctx: &mut AreaContext<'_>,
    ) -> Option<WriteId> {
        let project = project_of(ctx)?;
        let source = self.source(ctx);
        let setup = self.setup.as_mut()?;
        setup.flush_lr(ctx.blocks, ctx.texts.language());
        if setup.has_refused_text() {
            self.recipe_not_saved(NotSaved::Unreadable, ctx);
            return None;
        }
        // What is typed next is a step of its own, on top of what is saved.
        setup.form.finish_edit();
        let recipe = setup.form.recipe().clone();
        let write = setup.file.start_write(&recipe);
        let base = Arc::clone(&setup.file.base);
        let path = setup.file.path.clone();
        self.not_saved = None;
        self.recipe_writes.push(RecipeWrite {
            folder: project.folder.clone(),
            path: path.clone(),
            write,
            task: ctx
                .tasks
                .spawn_save(Msg::new("train.task.save_recipe"), move |_| {
                    write_recipe(&*source, &project, &path, &recipe, &base, replace)
                }),
            quiet: false,
        });
        Some(write)
    }

    /// Saves what the file lacks of the recipe a run starts with. The run does not wait for it:
    /// it computes the recipe of the form. That it is saved is not said, so that the start is.
    pub(super) fn save_recipe_to_start(&mut self, ctx: &mut AreaContext<'_>) {
        if self.setup.as_ref().is_some_and(Setup::file_lacks)
            && self.save_recipe(false, ctx).is_some()
            && let Some(write) = self.recipe_writes.last_mut()
        {
            write.quiet = true;
        }
    }

    /// Takes in every save that ended.
    pub(super) fn poll_recipe_writes(&mut self, ctx: &mut AreaContext<'_>) {
        let mut ended = Vec::new();
        self.recipe_writes.retain(|write| {
            let (end, failure) = match write.task.poll() {
                TaskPoll::Running(_) => return true,
                TaskPoll::Done(Ok(())) => (WriteEnd::Wrote, None),
                // The file holds the work of someone else, not what was read from it.
                TaskPoll::Done(Err(failure)) if failure.is_recipe_changed() => {
                    (WriteEnd::Lost, Some(failure))
                }
                TaskPoll::Done(Err(failure)) => (WriteEnd::Failed, Some(failure)),
                // A save cannot be cancelled; one whose result is gone may or may not have
                // written.
                TaskPoll::Cancelled | TaskPoll::Collected => (WriteEnd::Lost, None),
            };
            ended.push((write.write, write.path.clone(), write.quiet, end, failure));
            false
        });
        for (write, path, quiet, end, failure) in ended {
            let taken = self
                .setup
                .as_mut()
                .map(|setup| setup.file.saves.ended(write, end));
            if !matches!(taken, Some(Taken::Ours { .. })) {
                // The project was left, or the recipe read again: no card can say it.
                if end != WriteEnd::Wrote {
                    let line = ctx.texts.text("train.announce.recipe_not_saved");
                    ctx.request(ShellRequest::Notice(line));
                }
                continue;
            }
            match (end, failure) {
                (WriteEnd::Wrote, _) => {
                    self.recipe_written(path, ctx);
                    if !quiet {
                        let line = ctx.texts.text("train.announce.recipe_saved");
                        ctx.request(ShellRequest::Announce(line));
                    }
                }
                (WriteEnd::Lost, Some(failure)) => {
                    self.recipe_not_saved(NotSaved::Changed(failure), ctx);
                }
                (_, Some(failure)) => {
                    self.recipe_not_saved(NotSaved::Failed { failure, path }, ctx);
                }
                (_, None) => {
                    let line = ctx.texts.text("train.announce.recipe_not_saved");
                    ctx.request(ShellRequest::Notice(line));
                }
            }
        }
    }

    fn recipe_written(&mut self, path: String, ctx: &mut AreaContext<'_>) {
        self.not_saved = None;
        if let Some(open) = ctx.state.project.as_mut()
            && !open.info.recipes.contains(&path)
        {
            open.info.recipes.push(path.clone());
            open.info.recipes.sort();
        }
        remember_recipe(&path, ctx);
        if let Some(setup) = &mut self.setup {
            setup.origin = Origin::File(path);
        }
    }

    /// Shows why the recipe was not saved, also when the save was asked for from elsewhere.
    fn recipe_not_saved(&mut self, why: NotSaved, ctx: &mut AreaContext<'_>) {
        self.not_saved = Some(why);
        ctx.request(ShellRequest::Announce(
            ctx.texts.text("train.announce.recipe_not_saved"),
        ));
        if ctx.state.area != Area::Train {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train)));
        }
    }

    /// Saves the recipe because the window waits to leave the project.
    pub(super) fn save_recipe_for_leaving(
        &mut self,
        request: SaveRequest,
        ctx: &mut AreaContext<'_>,
    ) -> SaveState {
        if self
            .setup
            .as_ref()
            .is_none_or(|setup| setup.file_status() == Status::Saved)
        {
            return SaveState::Saved;
        }
        // Always a write of its own: only its own end can tell that the recipe as shown was
        // written.
        let Some(write) = self.save_recipe(false, ctx) else {
            return SaveState::Failed;
        };
        if let Some(setup) = &mut self.setup {
            setup.file.saves.for_leaving(request, write);
        }
        self.recipe_save_state(request)
    }

    /// How the save for leaving `request` went.
    pub(super) fn recipe_save_state(&self, request: SaveRequest) -> SaveState {
        let Some(setup) = &self.setup else {
            return SaveState::Failed;
        };
        let shown = setup.file.revision(setup.form.recipe());
        match setup.file.saves.leave_state(request, shown) {
            SaveState::Saved if setup.file_status() != Status::Saved => SaveState::Failed,
            state => state,
        }
    }

    /// Does what was chosen on the card about a save that failed.
    pub(super) fn act_on_file(&mut self, act: &FileAct, ctx: &mut AreaContext<'_>) {
        match act {
            FileAct::ReadAgain => {
                self.not_saved = None;
                self.read_recipe_again();
            }
            FileAct::Save { replace } => {
                self.save_recipe(*replace, ctx);
            }
        }
    }

    /// Whether the recipe of the form still has to be saved, for the head of the pane; empty if
    /// not.
    pub(super) fn recipe_status(&self, texts: &UiTexts) -> String {
        match self.setup.as_ref().map(Setup::file_status) {
            Some(Status::Unsaved) => texts.text("train.recipe.unsaved"),
            Some(Status::Saving) => texts.text("train.recipe.saving"),
            Some(Status::Saved) | None => String::new(),
        }
    }
}

/// Writes `recipe` on the thread of the saves and keeps in `base` what the file holds now.
fn write_recipe(
    source: &dyn TrainSource,
    project: &ProjectInfo,
    path: &str,
    recipe: &Recipe,
    base: &Mutex<GraphBase>,
    replace: bool,
) -> Result<(), CoreFailure> {
    let mut base = base.lock().unwrap_or_else(PoisonError::into_inner);
    let over = if replace {
        GraphBase::Any
    } else {
        base.clone()
    };
    *base = GraphBase::Read(source.save_recipe(project, path, recipe, &over)?);
    Ok(())
}

/// Draws why the recipe was not saved, if it was not, with the ways out. To save it again comes
/// next, and its button stands out. Whose recipe counts only the person can say: there none does.
pub(super) fn not_saved_ui(
    ui: &mut Ui,
    why: Option<&NotSaved>,
    texts: &UiTexts,
) -> Option<FileAct> {
    let (key, severity, failure, path, actions) = match why? {
        NotSaved::Unreadable => {
            status_line(ui, Sign::Attention, &texts.text("train.recipe.unreadable"));
            ui.add_space(theme(ui).metrics().gap_m);
            return None;
        }
        NotSaved::Changed(failure) => (
            "train.recipe.changed_title",
            Severity::Warning,
            failure,
            None,
            vec!["train.recipe.read_again", "train.recipe.replace"],
        ),
        NotSaved::Failed { failure, path } => (
            "train.recipe.failed_title",
            Severity::Error,
            failure,
            Some(path),
            vec!["train.recipe.save_again"],
        ),
    };
    let labels = actions.iter().map(|action| texts.text(action)).collect();
    let title = texts.text(key);
    let content = match path {
        Some(path) => {
            let fields = [("path", path.as_str())];
            explained_card(texts, severity, title, failure, &fields, labels)
        }
        None => failure_card(texts, severity, title, failure, labels),
    };
    let chosen = ui
        .push_id("train.recipe.not_saved", |ui| {
            message_card_with(ui, &content, path.is_some())
        })
        .inner;
    ui.add_space(theme(ui).metrics().gap_m);
    match *actions.get(chosen?)? {
        "train.recipe.read_again" => Some(FileAct::ReadAgain),
        "train.recipe.replace" => Some(FileAct::Save { replace: true }),
        _ => Some(FileAct::Save { replace: false }),
    }
}
